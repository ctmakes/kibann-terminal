// Agent status in the workspace: a dot on each agent pane and on each tab,
// from the daemon's status map (`ServerMsg::Status`).

import type { AgentState } from "../proto/generated/AgentState";
import type { PaneStatus } from "../proto/generated/PaneStatus";
import { el } from "../ui/dom";
import type { PaneId } from "./layout";
import "../ui/ui.css";
import "./status.css";

/** Every pane with an agent, by pane id (JSON object keys are strings). */
export type StatusMap = Record<string, PaneStatus>;

/** Most urgent first; idle shows nothing. */
const RANK: AgentState[] = ["blocked", "done", "working"];

/** How urgent `state` is: 0 (blocked) to 3 (idle, or no agent), as
 * kibann.js's `kibann.rank`. */
export function urgency(state: AgentState | null | undefined): number {
  const i = RANK.indexOf(state as AgentState);
  return i < 0 ? 3 : i;
}

/** The state a dot shows for `pane`, if any. */
export function dotFor(map: StatusMap, pane: PaneId): AgentState | null {
  const s = map[String(pane)]?.state;
  return s && s !== "idle" ? s : null;
}

/** The tab's dot: its most urgent pane (blocked > done > working). */
export function rollUp(map: StatusMap, panes: PaneId[]): AgentState | null {
  const states = new Set(panes.map((p) => dotFor(map, p)));
  return RANK.find((s) => states.has(s)) ?? null;
}

/** How many panes wait for the user (the Dock badge). */
export function blockedCount(map: StatusMap): number {
  return Object.values(map).filter((s) => s.state === "blocked").length;
}

/** An agent that started waiting or finished. */
export interface Arrival {
  pane: PaneId;
  state: "blocked" | "done";
  agent: string;
}

/** The panes whose agent has just started waiting for the user or just
 * finished (from `prev` to `next`), except `looking`, the pane the user is
 * looking at, if any. Finishing is `done`, or working to idle: the daemon
 * says idle for the focused pane even when the window is in the
 * background, which is when a notification matters most. */
export function arrivals(prev: StatusMap, next: StatusMap, looking: PaneId | null): Arrival[] {
  const out: Arrival[] = [];
  for (const [id, s] of Object.entries(next)) {
    const was = prev[id]?.state;
    if (Number(id) === looking || was === s.state) continue;
    if (s.state === "blocked") out.push({ pane: Number(id), state: "blocked", agent: s.agent });
    else if (s.state === "done" || (s.state === "idle" && was === "working"))
      out.push({ pane: Number(id), state: "done", agent: s.agent });
  }
  return out;
}

/** How a notification names an agent: `claude` is Claude Code. */
export function agentName(agent: string): string {
  if (agent === "claude") return "Claude Code";
  if (agent === "opencode") return "OpenCode";
  return agent ? agent[0].toUpperCase() + agent.slice(1) : "An agent";
}

/** A dot element (hidden until it has a state). */
export function makeDot(): HTMLSpanElement {
  const d = el("span", "agent-dot");
  d.hidden = true;
  return d;
}

/** Show `state` on `dot` (its color is the state's, in status.css). */
export function showDot(dot: HTMLElement, state: AgentState | null, agent?: string | null): void {
  dot.hidden = !state;
  if (state) dot.dataset.state = state;
  else delete dot.dataset.state;
  dot.title = !state ? "" : agent ? `${agent}: ${state}` : state;
}
