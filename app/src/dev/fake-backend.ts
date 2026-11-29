// The daemon's side of the harness: layout actions on the TypeScript model
// (model.ts), delivered back a moment later as the daemon would. Agent
// status and places are what a spec sets them to; the rules that make them
// (an agent finishing out of sight is "done") are the daemon's and tested
// there, so specs check what the window tells it instead (`lookingCalls`).

import type { Acted } from "../proto/generated/Acted";
import type { AgentState } from "../proto/generated/AgentState";
import type { Layout } from "../proto/generated/Layout";
import type { LayoutAction } from "../proto/generated/LayoutAction";
import type { PaneDir } from "../proto/generated/PaneDir";
import type { PaneStatus } from "../proto/generated/PaneStatus";
import type { Tree } from "../proto/generated/Tree";
import type { WorkspaceTree } from "../proto/generated/WorkspaceTree";
import { panes, type PaneId } from "../chrome/layout";
import { Model } from "./model";

/** Focus changes the app makes itself aren't sent back to it (as the daemon
 * does): a late echo could undo a newer click. */
function echoed(a: LayoutAction): boolean {
  return a.t !== "focus" && a.t !== "activate";
}

export class FakeBackend {
  readonly model: Model;
  private nextPane: number;
  /** Which pane each new pane was opened from (for its directory). */
  readonly origin = new Map<PaneId, PaneId | null>();
  onLayout: (layout: Layout) => void = () => {};
  onStatus: (map: Record<string, PaneStatus>) => void = () => {};
  onGit: (map: Record<string, PaneDir>) => void = () => {};
  private places: Record<string, PaneDir> = {};
  private status: Record<string, PaneStatus> = {};
  /** What the window said the user looks at, in order. */
  readonly lookingCalls: Array<PaneId | null> = [];

  constructor(layout?: Layout) {
    this.model = new Model(layout);
    const all = this.model.layout.tabs.flatMap((t) => panes(t.tree));
    this.nextPane = Math.max(0, ...all);
  }

  get layout(): Layout {
    return structuredClone(this.model.layout);
  }

  /** An action from the app. */
  act(a: LayoutAction): Promise<Acted> {
    return this.apply(a, echoed(a));
  }

  /** An action from someone else (an agent with the CLI): always delivered. */
  external(a: LayoutAction): Promise<Acted> {
    return this.apply(a, true);
  }

  looking(pane: PaneId | null): void {
    this.lookingCalls.push(pane);
  }

  /** A pane's agent is in `state` (null: no agent), as the daemon says. */
  setAgent(pane: PaneId, state: AgentState | null, agent = "claude"): void {
    const key = String(pane);
    const before = this.status[key];
    if (state === null) delete this.status[key];
    else this.status[key] = { agent, state, since: before?.state === state ? before.since : Date.now() };
    this.deliverStatus();
  }

  private deliverStatus(): void {
    const map = structuredClone(this.status);
    queueMicrotask(() => this.onStatus(map));
  }

  /** Where a pane is (null: unknown), as the daemon would report it. */
  setPlace(pane: PaneId, place: PaneDir | null): void {
    if (place) this.places[String(pane)] = place;
    else delete this.places[String(pane)];
    const map = structuredClone(this.places);
    queueMicrotask(() => this.onGit(map));
  }

  /** A pane's program exited. */
  exited(pane: PaneId): void {
    if (this.model.remove(pane)) this.deliver();
  }

  private apply(a: LayoutAction, deliver: boolean): Promise<Acted> {
    const m = this.model;
    let acted: Acted | null = null;
    switch (a.t) {
      case "new_tab": {
        const pane = ++this.nextPane;
        this.origin.set(pane, a.near ?? null);
        acted = { pane, tab: m.newTab(pane, a.focus) };
        break;
      }
      case "split": {
        if (!m.tabOf(a.pane)) break;
        const pane = ++this.nextPane;
        this.origin.set(pane, a.pane);
        acted = { pane, tab: m.split(a.pane, a.dir, pane, a.focus) };
        break;
      }
      case "close":
        if (m.remove(a.pane)) acted = { pane: a.pane, tab: null };
        break;
      case "focus":
        if (m.focus(a.pane)) acted = { pane: a.pane, tab: m.layout.active };
        break;
      case "activate":
        if (m.activate(a.tab)) acted = { pane: null, tab: a.tab };
        break;
      case "set_ratio":
        if (m.setRatio(a.tab, a.path, a.ratio)) acted = { pane: null, tab: a.tab };
        break;
      case "equalize":
        if (m.equalize(a.tab)) acted = { pane: null, tab: a.tab };
        break;
      case "zoom":
        if (m.zoom(a.tab, a.pane ?? null)) acted = { pane: a.pane ?? null, tab: a.tab };
        break;
      case "open_workspace": {
        const t = a.workspace;
        t.tabs.forEach((tab, i) => {
          const build = (n: WorkspaceTree): Tree =>
            n.kind === "leaf"
              ? { kind: "leaf", pane: ++this.nextPane }
              : { kind: "split", dir: n.dir, ratio: n.ratio, a: build(n.a), b: build(n.b) };
          const tree = build(tab.tree);
          const order = panes(tree);
          const focused = order[tab.focused] ?? order[0];
          const id = m.addTab(tree, focused, tab.title ?? null, i === t.active);
          if (i === t.active) acted = { pane: focused, tab: id };
        });
        break;
      }
    }
    if (!acted) return Promise.reject(new Error(`can't ${a.t}: no such pane or tab`));
    if (deliver) this.deliver();
    // A closed pane's agent is gone with it.
    if (a.t === "close" && this.status[String(a.pane)]) {
      delete this.status[String(a.pane)];
      this.deliverStatus();
    }
    return Promise.resolve(acted);
  }

  private deliver(): void {
    const layout = this.layout;
    queueMicrotask(() => this.onLayout(layout));
  }
}
