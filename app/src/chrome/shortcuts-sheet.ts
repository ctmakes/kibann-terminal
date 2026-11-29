// The keyboard shortcut sheet (Cmd+/, Help → Keyboard Shortcuts): every
// shortcut, grouped. The workspace's keys come from the keymap itself, so the
// sheet can't fall out of date; the terminal's own keys are listed here.

import { actionKey, type Action, type Binding, type Keymap } from "../keys/bindings";
import { keyName, keyText } from "../keys/text";
import type { Platform } from "../term/input/keyboard";
import { el } from "../ui/dom";
import type { Overlay, Overlays } from "../ui/overlay";
import "../ui/ui.css";
import "./shortcuts-sheet.css";

export interface SheetRow {
  label: string;
  /** Alternatives, each shown as one key chip. */
  keys: string[];
}

export interface SheetGroup {
  title: string;
  rows: SheetRow[];
}

const isArrow = (code: string) => code.startsWith("Arrow");
const isDigit = (code: string) => code.startsWith("Digit");

/**
 * The keys for a row doing `actions` (one per direction or number): the nth
 * binding of each action makes the nth alternative. Arrows and digits under
 * the same modifiers collapse to `⌥⌘ Arrows` and `⌘1–8`.
 */
function keysFor(actions: Action[], table: Binding[], platform: Platform): string[] {
  const per = actions.map((a) => table.filter((b) => actionKey(b.action) === actionKey(a)));
  const n = Math.max(0, ...per.map((bs) => bs.length));
  const out: string[] = [];
  for (let i = 0; i < n; i++) {
    const bs = per.map((list) => list[i]).filter((b): b is Binding => !!b);
    if (bs.length === 0) continue;
    const mods = bs[0].mods;
    const oneMods = bs.every((b) => b.mods === mods);
    if (bs.length > 1 && oneMods && bs.every((b) => isArrow(b.code))) {
      out.push(keyText(mods, platform === "mac" ? " Arrows" : "Arrows", platform));
    } else if (bs.length > 2 && oneMods && bs.every((b) => isDigit(b.code))) {
      out.push(keyText(mods, `${keyName(bs[0].code)}–${keyName(bs[bs.length - 1].code)}`, platform));
    } else {
      out.push(bs.map((b) => keyText(b.mods, keyName(b.code), platform)).join(" / "));
    }
  }
  return out;
}

const DIRS = ["left", "right", "up", "down"] as const;

