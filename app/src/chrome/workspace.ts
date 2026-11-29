// Tabs of split panes, each pane a terminal with its own transport.
//
// The layout belongs to the daemon: user actions go to it (`host.act`), and
// the workspace changes when a layout comes back (`apply`). Only focus moves
// at once, so typing never waits on a round trip.
//
// Views of their own: each pane (pane.ts), the tab bar (tabbar.ts), the
// stage's dividers (stage.ts), notices, the sidebar, the overlays (Settings,
// the pickers, the shortcut sheet), the screen and its parts (screen/host.ts)
// and what parts see and may do (bridge.ts). Inactive tabs stay in the DOM,
// hidden, so their terminals keep their state and frames.

import type { Host } from "../host";
import { Keymap, type Action } from "../keys/bindings";
import type { Ask } from "../proto/generated/Ask";
import type { ConfigInfo } from "../proto/generated/ConfigInfo";
import type { Layout } from "../proto/generated/Layout";
import type { LayoutAction } from "../proto/generated/LayoutAction";
import type { ScreenNow } from "../proto/generated/ScreenNow";
import type { Settings } from "../proto/generated/Settings";
import type { Theme } from "../proto/generated/Theme";
import type { UpdateStatus } from "../proto/generated/UpdateStatus";
import { DEFAULT_SCREEN } from "../screen/default";
import { ScreenHost } from "../screen/host";
import { detectPlatform, type Platform } from "../term/input/keyboard";
import { DEFAULT_FONT_SIZE, FONT_SIZE_MAX, FONT_SIZE_MIN, setFontFamilies } from "../term/metrics";
import { css } from "../term/painter/color";
import { cursorAt } from "../term/painter/thumbnail";
import type { TerminalOptions } from "../term/view";
import { el, on } from "../ui/dom";
import { Overlays } from "../ui/overlay";
import { AskDialog } from "./ask";
import { partSite, partState } from "./bridge";
import { cycle, neighbor, panes, resizeTarget, setRatio, type PaneId, type Rect, type Tree } from "./layout";
import { Notices } from "./notices";
import { PaneView, type GitMap, type PaneOptions } from "./pane";
import { ScreenPicker } from "./pickers/screens";
import { ThemePicker } from "./pickers/theme";
import { WorkspacePicker } from "./pickers/workspaces";
import { SettingsModal, type SettingsTab } from "./settings/modal";
import { ShortcutSheet } from "./shortcuts-sheet";
import { Sidebar } from "./sidebar/sidebar";
import { makeDividers, paneRects, place } from "./stage";
import { agentName, arrivals, blockedCount, dotFor, showDot, type Arrival, type StatusMap } from "./status";
import { TabBar } from "./tabbar";
import { applyChrome, KIBANN_DARK } from "./theme";
import "../ui/ui.css";
import "./workspace.css";

/** How far one resize shortcut moves a divider, in CSS px (Ghostty's 10). */
const RESIZE_STEP = 10;

export interface Tab {
  id: number;
  /** Its name, from a workspace file; else the focused pane's title shows. */
  title: string | null;
  tree: Tree;
  focused: PaneId;
  zoomed: PaneId | null;
  el: HTMLDivElement;
}

export interface WorkspaceOptions {
  platform?: Platform;
  /** Passed to every terminal. */
  view?: Pick<TerminalOptions, "fontSize" | "dpr" | "onPaint">;
  /** Say once, on the first launch, where the shortcuts are. */
  firstRunHint?: boolean;
}

export class Workspace {
  readonly root: HTMLDivElement;
  readonly sidebar: Sidebar;
  readonly tabBar: TabBar;
  readonly stage: HTMLDivElement;
  readonly keymap: Keymap;
  readonly settings: SettingsModal;
  private readonly asks: AskDialog;
  private readonly overlays: Overlays;
  private readonly sheet: ShortcutSheet;
  private readonly themePicker: ThemePicker;
  private readonly workspacePicker: WorkspacePicker;
  private readonly screenPicker: ScreenPicker;
  readonly screens: ScreenHost;
  private readonly notices = new Notices();
  private readonly paneOptions: PaneOptions;
  readonly tabs: Tab[] = [];
  readonly panes = new Map<PaneId, PaneView>();
  active: Tab | null = null;
  /** The window's theme (setTheme). */
  theme: Theme = KIBANN_DARK;
  private readonly cleanups: Array<() => void> = [];
  /** Agent status by pane, from the daemon. */
  status: StatusMap = {};
  /** Each pane's directory and checkout, from the daemon. */
  git: GitMap = {};
  private blocked = 0;
  /** No notifications for the first status map: those agents were already
   * waiting or done before the window opened. */
  private statusSeen = false;
  private notifyOn = true;
  /** The config's font size, and the size in use (zoomed from it). */
  private baseFont: number;
  fontSize: number;
  /** Bumped when the font changes, so views made meanwhile catch up. */
  private fontGen = 0;
  /** The config's `keybind` lines in use, as JSON. */
  private keybinds = "[]";
  /** What the host was last told the user looks at. */
  private lookingSent: PaneId | null | undefined = undefined;
  private sidebarQueued = false;

