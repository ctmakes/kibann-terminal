// The theme picker (View → Theme…). Moving through it previews each theme
// live on the real panes; Enter (or a click) keeps it, Esc goes back to the
// one in use before.

import type { ThemeApi } from "../../host";
import type { ThemeEntry } from "../../proto/generated/ThemeEntry";
import { el } from "../../ui/dom";
import type { Overlays } from "../../ui/overlay";
import { Picker } from "../../ui/picker";

/** Wait this long on a row before previewing it, so holding an arrow key
 * doesn't recolor every pane for every row passed. */
const PREVIEW_MS = 60;

export class ThemePicker {
  readonly picker: Picker<ThemeEntry>;
  private timer = 0;
  /** The theme in use when the picker opened. */
  private original = "";

  constructor(
    overlays: Overlays,
    private readonly api: ThemeApi,
    /** Called after it closes, to put focus back in the terminal. */
    private readonly onClose: () => void,
  ) {
    this.picker = overlays.add(
      new Picker<ThemeEntry>(overlays, {
        kind: "theme",
        hint: "↑↓ preview   ↩ keep   esc cancel",
        name: (t) => t.name,
        words: (t) => `${t.name} ${t.dark ? "dark" : "light"}`,
        row: (t) => [
          el("span", "picker-name", t.name),
          el("span", "picker-tag", (t.name === this.original ? "in use · " : "") + (t.dark ? "dark" : "light")),
        ],
        none: () => "No theme matches.",
        moved: (t) => this.previewSoon(t),
        pick: (t) => this.done(t),
        cancel: () => this.done(undefined),
      }),
    );
  }

  async open(): Promise<void> {
    if (this.picker.visible) return;
    this.original = this.api.current();
    this.picker.show("Search themes");
    const all = await this.api.list();
    this.picker.setItems(all, (t) => t.name === this.original);
  }

  /** Closed: keep `pick`, or go back to the original. */
  private done(pick: ThemeEntry | undefined): void {
    clearTimeout(this.timer);
    this.picker.hide();
    if (pick) void this.api.choose(pick.name);
    else void this.api.preview(null);
    this.onClose();
  }

  private previewSoon(t: ThemeEntry | undefined): void {
    clearTimeout(this.timer);
    if (!t) return;
    this.timer = window.setTimeout(() => void this.api.preview(t.name), PREVIEW_MS);
  }
}
