// View → Screen…: the screens to pick from. Moving through the list shows
// each one at once; Enter keeps it (the config's `screen`), Esc goes back.

import type { ScreenApi } from "../../host";
import type { ScreenEntry } from "../../proto/generated/ScreenEntry";
import type { ScreenNow } from "../../proto/generated/ScreenNow";
import { el } from "../../ui/dom";
import type { Overlays } from "../../ui/overlay";
import { Picker } from "../../ui/picker";

export class ScreenPicker {
  readonly picker: Picker<ScreenEntry>;
  /** The screen showing when it opened, to go back to. */
  private from = "";
  private trying = "";

  constructor(
    overlays: Overlays,
    private readonly api: ScreenApi,
    private readonly opts: {
      /** The screen shown now. */
      current(): string;
      /** Show `now` for a moment (null: back to the kept one). */
      preview(now: ScreenNow | null): void;
      onClose(): void;
      notice(text: string): void;
    },
  ) {
    this.picker = overlays.add(
      new Picker<ScreenEntry>(overlays, {
        kind: "screens",
        hint: "↑↓ to try · Enter to keep · Esc to go back · kibann skill show screens to make one",
        name: (s) => s.name,
        words: (s) => `${s.name} ${s.about ?? ""}`,
        row: (s) => [
          el("div", "picker-top", null, el("span", "picker-name", s.name), el("span", "picker-tag", s.builtin ? "built in" : "yours")),
          el("div", "picker-about", s.about ?? ""),
        ],
        clickSelects: true,
        cancelOnBlur: true,
        // Clearing the search leaves the screen as it is.
        moved: (s, why) => s && (why !== "search" || this.picker.query !== "") && void this.tryOn(s.name),
        pick: (s) => void this.keep(s),
        cancel: () => this.cancel(),
      }),
    );
  }

  get visible(): boolean {
    return this.picker.visible;
  }

  async open(): Promise<void> {
    if (this.picker.visible) return;
    this.from = this.trying = this.opts.current();
    this.picker.show("Screens");
    let all: ScreenEntry[] = [];
    try {
      all = await this.api.list();
    } catch (e) {
      this.opts.notice(`Couldn't list the screens: ${e}`);
    }
    // Typed while the list came: try the first match.
    this.picker.setItems(all, this.picker.query ? undefined : (s) => s.name === this.from);
  }

  /** Step to the next screen (Cmd+Shift+L) without opening the list. */
  async cycle(step: 1 | -1): Promise<void> {
    const all = await this.api.list();
    if (all.length === 0) return;
    const i = all.findIndex((s) => s.name === this.opts.current());
    const next = all[(i + step + all.length) % all.length];
    await this.api.choose(next.name).catch((e) => this.opts.notice(`Couldn't use ${next.name}: ${e}`));
  }

  private async tryOn(name: string): Promise<void> {
    if (name === this.trying) return;
    this.trying = name;
    try {
      const now = await this.api.load(name);
      if (this.trying === name && this.picker.visible) this.opts.preview(now);
    } catch (e) {
      if (this.trying === name) this.opts.notice(String(e));
    }
  }

  private async keep(s: ScreenEntry | undefined): Promise<void> {
    this.close();
    if (!s) return;
    try {
      await this.api.choose(s.name);
    } catch (e) {
      this.opts.notice(`Couldn't use ${s.name}: ${e}`);
      this.opts.preview(null);
    }
  }

  private cancel(): void {
    this.opts.onClose();
    if (this.trying !== this.from) this.opts.preview(null);
  }

  private close(): void {
    this.picker.hide();
    this.opts.onClose();
  }
}