  constructor(
    container: HTMLElement,
    private readonly host: Host,
    private readonly opts: WorkspaceOptions = {},
  ) {
    const platform = opts.platform ?? detectPlatform();
    this.keymap = new Keymap(platform);
    this.baseFont = this.fontSize = opts.view?.fontSize ?? DEFAULT_FONT_SIZE;
    applyChrome(KIBANN_DARK);
    const keyOf = (kind: "shortcuts" | "settings" | "sidebar") => () => this.keymap.keyFor({ kind });
    this.root = el("div", "workspace");
    // The screen decides where the sidebar, the tab bar and the panes go.
    const frame = el("div", "workspace-screen");
    const holder = el("div", "workspace-holder");
    this.sidebar = new Sidebar({
      pick: (id) => this.show(id),
      diff: (id) => host.openDiff(id),
      shortcuts: () => this.run({ kind: "shortcuts" }),
      themes: () => this.run({ kind: "themes" }),
      settings: () => this.run({ kind: "settings" }),
      update: () => void host.settings.installUpdate().catch((e) => this.notice(`Couldn't update: ${e}`)),
      keys: { shortcuts: keyOf("shortcuts"), settings: keyOf("settings"), sidebar: keyOf("sidebar") },
      picture: (id) => {
        const v = this.panes.get(id)?.view;
        return v ? { canvas: v.picture(), bg: css(v.grid.defaultBg), cursor: cursorAt(v.grid) } : null;
      },
    });
    this.tabBar = new TabBar({
      activate: (id) => {
        const t = this.tabs.find((x) => x.id === id);
        if (t) this.activate(t);
      },
      close: (id) => {
        const t = this.tabs.find((x) => x.id === id);
        for (const p of t ? panes(t.tree) : []) this.send({ t: "close", pane: p });
      },
      help: () => this.run({ kind: "shortcuts" }),
      helpKey: keyOf("shortcuts"),
    });
    this.stage = el("div", "stage");
    this.root.append(frame, holder, this.notices.el);

    const focusTerminal = () => this.focusedPane?.view?.focus();
    const notice = (text: string) => this.notice(text);
    this.overlays = new Overlays(this.root);
    this.sheet = new ShortcutSheet(this.overlays, this.keymap);
    this.asks = new AskDialog(this.overlays, focusTerminal);
    this.settings = new SettingsModal(this.overlays, host.settings, {
      keymap: this.keymap,
      defaultFontSize: opts.view?.fontSize ?? DEFAULT_FONT_SIZE,
      chooseTheme: () => this.run({ kind: "themes" }),
      onClose: focusTerminal,
    });
    this.themePicker = new ThemePicker(this.overlays, host.themes, focusTerminal);
    this.workspacePicker = new WorkspacePicker(this.overlays, host.workspaces, { onClose: focusTerminal, notice });
    this.screenPicker = new ScreenPicker(this.overlays, host.screens, {
      current: () => this.screens.name,
      preview: (now) => this.screens.show(now ?? this.screens.kept),
      onClose: focusTerminal,
      notice,
    });
    this.screens = new ScreenHost({
      root: this.root,
      frame,
      holder,
      stage: this.stage,
      native: { sidebar: this.sidebar.el, tabs: this.tabBar.el },
      parts: partSite(this, host),
      changed: () => {
        if (this.active) this.layout(this.active);
        this.updateBar();
      },
      notice,
    });
    this.paneOptions = {
      platform,
      view: opts.view,
      font: () => ({ size: this.fontSize, gen: this.fontGen }),
      focused: (p) => this.onPaneFocused(p),
      painted: (p) => this.sidebar.painted(p.id),
      titled: (p) => {
        this.updateBar();
        if (p === this.focusedPane) this.emitTitle();
      },
      ready: (p) => {
        this.showPanes();
        this.renderSidebar();
        p.view!.setActive(p.tab.focused === p.id);
        if (this.active === p.tab && p.tab.focused === p.id) p.view!.focus();
      },
      diff: (p) => host.openDiff(p.id),
      zoom: (p) => this.run({ kind: "zoom" }, p),
      openLink: (target) => host.openLink(target),
      contextMenu: host.contextMenu
        ? (p) => host.contextMenu!(p.id, { copy: !!p.view?.selectionText }, (a) => this.run(a, p))
        : undefined,
    };
    this.screens.show(DEFAULT_SCREEN);
    if (opts.firstRunHint) this.notices.hintOnce(this.keymap.keyFor({ kind: "shortcuts" }));
    container.append(this.root);

    const ro = new ResizeObserver(() => this.active && this.layout(this.active));
    ro.observe(this.stage);
    // What the user looks at changes with the window's focus too. After
    // the event: focus moving into a part's frame blurs the window first.
    const onWindowFocus = () => setTimeout(() => this.reportLooking(), 0);
    this.cleanups.push(
      () => ro.disconnect(),
      // Pulsing dots don't animate in a hidden window.
      on(document, "visibilitychange", () => this.root.classList.toggle("kibann-hidden", document.hidden)),
      on(window, "focus", onWindowFocus),
      on(window, "blur", onWindowFocus),
      on(window, "keydown", (e) => this.onKeyDown(e), { capture: true }),
    );
  }

