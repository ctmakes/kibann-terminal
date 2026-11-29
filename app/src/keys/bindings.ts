// The window's shortcuts (tabs, splits, its own windows): Ghostty's
// defaults for each platform, as the config's `keybind` lines change them.
// They are taken before the terminal sees the key.

import type { Command } from "../proto/generated/Command";
import type { Direction } from "../proto/generated/Direction";
import type { KeyLike, Platform } from "../term/input/keyboard";
import { parseKeybind } from "./ghostty";
import { accelerator, keyName, keyText, normMods, type Mods } from "./text";

/** What a shortcut or menu item does (proto's `Command`). */
export type Action = Command;

/** An action's identity: two equal actions have the same key. Menu items
 * carry it as their id (the app's menu bar). */
export const actionKey = (a: Action): string => JSON.stringify(a);

export interface Binding {
  mods: Mods;
  code: string;
  action: Action;
}

const ARROWS: Array<[string, Direction]> = [
  ["ArrowLeft", "left"],
  ["ArrowRight", "right"],
  ["ArrowUp", "up"],
  ["ArrowDown", "down"],
];

const DIGITS = ["1", "2", "3", "4", "5", "6", "7", "8", "9"].map((d) => `Digit${d}`);

function table(p: Platform): Binding[] {
  const b: Binding[] = [];
  const add = (mods: Mods, code: string, action: Action) => b.push({ mods, code, action });
  if (p === "mac") {
    add("m", "KeyT", { kind: "newTab" });
    add("m", "KeyW", { kind: "close" });
    add("m", "KeyD", { kind: "split", dir: "row" });
    add("ms", "KeyD", { kind: "split", dir: "column" });
    add("m", "BracketLeft", { kind: "focusCycle", step: -1 });
    add("m", "BracketRight", { kind: "focusCycle", step: 1 });
    for (const [code, toward] of ARROWS) {
      add("am", code, { kind: "focus", toward });
      add("cm", code, { kind: "resize", toward });
    }
    add("cm", "Equal", { kind: "equalize" });
    add("ms", "Enter", { kind: "zoom" });
    add("ms", "BracketLeft", { kind: "tabCycle", step: -1 });
    add("ms", "BracketRight", { kind: "tabCycle", step: 1 });
    DIGITS.forEach((code, i) => add("m", code, { kind: "goToTab", index: i === 8 ? -1 : i }));
    add("ms", "KeyB", { kind: "sidebar" });
    add("m", "Slash", { kind: "shortcuts" });
    add("m", "Comma", { kind: "settings" });
    add("m", "Equal", { kind: "fontSize", step: 1 });
    add("ms", "Equal", { kind: "fontSize", step: 1 }); // Cmd+Plus
    add("m", "Minus", { kind: "fontSize", step: -1 });
    add("m", "Digit0", { kind: "fontSize", step: 0 });
    add("m", "KeyF", { kind: "find" });
    add("m", "KeyG", { kind: "findStep", older: true });
    add("ms", "KeyG", { kind: "findStep", older: false });
    add("ms", "KeyL", { kind: "screenCycle", step: 1 });
    add("ms", "KeyK", { kind: "screenCycle", step: -1 });
  } else {
    add("cs", "KeyT", { kind: "newTab" });
    add("cs", "KeyW", { kind: "close" });
    add("cs", "KeyO", { kind: "split", dir: "row" });
    add("cs", "KeyE", { kind: "split", dir: "column" });
    add("cm", "BracketLeft", { kind: "focusCycle", step: -1 });
    add("cm", "BracketRight", { kind: "focusCycle", step: 1 });
    for (const [code, toward] of ARROWS) {
      add("ca", code, { kind: "focus", toward });
      add("cms", code, { kind: "resize", toward });
    }
    add("cms", "Equal", { kind: "equalize" });
    add("cs", "Enter", { kind: "zoom" });
    add("c", "PageUp", { kind: "tabCycle", step: -1 });
    add("c", "PageDown", { kind: "tabCycle", step: 1 });
    DIGITS.forEach((code, i) => add("a", code, { kind: "goToTab", index: i === 8 ? -1 : i }));
    add("cs", "KeyB", { kind: "sidebar" });
    // Not Ctrl+/: shells and editors take it (undo).
    add("cs", "Slash", { kind: "shortcuts" });
    add("c", "Comma", { kind: "settings" });
    // Ghostty's: Ctrl+= (and Ctrl+Plus), Ctrl+-, Ctrl+0.
    add("c", "Equal", { kind: "fontSize", step: 1 });
    add("cs", "Equal", { kind: "fontSize", step: 1 });
    add("c", "Minus", { kind: "fontSize", step: -1 });
    add("c", "Digit0", { kind: "fontSize", step: 0 });
    add("cs", "KeyF", { kind: "find" });
    add("", "F3", { kind: "findStep", older: true });
    add("s", "F3", { kind: "findStep", older: false });
    add("cs", "KeyL", { kind: "screenCycle", step: 1 });
    add("cs", "KeyK", { kind: "screenCycle", step: -1 });
  }
  add("acs", "Escape", { kind: "screenReset" });
  add("c", "Tab", { kind: "tabCycle", step: 1 });
  add("cs", "Tab", { kind: "tabCycle", step: -1 });
  return b;
}

