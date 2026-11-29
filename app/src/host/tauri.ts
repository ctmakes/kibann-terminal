// The Host in the app: every command the page sends the app and every
// event it gets back go through here (and ipc.ts, the typed names).

import { Channel } from "@tauri-apps/api/core";
import { Menu, MenuItem, PredefinedMenuItem } from "@tauri-apps/api/menu";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { PaneId } from "../chrome/layout";
import type { Workspace } from "../chrome/workspace";
import type { Acted, Host, ScreenApi, SettingsApi, ThemeApi, WorkspaceApi } from "../host";
import { decodeFrame } from "../proto/decode";
import type { Ask } from "../proto/generated/Ask";
import type { ClientMsg } from "../proto/generated/ClientMsg";
import type { Command } from "../proto/generated/Command";
import type { ConfigInfo } from "../proto/generated/ConfigInfo";
import type { Frame } from "../proto/generated/Frame";
import type { InputEvent } from "../proto/generated/InputEvent";
import type { Layout } from "../proto/generated/Layout";
import type { LayoutAction } from "../proto/generated/LayoutAction";
import type { PaneDir } from "../proto/generated/PaneDir";
import type { PaneStatus } from "../proto/generated/PaneStatus";
import type { Reply } from "../proto/generated/Reply";
import type { Resize } from "../proto/generated/Resize";
import type { ScreenEntry } from "../proto/generated/ScreenEntry";
import type { ScreenNow } from "../proto/generated/ScreenNow";
import type { Settings } from "../proto/generated/Settings";
import type { ThemeEntry } from "../proto/generated/ThemeEntry";
import type { ThemeNow } from "../proto/generated/ThemeNow";
import type { UpdateReady } from "../proto/generated/UpdateReady";
import type { UpdateStatus } from "../proto/generated/UpdateStatus";
import type { WorkspaceEntry } from "../proto/generated/WorkspaceEntry";
import type { Transport } from "../term/transport";
import { invoke, listen } from "./ipc";

type Of<U, T> = Extract<U, { t: T }>;
/** A daemon message that gets no reply. */
type Message = Exclude<ClientMsg, { req: number }>;
/** A daemon request, without its number (the app sets it). */
type Request = ClientMsg extends infer M ? (M extends { req: number } ? Omit<M, "req"> : never) : never;

/** Send the daemon `msg`, in order with the others. */
function send(msg: Message): void {
  void invoke("daemon_send", { msg }).catch(() => {});
}

/** Ask the daemon; the reply must be a `t` one. */
async function request<T extends Reply["t"]>(msg: Request, t: T): Promise<Of<Reply, T>> {
  const reply = await invoke<Reply>("daemon_request", { msg: { ...msg, req: 0 } });
  if (reply.t !== t) throw new Error(`the daemon answered ${reply.t}, not ${t}`);
  return reply as Of<Reply, T>;
}

export function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/**
 * One session (pane) over Tauri: frames over a Channel, input as commands.
 * The daemon starts sessions; this only shows one.
 */
export class TauriTransport implements Transport {
  private released = false;
  private onFrame: ((frame: Frame) => void) | null = null;
  private channel: Channel<unknown> | null = null;

  constructor(readonly id: PaneId) {}

  async attach(onFrame: (frame: Frame) => void): Promise<void> {
    this.onFrame = onFrame;
    await this.open();
  }

  /**
   * Frames over a fresh channel, starting with a full one. A channel can
   * wedge for good: a large message goes by a fetch, and when that fails
   * (as around sleep) the channel holds every later message, waiting in
   * order for the lost one.
   */
  async reattach(): Promise<void> {
    if (this.onFrame && !this.released) await this.open();
  }

  private async open(): Promise<void> {
    const onFrame = this.onFrame!;
    const channel = new Channel<unknown>();
    if (this.channel) this.channel.onmessage = () => {};
    this.channel = channel;
    channel.onmessage = (raw) => {
      if (this.channel === channel) onFrame(decodeFrame(raw));
    };
    await invoke("term_attach", { id: this.id, channel });
    if (this.released) this.close();
  }

  input(event: InputEvent): void {
    send({ t: "input", pane: this.id, event });
  }

  resize(size: Resize): void {
    send({ t: "resize", pane: this.id, size });
  }

  ack(seq: number): void {
    send({ t: "ack", pane: this.id, seq });
  }

  requestFull(): void {
    send({ t: "request_full", pane: this.id });
  }

  /** The pane left the layout: stop routing its frames here. */
  close(): void {
    this.released = true;
    void invoke("term_release", { id: this.id });
  }
}

export class TauriHost implements Host {
  /** The window, once `listen` connects it. */
  private ws: Workspace | null = null;
  /** The theme kept (the config's, for the system's appearance). */
  private themeName = "";
  /** The service went away (and its panes with it): not a reason to quit. */
  private serviceLost = false;
  /** The diff viewer's split for each pane it was opened from. */
  private readonly diffs = new Map<PaneId, PaneId>();