  /** Whether the user is looking at the window. */
  windowFocused(): boolean {
    return this.host.windowFocused();
  }

  get focusedPane(): PaneView | null {
    return this.active ? (this.panes.get(this.active.focused) ?? null) : null;
  }

  /** The terminals block shows only the focused pane. */
  get solo(): boolean {
    return this.screens.solo;
  }

  /** The screen showing now. */
  get screenName(): string {
    return this.screens.name;
  }

  // ---- actions ----

  /**
   * Run an action from a shortcut, a menu item, the right-click menu or a
   * part. A shortcut never arrives as both its key and its menu item (macOS
   * has the only menu bar): the page prevents every key it maps, and WebKit
   * hands the menu only keys the page leaves alone.
   */
  run(action: Action, on: PaneView | null = this.focusedPane): void {
    const tab = on?.tab ?? this.active;
    switch (action.kind) {
      case "newTab":
        return this.send({ t: "new_tab", near: on?.id, focus: true });
      case "goToTab": {
        const t = action.index < 0 ? this.tabs[this.tabs.length - 1] : this.tabs[action.index];
        if (t) this.activate(t);
        return;
      }
      case "tabCycle":
        if (this.active && this.tabs.length > 1) {
          const i = this.tabs.indexOf(this.active);
          this.activate(this.tabs[(i + action.step + this.tabs.length) % this.tabs.length]);
        }
        return;
      case "shortcuts":
        return this.sheet.visible ? this.sheet.close() : this.sheet.show();
      case "settings":
        return this.settings.visible ? this.settings.close() : this.settings.show();
      case "workspaces":
      case "saveWorkspace":
        return void this.workspacePicker.open(action.kind === "workspaces" ? "open" : "save", on?.id ?? null);
      case "screens":
        return void this.screenPicker.open();
      case "screenCycle":
        return void this.screenPicker.cycle(action.step);
      case "screenReset":
        this.notice("Back to the default screen (View → Screen… to pick another).");
        return void this.host.screens.choose("default").catch((e) => this.notice(String(e)));
      case "themes":
        return void this.themePicker.open();
      case "fontSize": {
        const next = action.step === 0 ? this.baseFont : this.fontSize + action.step;
        return this.useFont(Math.min(FONT_SIZE_MAX, Math.max(FONT_SIZE_MIN, next)), false);
      }
      case "find":
        return on?.openFind();
      case "findStep":
        return on?.findStep(action.older);
      case "sidebar":
        this.sidebar.toggle();
        return this.renderSidebar();
    }
    if (!on || !tab) return;
    switch (action.kind) {
      case "close":
        return this.send({ t: "close", pane: on.id });
      case "split":
        return this.send({ t: "split", pane: on.id, dir: action.dir, focus: true });
      case "focusCycle":
        return this.focusPane(cycle(tab.tree, on.id, action.step));
      case "focus": {
        const next = neighbor(tab.tree, this.box(), on.id, action.toward);
        if (next !== null) this.focusPane(next);
        return;
      }
      case "resize": {
        const r = resizeTarget(tab.tree, this.box(), on.id, action.toward, RESIZE_STEP);
        if (r) this.send({ t: "set_ratio", tab: tab.id, path: r.path, ratio: r.ratio });
        return;
      }
      case "equalize":
        return this.send({ t: "equalize", tab: tab.id });
      case "zoom": {
        const zoom = tab.zoomed === null && panes(tab.tree).length > 1;
        return this.send({ t: "zoom", tab: tab.id, pane: zoom ? on.id : undefined });
      }
    }
  }

