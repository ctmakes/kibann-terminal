import { describe, expect, it } from "vitest";
import type { AgentState } from "../../proto/generated/AgentState";
import type { PartPane } from "../../proto/generated/PartPane";
import { badgeSource, badgeTexts, groupPanes } from "./model";

const pane = (id: number, tab: number, place: { repo?: string; cwd?: string } = {}, state: AgentState | null = null): PartPane => ({
  id,
  tab,
  title: `p${id}`,
  focused: false,
  shown: false,
  cwd: place.cwd ?? (place.repo ? `/r/${place.repo}` : ""),
  repo: place.repo ?? null,
  branch: place.repo ? "main" : null,
  changed: 0,
  ahead: 0,
  behind: 0,
  agent: state ? "Claude Code" : null,
  state,
  since: state ? 0 : null,
  bg: "#000000",
  fg: "#ffffff",
});

describe("sidebar groups", () => {
  const panes = (states: Record<number, AgentState> = {}) => [
    pane(1, 0, { repo: "alpha" }, states[1]),
    pane(2, 0, { cwd: "~" }, states[2]),
    pane(3, 1, { repo: "beta" }, states[3]),
    pane(4, 1, { repo: "alpha" }, states[4]),
    pane(5, 2, {}, states[5]),
  ];

  it("groups by repository in order of first appearance", () => {
    const g = groupPanes(panes());
    expect(g.map((x) => [x.label, x.panes.map((p) => p.id)])).toEqual([
      ["alpha", [1, 4]],
      ["~", [2]],
      ["beta", [3]],
      ["…", [5]],
    ]);
  });

  it("puts groups needing attention first, keeping pane order", () => {
    const g = groupPanes(panes({ 3: "working", 2: "done", 4: "blocked" }));
    expect(g.map((x) => x.label)).toEqual(["alpha", "~", "beta", "…"]);
    const g2 = groupPanes(panes({ 3: "blocked" }));
    expect(g2.map((x) => x.label)).toEqual(["beta", "alpha", "~", "…"]);
  });
});

describe("rail badges", () => {
  it("use the program, else the directory for a shell", () => {
    expect(badgeSource("vim", "~/src/app")).toBe("vim");
    expect(badgeSource("shell", "~/src/app")).toBe("app");
    expect(badgeSource("-zsh", "~/src/app")).toBe("app");
    expect(badgeSource("shell", "~")).toBe("~");
    expect(badgeSource("shell", "/")).toBe("/");
    // A shell whose directory isn't known yet.
    expect(badgeSource("shell", "")).toBe("·");
    expect(badgeSource("zsh", "")).toBe("·");
  });

  it("are one letter, two where a neighbor would read the same", () => {
    expect(badgeTexts(["vim", "htop", "app"])).toEqual(["V", "H", "A"]);
    expect(badgeTexts(["kibann", "kubectl", "zsh"])).toEqual(["Ki", "Ku", "Z"]);
    // The same source twice reads the same: it's the same thing.
    expect(badgeTexts(["app", "app"])).toEqual(["A", "A"]);
    expect(badgeTexts(["~", "✳ Claude Code"])).toEqual(["~", "C"]);
  });
});
