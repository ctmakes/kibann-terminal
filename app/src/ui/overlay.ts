// What opens over the window: Settings, the pickers, the shortcut sheet (and
// any in-page dialog). One is open at a time; opening one closes the other.
// Each says how it takes the keyboard while open, and `Overlays.key` goes
// by that before the window's shortcuts get the key.

/** How an open overlay takes the keyboard. */
export type OverlayKeys =
  /** Its field takes every key. The window's shortcuts do nothing, and are
   * prevented: on macOS WebKit hands a key the page leaves alone to the
   * menu bar, which would run it behind the overlay. */
  | "field"
  /** Esc closes it, and so does its own shortcut (`toggle`); the other
   * shortcuts do nothing (prevented). Its fields get their keys. */
  | "modal"
  /** Any key but a modifier closes it, and then does what it would (its
   * own shortcut only closes it). Modifiers alone don't, so a shortcut can
   * be pressed to try it. */
  | "glance";

/** Keys that alone don't close a glance, so a shortcut can be pressed to
 * try it. */
const MODIFIERS = ["Shift", "Control", "Alt", "Meta"];

export interface Overlay {
  readonly el: HTMLElement;
  readonly keys: OverlayKeys;
  /** The shortcut (an action's kind) that opens and closes it. */
  readonly toggle?: string;
  /** Close it, as Esc would. */
  close(): void;
}

export class Overlays {
  private current: Overlay | null = null;

  constructor(private readonly root: HTMLElement) {}

  /** Put `o` in the window (hidden until it opens). */
  add<T extends Overlay>(o: T): T {
    this.root.append(o.el);
    return o;
  }

  /** The one open, if any. */
  get open(): Overlay | null {
    return this.current;
  }

  /** `o` is opening: the one open closes first. */
  opening(o: Overlay): void {
    const was = this.current;
    if (was && was !== o) was.close();
    this.current = o;
  }

  /** `o` closed. */
  closed(o: Overlay): void {
    if (this.current === o) this.current = null;
  }

  /** Key `e` (the shortcut `action`, if it is one) as the open overlay
   * takes it; `run` does a shortcut. False when none is open, and the
   * window's shortcuts get it. */
  key<A extends { kind: string }>(e: KeyboardEvent, action: A | null, run: (a: A) => void): boolean {
    const o = this.current;
    if (!o) return false;
    // Its own shortcut, if it has one (`toggle`).
    const own = action !== null && action.kind === o.toggle;
    if (o.keys === "field") {
      if (action) e.preventDefault();
      return true;
    }
    if (o.keys === "modal") {
      if (e.key === "Escape" || own) {
        e.preventDefault();
        e.stopPropagation();
        if (e.key === "Escape") o.close();
        else run(action!);
      } else if (action) e.preventDefault();
      return true;
    }
    if (MODIFIERS.includes(e.key)) return false;
    e.preventDefault();
    e.stopPropagation();
    // Its own shortcut closes it by toggling.
    if (!own) o.close();
    if (action) run(action);
    return true;
  }
}