  /** A question from the app; `answer` gets the reply. */
  ask(q: Ask, answer: (yes: boolean) => void): void {
    this.asks.ask(q, answer);
  }

  /** Settings, on `tab` (What's New is the Updates tab). */
  openSettings(tab?: SettingsTab): void {
    this.settings.show(tab);
  }

  /** Where updating stands, for Settings → Updates and the sidebar's
   * update button. */
  setUpdateStatus(u: UpdateStatus): void {
    this.settings.setUpdate(u);
    this.sidebar.setUpdate(u.state === "ready" ? u.version : null);
  }

  /** The config file's path, problems and themes, for Settings. */
  setConfigInfo(info: ConfigInfo): void {
    this.settings.setInfo(info);
  }

  /** Show a pane whose agent waits for the user (the menu-bar icon's
   * "N agents are waiting"); false if none does. */
  showWaiting(): boolean {
    for (const [id, s] of Object.entries(this.status)) {
      if (s.state === "blocked" && this.panes.has(Number(id))) {
        this.show(Number(id));
        return true;
      }
    }
    return false;
  }

  /** Show `id`: its tab, focused. */
  show(id: PaneId): void {
    const p = this.panes.get(id);
    if (!p) return;
    if (this.active !== p.tab) this.activate(p.tab);
    this.focusPane(id);
  }

  send(a: LayoutAction): void {
    this.host.act(a).catch((e) => console.warn(`kibann: ${a.t} failed:`, e));
  }

  private onKeyDown(e: KeyboardEvent): void {
    const action = this.keymap.actionFor(e);
    if (this.overlays.key(e, action, (a) => this.run(a))) return;
    if (!action) return;
    e.preventDefault();
    e.stopPropagation();
    this.run(action);
  }

  // ---- what the daemon and the app say ----

  /**
   * Show `layout`: add and remove tabs and panes to match, then place them.
   * Keyboard focus moves only when the focused pane or the shown tab
   * changed, so a pane an agent opens in the background doesn't take it.
   */
  apply(layout: Layout): void {
    const hadTabs = this.tabs.length > 0;
    const before = this.active ? { tab: this.active.id, pane: this.active.focused } : null;
    const byId = new Map(this.tabs.map((t) => [t.id, t]));
    const next: Tab[] = layout.tabs.map((lt) => {
      const tab = byId.get(lt.id) ?? this.makeTab(lt.id, lt.tree, lt.focused);
      tab.tree = lt.tree;
      tab.title = lt.title ?? null;
      tab.focused = lt.focused;
      tab.zoomed = lt.zoomed;
      return tab;
    });
    for (const t of this.tabs) if (!next.includes(t)) t.el.remove();
    this.tabs.splice(0, this.tabs.length, ...next);

    const want = new Map<PaneId, Tab>();
    for (const t of next) for (const id of panes(t.tree)) want.set(id, t);
    for (const [id, p] of this.panes) {
      if (want.has(id)) continue;
      this.panes.delete(id);
      p.dispose();
    }
    for (const [id, tab] of want) {
      const p = this.panes.get(id);
      if (!p) this.addPane(tab, id);
      else if (p.tab !== tab) {
        p.tab = tab;
        tab.el.append(p.el);
      }
    }

    const active = next.find((t) => t.id === layout.active) ?? next[0] ?? null;
    if (this.active && this.active !== active) this.active.el.hidden = true;
    this.active = active;
    for (const t of next) {
      if (t === active) {
        t.el.hidden = false;
        this.layout(t);
      } else this.place(t);
      for (const id of panes(t.tree)) this.panes.get(id)?.setActive(id === t.focused);
    }
    if (active && (before?.tab !== active.id || before.pane !== active.focused)) {
      this.panes.get(active.focused)?.view?.focus();
    }
    this.updateBar();
    this.emitTitle();
    this.reportLooking();
    if (hadTabs && next.length === 0) this.host.empty();
  }

