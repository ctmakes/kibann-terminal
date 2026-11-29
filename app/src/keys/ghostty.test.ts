import { describe, expect, it } from "vitest";
import { parseAction, parseKeybind, parseTrigger } from "./ghostty";

describe("keybind lines", () => {
  it("read Ghostty's triggers", () => {
    expect(parseTrigger("super+shift+d")).toEqual({ mods: "ms", code: "KeyD" });
    expect(parseTrigger("cmd+bracket_left")).toEqual({ mods: "m", code: "BracketLeft" });
    expect(parseTrigger("ctrl+alt+arrow_up")).toEqual({ mods: "ac", code: "ArrowUp" });
    expect(parseTrigger("super+=")).toEqual({ mods: "m", code: "Equal" });
    expect(parseTrigger("super++")).toEqual({ mods: "ms", code: "Equal" });
    expect(parseTrigger("super+digit_1")).toEqual({ mods: "m", code: "Digit1" });
    expect(parseTrigger("f3")).toEqual({ mods: "", code: "F3" });
    expect(parseTrigger("hyper+a")).toBe('unknown modifier "hyper"');
    expect(parseTrigger("ctrl+a>n")).toBe("key sequences aren't supported");
    expect(parseTrigger("global:super+a")).toBe('"global:" isn\'t supported');
  });

  it("read Ghostty's actions", () => {
    expect(parseAction("new_split:down")).toEqual({ kind: "split", dir: "column" });
    expect(parseAction("goto_split:next")).toEqual({ kind: "focusCycle", step: 1 });
    expect(parseAction("goto_split:top")).toEqual({ kind: "focus", toward: "up" });
    expect(parseAction("resize_split:left,20")).toEqual({ kind: "resize", toward: "left" });
    expect(parseAction("goto_tab:3")).toEqual({ kind: "goToTab", index: 2 });
    expect(parseAction("navigate_search:previous")).toEqual({ kind: "findStep", older: false });
    expect(parseAction("toggle_sidebar")).toEqual({ kind: "sidebar" });
    expect(parseAction("open_settings")).toEqual({ kind: "settings" });
    expect(parseAction("unbind")).toBe("unbind");
    expect(parseAction("toggle_quick_terminal")).toBe('unknown action "toggle_quick_terminal"');
  });

  it("read whole lines", () => {
    expect(parseKeybind(" clear ")).toEqual({ clear: true });
    expect(parseKeybind("super+=increase_font_size")).toEqual({ error: 'keybind = super+=increase_font_size: unknown key ""' });
    expect(parseKeybind("increase_font_size")).toEqual({ error: "keybind = increase_font_size: expected trigger=action" });
    expect(parseKeybind("super+==increase_font_size")).toEqual({ mods: "m", code: "Equal", action: { kind: "fontSize", step: 1 } });
    expect(parseKeybind("ctrl+a=unbind")).toEqual({ mods: "c", code: "KeyA", action: "unbind" });
    expect(parseKeybind("super+k=nonsense")).toEqual({ error: 'keybind = super+k=nonsense: unknown action "nonsense"' });
  });
});
