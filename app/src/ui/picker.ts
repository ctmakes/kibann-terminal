// A searchable list over the window (the theme, workspace and screen
// pickers): a field, the rows that match every word typed, and a hint.
// Arrows move, Enter picks, Esc (or a click outside) cancels; what moving
// and picking do is the owner's.

import { el } from "./dom";
import type { Overlay, Overlays } from "./overlay";
import "./ui.css";
import "./picker.css";

/** Why the selection moved. */
export type Moved = "key" | "search" | "click";

export interface PickerOptions<T> {
  /** Its class beside `picker`, for its size and rows. */
  kind: string;
  hint: string;
  /** A row's content. */
  row(item: T): Array<Node | string>;
  /** A row's `data-name`. */
  name(item: T): string;
  /** The text a search matches each word against. */
  words(item: T): string;
  /** Enter, or a click on a row (a double click, with `clickSelects`). */
  pick(item: T | undefined): void;
  /** Esc, a click outside, or another overlay opening. */
  cancel(): void;
  /** The selection moved to `item`. */
  moved?(item: T | undefined, why: Moved): void;
  /** What the list says when nothing matches (undefined: no line at all). */
  none?(): string | undefined;
  /** A click on a row selects it; a double click picks. */
  clickSelects?: boolean;
  /** A click on a row, instead of selecting or picking it. */
  click?(item: T, i: number): void;
  /** Whether rows can be selected now (no: only typed text counts). */
  selectable?(): boolean;
  /** What was typed changed, before the rows are searched again. */
  typed?(): void;
  /** The field losing focus cancels, instead of a click outside: for a
   * picker that leaves the window in view and takes clicks there. */
  cancelOnBlur?: boolean;
}

export class Picker<T> implements Overlay {
  readonly keys = "field";
  readonly el: HTMLDivElement;
  readonly input: HTMLInputElement;
  readonly hint: HTMLDivElement;
  private readonly list: HTMLDivElement;
  visible = false;
  private items: T[] = [];
  shown: T[] = [];
  at = 0;

  constructor(
    private readonly overlays: Overlays,
    private readonly o: PickerOptions<T>,
  ) {
    this.el = el("div", `picker ${o.kind}`);
    this.el.hidden = true;
    this.input = el("input", "picker-input");
    this.input.spellcheck = false;
    this.input.addEventListener("input", () => {
      o.typed?.();
      this.filter();
    });
    this.input.addEventListener("keydown", (e) => this.onKey(e));
    if (o.cancelOnBlur) {
      // Clicking away keeps nothing: back to where it was.
      this.input.addEventListener("blur", () => {
        if (this.visible) setTimeout(() => this.visible && document.activeElement !== this.input && this.close(), 0);
      });
    } else {
      this.el.addEventListener("mousedown", (e) => {
        if (e.target !== this.el) return;
        e.preventDefault();
        this.close();
      });
    }
    this.list = el("div", "picker-list");
    this.hint = el("div", "picker-hint", o.hint);
    this.el.append(el("div", "picker-panel", null, this.input, this.list, this.hint));
  }

  /** Open it with an empty field, focused, and no rows yet. */
  show(placeholder: string): void {
    this.overlays.opening(this);
    this.visible = true;
    this.el.hidden = false;
    this.input.value = "";
    this.input.placeholder = placeholder;
    this.input.focus();
    this.items = [];
    this.filter();
  }

  /** Close it, keeping what's picked (the owner has done that). */
  hide(): void {
    if (!this.visible) return;
    this.visible = false;
    this.el.hidden = true;
    this.overlays.closed(this);
  }

  /** Close it, keeping nothing. */
  close(): void {
    if (!this.visible) return;
    this.hide();
    this.o.cancel();
  }

  /** The rows to search; `select` picks the one selected, without `moved`. */
  setItems(items: T[], select?: (item: T) => boolean): void {
    this.items = items;
    this.filter(select);
  }

  get current(): T | undefined {
    return this.selectable() ? this.shown[this.at] : undefined;
  }

  get query(): string {
    return this.input.value.trim();
  }

  private selectable(): boolean {
    return this.o.selectable?.() ?? true;
  }

  /** The rows matching every word typed; the first selected, or `select`'s. */
  filter(select?: (item: T) => boolean): void {
    const words = this.query.toLowerCase().split(/\s+/).filter(Boolean);
    this.shown = this.items.filter((t) => {
      const hay = this.o.words(t).toLowerCase();
      return words.every((w) => hay.includes(w));
    });
    this.at = select ? Math.max(0, this.shown.findIndex(select)) : 0;
    this.render();
    if (!select) this.o.moved?.(this.current, "search");
  }

  private render(): void {
    const rows: HTMLElement[] = this.shown.map((t, i) => {
      const row = el("div", "picker-row", null, ...this.o.row(t));
      row.dataset.name = this.o.name(t);
      row.addEventListener("mousedown", (e) => {
        e.preventDefault();
        if (this.o.click) this.o.click(t, i);
        else if (this.o.clickSelects) this.select(i, "click");
        else {
          this.at = i;
          this.o.pick(t);
        }
      });
      if (this.o.clickSelects) row.addEventListener("dblclick", () => this.o.pick(this.current));
      return row;
    });
    const none = this.o.none?.();
    if (rows.length === 0 && none !== undefined) rows.push(el("div", "picker-none", none));
    this.list.replaceChildren(...rows);
    this.mark();
  }

  /** Select row `i` (kept in range). */
  select(i: number, why: Moved): void {
    if (!this.selectable() || this.shown.length === 0) return;
    this.at = Math.max(0, Math.min(this.shown.length - 1, i));
    this.mark();
    this.o.moved?.(this.current, why);
  }

  /** Show which row is selected, and keep it in view. */
  private mark(): void {
    const on = this.selectable();
    [...this.list.children].forEach((r, j) => r.classList.toggle("current", on && j === this.at && r.classList.contains("picker-row")));
    if (on) this.list.children[this.at]?.scrollIntoView({ block: "nearest" });
  }

  private onKey(e: KeyboardEvent): void {
    const by: Record<string, number> = { ArrowDown: 1, ArrowUp: -1, PageDown: 10, PageUp: -10 };
    if (e.key in by) this.select(this.at + by[e.key], "key");
    else if (e.key === "Enter") this.o.pick(this.current);
    else if (e.key === "Escape") this.close();
    else return; // typing goes to the field
    e.preventDefault();
  }
}