  /** Tell the host which pane the user looks at, when that changed: the
   * focused one of the shown tab, while the window has focus. */
  private reportLooking(): void {
    const tab = this.active;
    const pane = this.windowFocused() && tab ? (tab.zoomed ?? tab.focused) : null;
    if (pane === this.lookingSent) return;
    this.lookingSent = pane;
    this.host.looking(pane);
  }

  /** Show the daemon's agent status: pane dots, tab dots, the badge. */
  setStatus(map: StatusMap): void {
    const prev = this.status;
    this.status = map;
    if (this.statusSeen && this.notifyOn) {
      const looking = this.windowFocused() ? (this.focusedPane?.id ?? null) : null;
      for (const a of arrivals(prev, map, looking)) this.notify(a);
    }
    this.statusSeen = true;
    for (const p of this.panes.values()) this.showPaneDot(p);
    this.updateBar();
    const blocked = blockedCount(map);
    if (blocked !== this.blocked) {
      this.blocked = blocked;
      this.host.setBadge(blocked);
    }
  }

  private notify(a: Arrival): void {
    const p = this.panes.get(a.pane);
    if (!p) return;
    const who = agentName(a.agent);
    const title = a.state === "blocked" ? `${who} is waiting for you` : `${who} finished`;
    const place = this.git[String(a.pane)];
    const where = place?.git ? [place.git.repo, place.git.branch].filter(Boolean).join(" · ") : place?.shown;
    const body = [where, p.title].filter(Boolean).join(" — ");
    this.host.notify({ pane: a.pane, title, body });
  }

  /** The config file's settings: fonts, shortcuts and notifications. */
  setSettings(s: Settings): void {
    this.settings.setSettings(s);
    this.sidebar.setPreviews(s.sidebar_preview);
    this.notifyOn = s.agent_notifications;
    const keys = JSON.stringify(s.keybind);
    if (keys !== this.keybinds) {
      this.keybinds = keys;
      for (const e of this.keymap.set(s.keybind)) this.notice(`Config: ${e}`, 8000);
      this.sheet.rebuild();
      this.host.setMenuKeys(this.keymap.menuKeys());
    }
    const families = setFontFamilies(s.font_family);
    const base = s.font_size ?? this.opts.view?.fontSize ?? DEFAULT_FONT_SIZE;
    // A new size in the file replaces any zoom.
    const size = base !== this.baseFont ? base : this.fontSize;
    this.baseFont = base;
    this.useFont(size, families);
  }

  /** Use `size` in every pane (and new ones); `force` after the families
   * changed, when the size may not have. */
  private useFont(size: number, force: boolean): void {
    if (size === this.fontSize && !force) return;
    this.fontSize = size;
    this.fontGen++;
    for (const p of this.panes.values()) void p.view?.setFont(size);
  }

  /** Show the daemon's map of directories and checkouts. */
  setGit(map: GitMap): void {
    this.git = map;
    for (const p of this.panes.values()) p.header.show(map[String(p.id)]);
    this.updateBar();
  }

  /** Color the window around the terminals for `theme`. */
  setTheme(theme: Theme): void {
    this.theme = theme;
    applyChrome(theme);
    this.screens.themeChanged();
  }

  /** Show `text` in the corner for a while (see `Notices.show`). */
  notice(text: string, ms = 8000, action?: { label: string; run(): void }): void {
    this.notices.show(text, ms, action);
  }

  /** Show `now` and keep it: the config's screen (or a fix to it). */
  useScreen(now: ScreenNow): void {
    this.screens.kept = now;
    if (!this.screenPicker.visible) this.screens.show(now);
    if (now.problem) this.notice(`Screen: ${now.problem}`, 12000);
  }

  // ---- tabs and panes ----

  private makeTab(id: number, tree: Tree, focused: PaneId): Tab {
    const tab: Tab = { id, title: null, tree, focused, zoomed: null, el: el("div", "tab-stage") };
    tab.el.hidden = true;
    this.stage.append(tab.el);
    return tab;
  }