/** Every shortcut in `keymap`, grouped. */
export function sheetFor(keymap: Keymap): SheetGroup[] {
  const { platform } = keymap;
  const table = keymap.all();
  const row = (label: string, ...actions: Action[]): SheetRow => ({ label, keys: keysFor(actions, table, platform) });
  const mac = platform === "mac";
  const k = (mods: string, key: string) => keyText(mods, key, platform);
  const groups: SheetGroup[] = [
    {
      title: "Tabs",
      rows: [
        row("New tab", { kind: "newTab" }),
        row("Previous / next tab", { kind: "tabCycle", step: -1 }, { kind: "tabCycle", step: 1 }),
        row(
          "Tab 1–8",
          ...[0, 1, 2, 3, 4, 5, 6, 7].map((index): Action => ({ kind: "goToTab", index })),
        ),
        row("Last tab", { kind: "goToTab", index: -1 }),
      ],
    },
    {
      title: "Panes",
      rows: [
        row("Split right / down", { kind: "split", dir: "row" }, { kind: "split", dir: "column" }),
        row("Close pane", { kind: "close" }),
        row("Previous / next pane", { kind: "focusCycle", step: -1 }, { kind: "focusCycle", step: 1 }),
        row("Pane in a direction", ...DIRS.map((toward): Action => ({ kind: "focus", toward }))),
        row("Resize pane", ...DIRS.map((toward): Action => ({ kind: "resize", toward }))),
        row("Equalize panes", { kind: "equalize" }),
        row("Zoom pane", { kind: "zoom" }),
      ],
    },
    {
      title: "Window",
      rows: [
        row("Sidebar", { kind: "sidebar" }),
        row("Keyboard shortcuts", { kind: "shortcuts" }),
        row("Settings", { kind: "settings" }),
        row("Bigger / smaller text", { kind: "fontSize", step: 1 }, { kind: "fontSize", step: -1 }),
        row("Default text size", { kind: "fontSize", step: 0 }),
      ],
    },
    {
      title: "Find",
      rows: [
        row("Find", { kind: "find" }),
        row("Next / previous match", { kind: "findStep", older: true }, { kind: "findStep", older: false }),
      ],
    },
    {
      title: "Terminal",
      rows: [
        { label: "Copy / paste", keys: [mac ? `${k("m", "C")} / ${k("m", "V")}` : `${k("cs", "C")} / ${k("cs", "V")}`] },
        { label: "Scroll a page", keys: [`${k("s", "PgUp")} / ${k("s", "PgDn")}`] },
        { label: "Top / bottom of scrollback", keys: [mac ? `${k("m", "Home")} / ${k("m", "End")}` : `${k("s", "Home")} / ${k("s", "End")}`] },
        { label: "Open a link", keys: [mac ? "⌘-click" : "Ctrl+click"] },
        { label: "Select a rectangle", keys: [mac ? "⌥-drag" : "Alt+drag"] },
        { label: "Select in mouse programs", keys: [mac ? "⇧-drag" : "Shift+drag"] },
        ...(mac
          ? [
              { label: "Start / end of line", keys: [`${k("m", "←")} / ${k("m", "→")}`] },
              { label: "Word left / right", keys: [`${k("a", "←")} / ${k("a", "→")}`] },
              { label: "Delete the line", keys: [k("m", "⌫")] },
            ]
          : []),
      ],
    },
  ];
  return groups.map((g) => ({ ...g, rows: g.rows.filter((r) => r.keys.length > 0) }));
}

/** Every shortcut in `keymap` in columns of groups: the sheet's body, and
 * Settings → Shortcuts. */
export function sheetGrid(keymap: Keymap): HTMLDivElement {
  const groups = sheetFor(keymap).map((g) =>
    el(
      "div",
      "shortcut-group",
      null,
      el("div", "shortcut-group-title", g.title),
      ...g.rows.map((r) =>
        el("div", "shortcut-row", null, el("span", "shortcut-label", r.label), ...r.keys.map((k) => el("kbd", "shortcut-key", k))),
      ),
    ),
  );
  return el("div", "shortcut-grid", null, ...groups);
}

/** The sheet itself: an overlay over the workspace. */
export class ShortcutSheet implements Overlay {
  readonly keys = "glance";
  readonly toggle = "shortcuts";
  readonly el: HTMLDivElement;

  constructor(
    private readonly overlays: Overlays,
    private readonly keymap: Keymap,
  ) {
    this.el = el("div", "shortcut-sheet");
    this.el.hidden = true;
    // Any click closes it, and keeps focus in the terminal.
    this.el.addEventListener("mousedown", (e) => {
      e.preventDefault();
      this.close();
    });
    this.rebuild();
    overlays.add(this);
  }

  get visible(): boolean {
    return !this.el.hidden;
  }

  /** Fill it from the shortcuts in use (again, after the config changed them). */
  rebuild(): void {
    const head = el("div", "shortcut-head", null, el("div", "shortcut-title", "Keyboard Shortcuts"), el("div", "shortcut-hint", "Esc to close"));
    this.el.replaceChildren(el("div", "shortcut-panel", null, head, sheetGrid(this.keymap)));
  }

  show(): void {
    this.overlays.opening(this);
    this.el.hidden = false;
  }

  close(): void {
    this.el.hidden = true;
    this.overlays.closed(this);
  }
}
