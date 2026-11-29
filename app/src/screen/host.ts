// The window's screen: the one kept (the config's) or one being tried, made
// into elements (engine.ts), with the window's own blocks (the terminals,
// the sidebar, the tab bar) and its parts' frames (parts.ts) in them.

import type { Chrome } from "../proto/generated/Chrome";
import type { PartTheme } from "../proto/generated/PartTheme";
import type { ScreenNow } from "../proto/generated/ScreenNow";
import { el } from "../ui/dom";
import { DEFAULT_SCREEN } from "./default";
import { ScreenView } from "./engine";
import { PartHost, type PartContext } from "./parts";

export interface ScreenSite {
  /** The window's root: the screen's chrome colors are set on it. */
  root: HTMLElement;
  /** Where the screen goes. */
  frame: HTMLElement;
  /** Keeps the terminals while a screen doesn't show them. */
  holder: HTMLElement;
  /** The terminals block. */
  stage: HTMLElement;
  /** The window's own parts, by name ("sidebar", "tabs"). */
  native: Record<string, HTMLElement>;
  /** What parts get; their theme takes the screen's chrome over it. */
  parts: Omit<PartContext, "theme" | "error"> & { theme(chrome: Chrome | undefined): PartTheme };
  /** The screen changed what's where: place the panes again, and say what
   * the window shows. */
  changed(): void;
  notice(text: string): void;
}

export class ScreenHost {
  /** The screen kept (not one being tried). */
  kept: ScreenNow = DEFAULT_SCREEN;
  private view: ScreenView | null = null;
  private parts: PartHost;
  /** The screen's variables set on the root (`chrome.colors`). */
  private vars: string[] = [];
  /** The terminals block shows only the focused pane. */
  solo = false;
  /** Part errors already shown, so a part failing every second says it once. */
  private readonly errors = new Set<string>();

  constructor(private readonly site: ScreenSite) {
    this.parts = this.makeParts();
  }

  /** The screen showing now. */
  get name(): string {
    return this.view?.name ?? this.kept.name;
  }

  /** Put `now` in the window (kept or being tried). */
  show(now: ScreenNow): void {
    const site = this.site;
    this.parts.dispose();
    this.parts = this.makeParts();
    this.view?.dispose();
    for (const e of [...Object.values(site.native), site.stage]) e.remove();
    for (const k of this.vars) site.root.style.removeProperty(k);
    this.vars = [];
    const chrome = now.screen.chrome;
    const vars: Array<[string, string]> = Object.entries(chrome.colors).map(([k, v]) => [`--k-${k}`, v]);
    if (chrome.font) vars.push(["--k-font", chrome.font]);
    for (const [k, v] of vars) {
      site.root.style.setProperty(k, v);
      this.vars.push(k);
    }
    let terminals = false;
    this.solo = false;
    this.view = new ScreenView(now.name, now.screen, {
      fill: (slot) => {
        const c = slot.content;
        if (c.tab !== undefined || c.pane !== undefined) {
          terminals = true;
          this.solo = c.pane !== undefined;
          slot.el.append(site.stage);
        } else if (c.part && site.native[c.part]) {
          slot.el.append(site.native[c.part]);
        } else if (c.part) {
          const part = now.parts[c.part];
          if (part) this.parts.mount(c.part, part, c.props, slot);
          else slot.el.append(el("div", "slot-problem", `no part ${c.part}`));
        }
      },
      onShown: (slot) => this.parts.shown(slot),
    });
    site.root.dataset.screen = now.name;
    site.frame.replaceChildren(this.view.el);
    if (!terminals) site.holder.append(site.stage);
    site.changed();
  }

  /** Show or hide a node of the screen; false when there's none. */
  setNode(id: string, how: "show" | "hide" | "toggle"): boolean {
    if (!this.view?.set(id, how)) return false;
    this.site.changed();
    return true;
  }

  /** What the window shows changed: tell the parts. */
  changed(): void {
    this.parts.changed();
  }

  themeChanged(): void {
    this.parts.themeChanged();
  }

  private makeParts(): PartHost {
    const p = this.site.parts;
    return new PartHost({
      ...p,
      theme: () => p.theme(this.view?.screen.chrome),
      error: (part, message) => {
        const key = `${part}:${message}`;
        if (this.errors.has(key)) return;
        this.errors.add(key);
        console.warn(`kibann: part ${part}: ${message}`);
        this.site.notice(`Part ${part}: ${message}`);
      },
    });
  }

  dispose(): void {
    this.parts.dispose();
    this.view?.dispose();
  }
}
