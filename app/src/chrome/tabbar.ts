// The tab bar: a button per tab (its state dot, title and number, a close
// button) and "?" for the shortcut sheet. Shown only with two tabs or more.
// It shows the window as parts see it (PartState), as screens address it.

import type { PartState } from "../proto/generated/PartState";
import { el } from "../ui/dom";
import { tooltip } from "../ui/tooltip";
import { makeDot, showDot } from "./status";
import "../ui/ui.css";
import "./tabbar.css";

export interface TabButton {
  readonly el: HTMLDivElement;
  /** The tab's agent state dot. */
  readonly dot: HTMLSpanElement;
  readonly label: HTMLSpanElement;
  readonly number: HTMLSpanElement;
}

export interface TabBarOptions {
  activate(tab: number): void;
  close(tab: number): void;
  /** "?" was clicked. */
  help(): void;
  /** The shortcut sheet's key, for "?"'s tooltip. */
  helpKey(): string;
}

export class TabBar {
  readonly el: HTMLDivElement;
  /** Each tab's button, by tab id. */
  readonly buttons = new Map<number, TabButton>();
  /** "?", kept last. */
  private readonly help: HTMLDivElement;

  constructor(private readonly opts: TabBarOptions) {
    this.el = el("div", "tab-bar");
    this.el.hidden = true;
    this.help = el("div", "tab-help", "?");
    tooltip(this.help, "Keyboard shortcuts", opts.helpKey);
    this.help.addEventListener("mousedown", (e) => {
      e.preventDefault(); // keep focus in the terminal
      opts.help();
    });
    this.el.append(this.help);
  }

  /** A button for tab `id`. A middle click or × closes the tab, a click
   * shows it. */
  private button(id: number): TabButton {
    const x = el("span", "tab-close", "×");
    const dot = makeDot();
    const label = el("span", "tab-title");
    // Its number: Cmd+1–8 goes to it (Ctrl elsewhere).
    const number = el("span", "tab-number");
    const b = el("div", "tab", null, x, dot, label, number);
    b.addEventListener("mousedown", (e) => {
      e.preventDefault(); // keep focus in the terminal
      if (e.button === 1 || e.target === x) this.opts.close(id);
      else if (e.button === 0) this.opts.activate(id);
    });
    const button = { el: b, dot, label, number };
    this.buttons.set(id, button);
    return button;
  }

  /** Show the tabs of `state`, in its order, each titled with its focused
   * pane's branch after its name. */
  update(state: PartState): void {
    const keep = new Set(state.tabs.map((t) => t.id));
    for (const [id, b] of this.buttons) {
      if (keep.has(id)) continue;
      b.el.remove();
      this.buttons.delete(id);
    }
    this.el.hidden = state.tabs.length < 2;
    state.tabs.forEach((t, i) => {
      const b = this.buttons.get(t.id) ?? this.button(t.id);
      const branch = state.panes.find((p) => p.id === t.focused)?.branch;
      const title = t.title + (branch ? ` · ${branch}` : "");
      b.el.classList.toggle("active", t.active);
      b.label.textContent = title;
      b.el.title = title;
      b.number.textContent = String(i + 1);
      showDot(b.dot, t.state === "idle" ? null : t.state);
      this.el.append(b.el);
    });
    this.el.append(this.help);
  }
}