/** The shortcuts after `lines` (the config's `keybind` values, in order)
 * change `defaults`, and a message for each line that couldn't be used. */
export function applyKeybinds(defaults: Binding[], lines: string[]): { table: Binding[]; errors: string[] } {
  let table = defaults.map((b) => ({ ...b, mods: normMods(b.mods) }));
  const errors: string[] = [];
  for (const line of lines) {
    const k = parseKeybind(line);
    if ("clear" in k) table = [];
    else if ("error" in k) errors.push(k.error);
    else {
      table = table.filter((b) => !(b.code === k.code && b.mods === k.mods));
      if (k.action !== "unbind") table.push({ mods: k.mods, code: k.code, action: k.action });
    }
  }
  return { table, errors };
}

function modsOf(e: KeyLike): Mods {
  return (e.ctrlKey ? "c" : "") + (e.altKey ? "a" : "") + (e.metaKey ? "m" : "") + (e.shiftKey ? "s" : "");
}

/** The shortcuts on one platform: what each key does, and the keys of each
 * action (for the shortcut sheet, tooltips and the menu bar). */
export class Keymap {
  /** The config's version of the defaults, once it has `keybind` lines. */
  private custom: Binding[] | null = null;
  /** `all()` with sorted modifiers, for matching keys. */
  private sorted: Binding[] | null = null;

  constructor(readonly platform: Platform) {}

  /** Every shortcut: the defaults in the order they're defined, as the
   * config changed them. */
  all(): Binding[] {
    return this.custom ?? table(this.platform);
  }

  /** The defaults, without the config's changes. */
  defaults(): Binding[] {
    return table(this.platform);
  }

  /** Use the config's `keybind` lines (none: the defaults). Returns a
   * message per line that couldn't be used. */
  set(lines: string[]): string[] {
    this.sorted = null;
    if (lines.length === 0) {
      this.custom = null;
      return [];
    }
    const { table: t, errors } = applyKeybinds(table(this.platform), lines);
    this.custom = t;
    return errors;
  }

  /** The action for a keydown, if it is one of the shortcuts. */
  actionFor(e: KeyLike): Action | null {
    if (e.isComposing) return null;
    this.sorted ??= this.all().map((b) => ({ ...b, mods: normMods(b.mods) }));
    const m = normMods(modsOf(e));
    return this.sorted.find((b) => b.code === e.code && b.mods === m)?.action ?? null;
  }

  /** The first key for `action` as shown (`⇧⌘B`), or "" when it has none. */
  keyFor(action: Action): string {
    const want = actionKey(action);
    const b = this.all().find((x) => actionKey(x.action) === want);
    return b ? keyText(b.mods, keyName(b.code), this.platform) : "";
  }

  /** Every action's first key as a menu accelerator (`Cmd+Shift+KeyD`), by
   * `actionKey` (the menu items' ids); null for an action the config left
   * without a key, so its menu item shows none. */
  menuKeys(): Record<string, string | null> {
    const out: Record<string, string | null> = {};
    for (const b of this.defaults()) out[actionKey(b.action)] = null;
    for (const b of this.all()) {
      const id = actionKey(b.action);
      if (!out[id]) out[id] = accelerator(b.mods, b.code, this.platform);
    }
    return out;
  }
}