  async act(action: LayoutAction): Promise<Acted> {
    const { pane, tab } = await request({ t: "act", action }, "acted");
    return { pane, tab };
  }

  looking(pane: PaneId | null): void {
    send({ t: "looking", pane });
  }

  transport(pane: PaneId): Transport {
    return new TauriTransport(pane);
  }

  // Themes: the app keeps the choice (config file, system appearance) and
  // colors the terminals through the daemon; the window follows.
  readonly themes: ThemeApi = {
    list: () => invoke<ThemeEntry[]>("theme_list"),
    preview: (name) => invoke("theme_preview", { name }),
    choose: (name) => invoke("theme_choose", { name }),
    current: () => this.themeName,
  };

  // Settings writes the config file; the file's watcher applies it.
  readonly settings: SettingsApi = {
    set: (key, values) => invoke("settings_set", { key, values }),
    info: () => invoke<ConfigInfo>("config_info"),
    openConfig: (reveal) => invoke("config_open", { reveal }),
    fonts: () => invoke<string[] | null>("fonts_list"),
    updateStatus: () => invoke<UpdateStatus>("update_status"),
    checkUpdates: () => invoke("update_check", { quiet: true }),
    installUpdate: () => invoke("update_install"),
    changelog: () => invoke<[string, string]>("changelog"),
    openUrl: (url) => void invoke("open_link", { target: url }),
  };

  readonly workspaces: WorkspaceApi = {
    list: (pane) => invoke<WorkspaceEntry[]>("workspaces_list", { pane }),
    open: (entry, pane) => invoke<boolean>("workspace_open", { name: entry.name, path: entry.path ?? null, pane }),
    save: (name, force) => invoke<string>("workspace_save", { name, force }),
  };

  readonly screens: ScreenApi = {
    current: () => invoke<ScreenNow>("screen_current"),
    list: () => invoke<ScreenEntry[]>("screen_list"),
    load: (name) => invoke<ScreenNow>("screen_load", { name }),
    choose: (name) => invoke("screen_choose", { name }),
    exec: (part, program, args, cwd, timeout) => invoke("part_exec", { part, program, args, cwd, timeout }),
  };

  setTitle(title: string): void {
    void getCurrentWindow().setTitle(title);
  }

  /** The last pane closed: quit, unless the service went away instead. */
  empty(): void {
    if (!this.serviceLost) void invoke("app_quit");
  }

  /** The Dock icon shows how many agents wait for the user (macOS). */
  setBadge(count: number): void {
    void invoke("set_badge", { count });
  }

  notify({ pane, title, body }: { pane: PaneId; title: string; body: string }): void {
    void invoke("notify", { pane, title, body });
  }

  windowFocused(): boolean {
    return document.hasFocus();
  }

  setMenuKeys(keys: Record<string, string | null>): void {
    void invoke("menu_keys", { keys });
  }

  openLink(target: string): void {
    void invoke("open_link", { target });
  }

  /** ●N opens the diff viewer (`kibann pane diff P --view`, the daemon's
   * own `kibann`) in a split beside the pane; again, it focuses that split. */
  openDiff(pane: PaneId): void {
    const run = async () => {
      const open = this.diffs.get(pane);
      if (open !== undefined && this.ws?.panes.has(open)) return this.ws.show(open);
      const made = await this.act({ t: "split", pane, dir: "row", argv: ["kibann", "pane", "diff", `p${pane}`, "--view"], focus: true });
      if (made.pane !== null) this.diffs.set(pane, made.pane);
    };
    run().catch((e) => console.warn("kibann: diff:", e));
  }

  /** The native right-click menu. Copy and Paste go through the webview, so
   * they arrive as DOM copy and paste events and take the same path as
   * Cmd+C/V. */
  contextMenu(_pane: PaneId, can: { copy: boolean }, run: (action: Command) => void): void {
    const show = async () => {
      const item = (text: string, action: Command) => MenuItem.new({ text, action: () => run(action) });
      const items = [];
      if (can.copy) items.push(await PredefinedMenuItem.new({ item: "Copy" }));
      items.push(
        await PredefinedMenuItem.new({ item: "Paste" }),
        await PredefinedMenuItem.new({ item: "Separator" }),
        await item("Split Right", { kind: "split", dir: "row" }),
        await item("Split Down", { kind: "split", dir: "column" }),
        await PredefinedMenuItem.new({ item: "Separator" }),
        await item("Close", { kind: "close" }),
      );
      await (await Menu.new({ items })).popup();
    };
    void show();
  }

  // ---- startup ----

  /** The theme in use, before the window is made. */
  async themeNow(): Promise<ThemeNow> {
    const now = await invoke<ThemeNow>("theme_current");
    this.themeName = now.name;
    return now;
  }

