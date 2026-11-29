// Keys as text: the modifiers (by the letters bindings use), how a key
// combination is shown (`⇧⌘B`, `Ctrl+Shift+B`), and as a menu accelerator.

import type { Platform } from "../term/input/keyboard";

/** Modifiers as a string of letters: c(trl) a(lt) s(hift) m(eta: Cmd/Super),
 * sorted (`normMods`) wherever two are compared. */
export type Mods = string;

interface Modifier {
  letter: string;
  /** On macOS, shown as. */
  mac: string;
  /** Elsewhere, shown as (and in a menu accelerator). */
  pc: string;
  /** In a macOS menu accelerator. */
  macMenu: string;
  /** Its names in the config's `keybind` lines (Ghostty's). */
  names: string[];
}

/** In the order a combination shows them (macOS's: ⌃⌥⇧⌘). */
export const MODIFIERS: readonly Modifier[] = [
  { letter: "c", mac: "⌃", pc: "Ctrl", macMenu: "Ctrl", names: ["ctrl", "control"] },
  { letter: "a", mac: "⌥", pc: "Alt", macMenu: "Alt", names: ["alt", "opt", "option"] },
  { letter: "s", mac: "⇧", pc: "Shift", macMenu: "Shift", names: ["shift"] },
  { letter: "m", mac: "⌘", pc: "Super", macMenu: "Cmd", names: ["super", "cmd", "command"] },
];

/** A menu accelerator lists Cmd (Super) first. */
const MENU_ORDER = ["m", "c", "a", "s"];

/** Sorted letters, so "ms" and "sm" compare equal. */
export const normMods = (m: Mods): Mods => [...m].sort().join("");

const KEY_NAMES: Record<string, string> = {
  BracketLeft: "[",
  BracketRight: "]",
  Comma: ",",
  Equal: "=",
  Minus: "−",
  Slash: "/",
  ArrowLeft: "←",
  ArrowRight: "→",
  ArrowUp: "↑",
  ArrowDown: "↓",
  PageUp: "PgUp",
  PageDown: "PgDn",
};

/** A `KeyboardEvent.code` as shown: `[`, `B`, `1`. */
export function keyName(code: string): string {
  return KEY_NAMES[code] ?? code.replace(/^(Key|Digit)/, "");
}

/** One key combination as shown: `⇧⌘B`, `Ctrl+Shift+B`. */
export function keyText(mods: Mods, key: string, platform: Platform): string {
  const on = MODIFIERS.filter((m) => mods.includes(m.letter));
  if (platform === "mac") return on.map((m) => m.mac).join("") + key;
  return on.map((m) => `${m.pc}+`).join("") + key;
}

/** A key combination as a menu accelerator: `Cmd+Shift+KeyD`. */
export function accelerator(mods: Mods, code: string, platform: Platform): string {
  const on = MENU_ORDER.map((l) => MODIFIERS.find((m) => m.letter === l)!).filter((m) => mods.includes(m.letter));
  return [...on.map((m) => (platform === "mac" ? m.macMenu : m.pc)), code].join("+");
}
