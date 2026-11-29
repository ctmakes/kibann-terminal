// Settings (Cmd+,): a modal over the workspace with tabs down the left, as
// in Note67. The config file stays the source of truth: a change here is
// written to it, and comes back through the same path as an edit by hand.
// What each tab shows is in tabs.ts.

import type { SettingsApi } from "../../host";
import type { Keymap } from "../../keys/bindings";
import type { ConfigInfo } from "../../proto/generated/ConfigInfo";
import type { Settings } from "../../proto/generated/Settings";
import type { UpdateStatus } from "../../proto/generated/UpdateStatus";
import { el } from "../../ui/dom";
import { CLOSE } from "../../ui/icons";
import type { Overlay, Overlays } from "../../ui/overlay";
import { load, save } from "../../ui/store";
import { TAB_BODIES, TABS, type SettingsTab, type TabContext } from "./tabs";
import "../../ui/ui.css";
import "./settings.css";

export type { SettingsTab };

export interface SettingsHooks {
  keymap: Keymap;
  /** The size panes use without a `font-size` line. */
  defaultFontSize: number;
  /** Open the theme picker (Settings closes first). */
  chooseTheme(): void;
  /** Settings closed: focus goes back to the terminal. */
  onClose(): void;
}

const STORE = "kibann.settings.tab";
const ALL = TABS.flatMap((g) => g.tabs);

export class SettingsModal implements Overlay {
  readonly keys = "modal";
  readonly toggle = "settings";
  readonly el: HTMLDivElement;
  tab: SettingsTab = "general";
  private readonly panel: HTMLDivElement;
  private readonly nav: HTMLDivElement;
  private readonly title: HTMLDivElement;
  private readonly body: HTMLDivElement;
  /** What the tabs are drawn from. */
  private readonly ctx: TabContext;
  /** A redraw waiting for an input to lose focus. */
  private stale = false;

  constructor(
    private readonly overlays: Overlays,
    private readonly api: SettingsApi,
    private readonly hooks: SettingsHooks,
  ) {
    const t = load(STORE);
    if (ALL.some((x) => x.id === t)) this.tab = t as SettingsTab;
    this.ctx = {
      settings: null,
      info: null,
      update: null,
      fonts: undefined,
      changelog: null,
      keymap: hooks.keymap,
      defaultFontSize: hooks.defaultFontSize,
      api,
      save: (key, values) => void api.set(key, values).catch((e) => this.flash(`Couldn't save ${key}: ${e}`)),
      openConfig: (reveal) => void api.openConfig(reveal).catch((e) => this.flash(`Couldn't open the config file: ${e}`)),
      flash: (text) => this.flash(text),
      render: () => this.render(),
      chooseTheme: () => {
        this.close();
        hooks.chooseTheme();
      },
    };
    this.el = el("div", "settings-modal");
    this.el.hidden = true;
    this.el.addEventListener("mousedown", (e) => {
      if (e.target !== this.el) return;
      e.preventDefault();
      this.close();
    });
    this.nav = el("div", "settings-nav");
    this.title = el("div", "settings-title");
    const close = el("div", "settings-close");
    close.innerHTML = CLOSE;
    close.setAttribute("aria-label", "Close");
    close.addEventListener("click", () => this.close());
    this.body = el("div", "settings-body");
    // A redraw put off while typing happens when the field is left.
    this.body.addEventListener("focusout", () => {
      queueMicrotask(() => {
        if (this.stale && !this.typing()) this.render();
      });
    });
    const main = el("div", "settings-main", null, el("div", "settings-head", null, this.title, close), this.body);
    this.panel = el("div", "settings-panel", null, this.nav, main);
    this.panel.tabIndex = -1;
    this.el.append(this.panel);
    overlays.add(this);
  }

  get visible(): boolean {
    return !this.el.hidden;
  }

  // ---- open, close ----

  show(tab?: SettingsTab): void {
    if (tab) this.select(tab, false);
    this.overlays.opening(this);
    this.el.hidden = false;
    this.render();
    this.panel.focus();
    void this.load();
  }

  close(): void {
    if (!this.visible) return;
    this.el.hidden = true;
    this.overlays.closed(this);
    this.hooks.onClose();
  }

  select(tab: SettingsTab, draw = true): void {
    this.tab = tab;
    save(STORE, tab);
    if (draw) {
      this.render();
      this.body.scrollTop = 0;
    }
  }

  /** Fetch what the tabs show, then draw them again. */
  private async load(): Promise<void> {
    const c = this.ctx;
    const [info, update, changelog] = await Promise.all([
      this.api.info(),
      this.api.updateStatus(),
      c.changelog ? Promise.resolve(c.changelog) : this.api.changelog(),
    ]);
    c.info = info;
    c.update = update;
    c.changelog = changelog;
    if (c.fonts === undefined) c.fonts = await this.api.fonts();
    this.redraw();
  }

  // ---- what changed outside ----

  setSettings(s: Settings): void {
    this.ctx.settings = s;
    this.redraw();
  }

  setInfo(info: ConfigInfo): void {
    this.ctx.info = info;
    this.redraw();
  }

  setUpdate(u: UpdateStatus): void {
    this.ctx.update = u;
    this.renderNav();
    if (this.tab === "updates") this.redraw();
  }

  private typing(): boolean {
    const a = document.activeElement;
    return !!a && this.body.contains(a) && (a.tagName === "INPUT" || a.tagName === "SELECT");
  }

  /** Draw again, unless that would take the field being typed in away. */
  private redraw(): void {
    if (!this.visible) return;
    if (this.typing()) this.stale = true;
    else this.render();
  }

  // ---- drawing ----

  private render(): void {
    this.stale = false;
    this.renderNav();
    this.title.textContent = ALL.find((t) => t.id === this.tab)!.label;
    this.body.dataset.tab = this.tab;
    this.body.replaceChildren(...TAB_BODIES[this.tab](this.ctx));
  }

  private renderNav(): void {
    const items: HTMLElement[] = [el("div", "settings-nav-title", "Settings")];
    for (const g of TABS) {
      items.push(el("div", "settings-group", g.group));
      for (const t of g.tabs) {
        const icon = el("span", "settings-tab-icon");
        icon.innerHTML = t.icon;
        const b = el("div", "settings-tab", null, icon, el("span", "settings-tab-label", t.label));
        b.dataset.tab = t.id;
        b.setAttribute("role", "tab");
        b.setAttribute("aria-selected", String(t.id === this.tab));
        // An update waiting for a restart.
        if (t.id === "updates" && this.ctx.update?.state === "ready") b.append(el("span", "settings-update-dot"));
        b.addEventListener("mousedown", (e) => {
          e.preventDefault();
          this.select(t.id);
        });
        items.push(b);
      }
    }
    this.nav.replaceChildren(...items);
  }

  /** A line at the top of the tab, for a save that failed. */
  private flash(text: string): void {
    this.body.prepend(el("div", "settings-error", text));
  }
}