  settingsNow(): Promise<Settings> {
    return invoke<Settings>("settings_current");
  }

  /** The running version. */
  async version(): Promise<string> {
    return (await invoke<[string, string]>("changelog"))[1];
  }

  /** The layout now; it comes again as "layout" events whenever it changes. */
  async watchLayout(): Promise<Layout> {
    return (await request({ t: "watch" }, "layout")).layout;
  }

  /** KIBANN_LAYOUT: splits and tabs to start with ("right,down,tab"). */
  devLayout(): Promise<string | null> {
    return invoke<string | null>("dev_layout");
  }

  /** Reopen the saved tabs and splits, with fresh shells; how many panes. */
  async restoreLayout(): Promise<number> {
    return (await request({ t: "restore" }, "restored")).panes;
  }

  /** Release builds have a stricter CSP than dev, the harness and the
   * tests (0.7.0 lost its layout to it): say what it blocks, where it shows. */
  logCspViolations(): void {
    document.addEventListener("securitypolicyviolation", (e) => {
      const what = e.blockedURI || "inline";
      const where = e.sourceFile ? ` at ${e.sourceFile}:${e.lineNumber}` : "";
      const message = `CSP ${e.effectiveDirective} blocked ${what}${where}`;
      console.error(message);
      void invoke("log", { message });
    });
  }

  /** Show what the app tells the window, from now on. */
  async listen(ws: Workspace): Promise<void> {
    this.ws = ws;
    // Fonts and notifications, from the config file; edits apply live.
    await listen<Settings>("settings", (e) => ws.setSettings(e.payload));
    await listen<ThemeNow>("theme", (e) => {
      this.themeName = e.payload.name;
      ws.setTheme(e.payload.theme);
    });
    await listen<string>("notice", (e) => ws.notice(e.payload));
    // The config's screen, and again whenever it or its files change.
    await listen<ScreenNow>("screen", (e) => ws.useScreen(e.payload));
    void this.screens.current().then((now) => ws.useScreen(now));
    // A new version is downloaded: offer to restart into it (shells keep
    // running in the daemon).
    await listen<UpdateReady>("update-ready", (e) =>
      ws.notice(`Kibann Terminal ${e.payload.version} is ready.`, 0, {
        label: "Restart to update",
        run: () => void invoke("update_install").catch((err) => ws.notice(`Couldn't update: ${err}`)),
      }),
    );
    // A notification was clicked: show the pane it's about.
    await listen<number>("focus-pane", (e) => ws.show(e.payload));
    await listen<UpdateStatus>("update-status", (e) => ws.setUpdateStatus(e.payload));
    await listen<ConfigInfo>("config-info", (e) => ws.setConfigInfo(e.payload));
    // What's New (Help menu, the menu-bar icon, or the notice after an
    // update): the release notes in Settings → Updates.
    await listen("whats-new", () => ws.openSettings("updates"));
    // The menu-bar icon: "N agents are waiting" shows one.
    await listen("show-waiting", () => ws.showWaiting());
    // The window came back (menu-bar icon, Dock) after its last pane
    // closed: start a shell, as at launch.
    await listen("window-shown", () => {
      if (ws.panes.size === 0) void this.act({ t: "new_tab", focus: true });
    });
    // Menu bar items (macOS) carry the action as JSON in their id.
    await listen<string>("menu-action", (e) => ws.run(JSON.parse(e.payload) as Command));
    // The daemon owns the layout and sends it now and whenever it changes
    // (an agent split a pane, a shell exited), all as "layout" events, in
    // order. Panes still running from before (the app was closed, or the
    // page reloaded) come back as they were.
    await listen<Layout>("layout", (e) => ws.apply(e.payload));
    // The service ended (it crashed or was stopped), and its shells with
    // it. The app starts another, reopens the saved tabs, then says so.
    await listen("service-lost", () => {
      this.serviceLost = true;
      ws.apply({ tabs: [], active: null });
      ws.notice("The terminal service stopped. Starting it again…", 15000);
    });
    await listen<number>("service-back", (e) => {
      this.serviceLost = false;
      const n = e.payload;
      ws.notice(`The terminal service started again${n > 0 ? `; reopened ${n === 1 ? "1 pane" : `${n} panes`}` : ""}.`, 6000);
    });
    // The app's questions: the ones asked before the page listened, then
    // each as it comes.
    const ask = (q: Ask) => ws.ask(q, (yes) => void invoke("ask_answer", { id: q.id, yes }));
    await listen<Ask>("ask", (e) => ask(e.payload));
    for (const q of await invoke<Ask[]>("ask_pending")) ask(q);
    // Agent status comes the same way, right after the first layout.
    await listen<Record<string, PaneStatus>>("agent-status", (e) => ws.setStatus(e.payload));
    await listen<Record<string, PaneDir>>("pane-git", (e) => ws.setGit(e.payload));
  }
}
