import { describe, expect, it } from "vitest";
import type { KeyLike } from "../term/input/keyboard";
import { Keymap, applyKeybinds } from "./bindings";

function key(code: string, mods: string): KeyLike {
  return {
    key: "", code, repeat: false, isComposing: false, keyCode: 0,
    ctrlKey: mods.includes("c"), altKey: mods.includes("a"), metaKey: mods.includes("m"), shiftKey: mods.includes("s"),
  };
}

describe("macOS", () => {
  const a = (code: string, mods: string) => new Keymap("mac").actionFor(key(code, mods));
  it("maps Ghostty's shortcuts", () => {
    expect(a("KeyT", "m")).toEqual({ kind: "newTab" });
    expect(a("KeyW", "m")).toEqual({ kind: "close" });
    expect(a("KeyD", "m")).toEqual({ kind: "split", dir: "row" });
    expect(a("KeyD", "ms")).toEqual({ kind: "split", dir: "column" });
    expect(a("ArrowLeft", "am")).toEqual({ kind: "focus", toward: "left" });
    expect(a("ArrowUp", "cm")).toEqual({ kind: "resize", toward: "up" });
    expect(a("Enter", "ms")).toEqual({ kind: "zoom" });
    expect(a("BracketRight", "m")).toEqual({ kind: "focusCycle", step: 1 });
    expect(a("BracketRight", "ms")).toEqual({ kind: "tabCycle", step: 1 });
    expect(a("Digit3", "m")).toEqual({ kind: "goToTab", index: 2 });
    expect(a("Digit9", "m")).toEqual({ kind: "goToTab", index: -1 });
    expect(a("Tab", "c")).toEqual({ kind: "tabCycle", step: 1 });
  });
  it("needs exactly those modifiers", () => {
    expect(a("KeyD", "cm")).toBeNull();
    expect(a("KeyT", "")).toBeNull();
    expect(a("KeyC", "m")).toBeNull(); // copy stays with the webview
  });
});

describe("Linux and Windows", () => {
  const a = (code: string, mods: string) => new Keymap("other").actionFor(key(code, mods));
  it("maps Ghostty's shortcuts", () => {
    expect(a("KeyT", "cs")).toEqual({ kind: "newTab" });
    expect(a("KeyO", "cs")).toEqual({ kind: "split", dir: "row" });
    expect(a("KeyE", "cs")).toEqual({ kind: "split", dir: "column" });
    expect(a("ArrowRight", "ca")).toEqual({ kind: "focus", toward: "right" });
    expect(a("PageDown", "c")).toEqual({ kind: "tabCycle", step: 1 });
    expect(a("Digit1", "a")).toEqual({ kind: "goToTab", index: 0 });
  });
  it("leaves terminal keys alone", () => {
    expect(a("KeyT", "c")).toBeNull(); // ^T
    expect(a("KeyD", "m")).toBeNull();
  });
});

describe("the config's keybind lines", () => {
  const press = (code: string, mods: { meta?: boolean; shift?: boolean } = {}): KeyLike => ({
    code,
    key: "",
    metaKey: !!mods.meta,
    shiftKey: !!mods.shift,
    ctrlKey: false,
    altKey: false,
    isComposing: false,
    repeat: false,
    keyCode: 0,
  });

  it("rebind, unbind and clear over the defaults, in order", () => {
    const d = new Keymap("mac").defaults();
    const { table, errors } = applyKeybinds(d, [
      "super+d=new_split:down",
      "super+t=unbind",
      "super+k=nonsense",
    ]);
    expect(errors).toEqual(['keybind = super+k=nonsense: unknown action "nonsense"']);
    expect(table.find((b) => b.mods === "m" && b.code === "KeyD")?.action).toEqual({ kind: "split", dir: "column" });
    expect(table.some((b) => b.code === "KeyT" && b.mods === "m")).toBe(false);
    expect(table).toHaveLength(d.length - 1);
    const cleared = applyKeybinds(d, ["clear", "super+n=new_tab"]).table;
    expect(cleared).toEqual([{ mods: "m", code: "KeyN", action: { kind: "newTab" } }]);
  });

  it("change what keys do, what's shown and the menu", () => {
    const k = new Keymap("mac");
    expect(k.set(["super+shift+s=toggle_sidebar", "super+shift+b=unbind"])).toEqual([]);
    expect(k.actionFor(press("KeyS", { meta: true, shift: true }))).toEqual({ kind: "sidebar" });
    expect(k.actionFor(press("KeyB", { meta: true, shift: true }))).toBeNull();
    expect(k.keyFor({ kind: "sidebar" })).toBe("⇧⌘S");
    const menu = k.menuKeys();
    expect(menu['{"kind":"sidebar"}']).toBe("Cmd+Shift+KeyS");
    expect(menu['{"kind":"newTab"}']).toBe("Cmd+KeyT");
    k.set(["super+t=unbind"]);
    expect(k.menuKeys()['{"kind":"newTab"}']).toBeNull();
    k.set([]);
    expect(k.all()).toEqual(k.defaults());
    expect(k.actionFor(press("KeyB", { meta: true, shift: true }))).toEqual({ kind: "sidebar" });
  });
});