  /** Show `tab` now, and tell the daemon. */
  activate(tab: Tab): void {
    if (this.active !== tab) {
      if (this.active) this.active.el.hidden = true;
      this.active = tab;
      tab.el.hidden = false;
      this.layout(tab);
      this.updateBar();
      this.send({ t: "activate", tab: tab.id });
    }
    this.focusPane(tab.focused);
  }

  /** The tab bar, the sidebar and the parts show the window as it is now
   * (the sidebar after the current change settles). */
  private updateBar(): void {
    this.tabBar.update(partState(this));
    this.screens.changed();
    this.renderSidebar();
  }

  private renderSidebar(): void {
    if (this.sidebarQueued) return;
    this.sidebarQueued = true;
    queueMicrotask(() => {
      this.sidebarQueued = false;
      this.sidebar.update(partState(this), this.git);
    });
  }

  private emitTitle(): void {
    this.host.setTitle(this.focusedPane?.title || "Kibann Terminal");
  }

  private addPane(tab: Tab, id: PaneId): PaneView {
    const p = new PaneView(id, tab, this.host.transport(id), this.paneOptions);
    p.header.show(this.git[String(id)]);
    p.header.setActive(tab.focused === id);
    this.panes.set(id, p);
    this.showPaneDot(p);
    return p;
  }

  private showPaneDot(p: PaneView): void {
    showDot(p.dot, dotFor(this.status, p.id), this.status[String(p.id)]?.agent);
  }

  /** Focus a pane now (the daemon is told; same rules as the daemon). */
  focusPane(id: PaneId): void {
    const pane = this.panes.get(id);
    if (!pane) return;
    const tab = pane.tab;
    if (tab.zoomed !== null && tab.zoomed !== id) {
      tab.zoomed = null;
      this.layout(tab);
    }
    if (tab.focused !== id) {
      tab.focused = id;
      this.send({ t: "focus", pane: id });
    }
    this.updateActive(tab);
    if (tab === this.active) pane.view?.focus();
  }

  private onPaneFocused(pane: PaneView): void {
    const tab = pane.tab;
    if (tab.focused === pane.id) return;
    tab.focused = pane.id;
    this.send({ t: "focus", pane: pane.id });
    this.updateActive(tab);
  }

  private updateActive(tab: Tab): void {
    for (const id of panes(tab.tree)) this.panes.get(id)?.setActive(id === tab.focused);
    if (this.solo && tab === this.active) this.layout(tab);
    if (tab === this.active) {
      this.updateBar();
      this.emitTitle();
      this.reportLooking();
    }
  }

  // ---- layout ----

  private box(): Rect {
    return { x: 0, y: 0, w: this.stage.clientWidth, h: this.stage.clientHeight };
  }

  /** Position a tab's panes and dividers in the stage. */
  layout(tab: Tab): void {
    this.place(tab);
    if (tab.zoomed !== null || this.solo) {
      for (const d of tab.el.querySelectorAll(".divider")) d.remove();
      return;
    }
    makeDividers(
      tab.el,
      () => tab.tree,
      () => this.box(),
      () => this.stage.getBoundingClientRect(),
      {
        drag: (path, ratio) => {
          tab.tree = setRatio(tab.tree, path, ratio);
          this.place(tab);
        },
        drop: (path, ratio) => {
          this.layout(tab);
          this.focusPane(tab.focused);
          if (ratio !== null) this.send({ t: "set_ratio", tab: tab.id, path, ratio });
        },
      },
    );
  }

  /** Tell each pane whether it's on screen: hidden ones don't paint. */
  private showPanes(): void {
    for (const p of this.panes.values()) p.view?.setShown(p.tab === this.active && !p.el.hidden);
  }

  /** Position the panes only. */
  private place(tab: Tab): void {
    const els = panes(tab.tree).flatMap((id): Array<[PaneId, HTMLElement]> => {
      const p = this.panes.get(id);
      return p ? [[id, p.el]] : [];
    });
    place(els, paneRects(tab, this.box(), this.solo));
    this.showPanes();
    // Nothing observes sizes in a hidden page: measure here instead.
    if (document.hidden) for (const [id] of els) this.panes.get(id)?.view?.fit();
  }

  dispose(): void {
    for (const p of this.panes.values()) p.dispose();
    for (const c of this.cleanups) c();
    this.screens.dispose();
    this.sidebar.dispose();
    this.root.remove();
  }
}
