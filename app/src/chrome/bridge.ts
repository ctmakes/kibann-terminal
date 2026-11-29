// Between the window and its parts (screen/parts.ts): the window as parts
// see it, the theme they get, and what their actions do. Parts' API is in
// parts/kibann.d.ts.

import type { Host } from "../host";
import type { Chrome } from "../proto/generated/Chrome";
import type { PartState } from "../proto/generated/PartState";
import type { PartTheme } from "../proto/generated/PartTheme";
import type { Theme } from "../proto/generated/Theme";
import type { ScreenSite } from "../screen/host";
import type { PartAction } from "../screen/parts";
import { fontStack } from "../term/metrics";
import { css } from "../term/painter/color";
import { paneThumbnail } from "../term/painter/thumbnail";
import { panes, type PaneId } from "./layout";
import { paneName, type GitMap, type PaneView } from "./pane";
import { agentName, blockedCount, rollUp, type StatusMap } from "./status";
import { chromeFor, isDark } from "./theme";
import type { Tab, Workspace } from "./workspace";

/** What a tab is called: the name it was given, or its focused pane's. */
export function tabName(t: Tab, all: ReadonlyMap<PaneId, PaneView>): string {
  return t.title || paneName(all.get(t.focused)?.title);
}

/** The window's state, as far as parts are told. */
export interface WindowView {
  readonly tabs: readonly Tab[];
  readonly active: Tab | null;
  readonly panes: ReadonlyMap<PaneId, PaneView>;
  readonly status: StatusMap;
  readonly git: GitMap;
  /** The terminals block shows only the focused pane. */
  readonly solo: boolean;
  readonly screenName: string;
  windowFocused(): boolean;
}

const hex = (c: number | undefined, or: string) => (c === undefined ? or : css(c));

/** The window as parts see it, and as the sidebar and tab bar show it. */
export function partState(w: WindowView): PartState {
  const tabs = w.tabs.map((t) => ({
    id: t.id,
    title: tabName(t, w.panes),
    active: t === w.active,
    panes: panes(t.tree),
    focused: t.focused,
    state: rollUp(w.status, panes(t.tree)),
  }));
  const all = w.tabs.flatMap((t) =>
    panes(t.tree).flatMap((id) => {
      const p = w.panes.get(id);
      if (!p) return [];
      const place = w.git[String(id)];
      const g = place?.git ?? null;
      const st = w.status[String(id)];
      const onScreen = t === w.active && (t.zoomed === null ? !w.solo || t.focused === id : t.zoomed === id);
      return [
        {
          id,
          tab: t.id,
          title: paneName(p.title),
          focused: t.focused === id,
          shown: onScreen,
          cwd: place?.shown ?? "",
          repo: g?.repo ?? null,
          branch: g?.branch ?? g?.detached ?? null,
          changed: g?.changed ?? 0,
          ahead: g?.ahead ?? 0,
          behind: g?.behind ?? 0,
          agent: st ? agentName(st.agent) : null,
          state: st?.state ?? null,
          since: st?.since ?? null,
          bg: hex(p.view?.grid.defaultBg, "#000000"),
          fg: hex(p.view?.grid.defaultFg, "#ffffff"),
        },
      ];
    }),
  );
  return {
    tabs,
    panes: all,
    focused: w.active?.focused ?? null,
    screen: w.screenName,
    blocked: blockedCount(w.status),
    windowFocused: w.windowFocused(),
  };
}

/** The window's colors and fonts for parts: the theme's chrome, with the
 * screen's own colors over it. */
export function partTheme(theme: Theme, chrome: Chrome | undefined): PartTheme {
  const colors: Record<string, string> = {};
  for (const [k, v] of Object.entries(chromeFor(theme))) colors[k.replace(/^--k-/, "")] = v;
  for (const [k, v] of Object.entries(chrome?.colors ?? {})) colors[k] = v;
  return {
    colors,
    font: chrome?.font ?? "-apple-system, system-ui, sans-serif",
    mono: fontStack(),
    dark: isDark(theme),
  };
}

/** What parts get from the window `w` and its host (screen/host.ts). */
export function partSite(w: Workspace, host: Host): ScreenSite["parts"] {
  return {
    state: () => partState(w),
    theme: (chrome) => partTheme(w.theme, chrome),
    run: (part, action, args) => runPartAction(w, host, part, action, args),
    exec: (part, program, args, cwd, timeout) => host.screens.exec(part, program, args, cwd, timeout),
    thumbnail: async (pane, width, height) => {
      const view = w.panes.get(pane)?.view;
      return view ? paneThumbnail(view, width, height) : null;
    },
    key: (k, granted) => {
      const action = w.keymap.actionFor({ ...k, repeat: false, isComposing: false, keyCode: 0 });
      if (!action || (action.kind === "close" && !granted.type)) return;
      w.run(action);
    },
    release: () => w.focusedPane?.view?.focus(),
  };
}

/** Do what part `part` asked: `action` with arguments `a` (checked here:
 * they come from a part). */
export async function runPartAction(
  w: Workspace,
  host: Host,
  part: string,
  action: PartAction,
  a: Record<string, unknown>,
): Promise<unknown> {
  const num = (k: string): number => {
    const v = a[k];
    if (typeof v !== "number" || !Number.isInteger(v)) throw new Error(`${action}: ${k} must be a pane or tab id`);
    return v;
  };
  const pane = (k = "pane"): PaneView => {
    const p = w.panes.get(num(k));
    if (!p) throw new Error(`${action}: no pane ${String(a[k])}`);
    return p;
  };
  const str = (k: string): string => {
    if (typeof a[k] !== "string") throw new Error(`${action}: ${k} must be text`);
    return a[k] as string;
  };
  switch (action) {
    case "pane.focus":
      w.show(pane().id);
      return null;
    case "tab.activate": {
      const t = w.tabs.find((x) => x.id === num("tab"));
      if (!t) throw new Error(`tab.activate: no tab ${String(a.tab)}`);
      w.activate(t);
      return null;
    }
    case "tab.new":
      w.send({ t: "new_tab", near: a.near === undefined ? w.focusedPane?.id : pane("near").id, focus: true });
      return null;
    case "pane.split": {
      const p = a.pane === undefined ? w.focusedPane : pane();
      if (!p) throw new Error("pane.split: no pane");
      const dir = a.direction === "down" ? "column" : a.direction === "right" ? "row" : null;
      if (!dir) throw new Error(`pane.split: direction is "right" or "down"`);
      w.send({ t: "split", pane: p.id, dir, focus: true });
      return null;
    }
    case "pane.close":
      w.send({ t: "close", pane: pane().id });
      return null;
    case "pane.zoom": {
      const p = a.pane === undefined ? w.focusedPane : pane();
      if (p) w.run({ kind: "zoom" }, p);
      return null;
    }
    case "pane.type": {
      const p = pane();
      const text = str("text") + (a.enter ? "\r" : "");
      p.transport.input({ kind: "text", data: text });
      return null;
    }
    case "workspace.open": {
      const name = str("name");
      const api = host.workspaces;
      const near = w.focusedPane?.id ?? null;
      const found = (await api.list(near)).find((x) => x.name === name);
      if (!found) throw new Error(`no workspace named ${name}`);
      return api.open(found, near);
    }
    case "diff":
      host.openDiff(pane().id);
      return null;
    case "screen.switch": {
      await host.screens.choose(str("name"));
      return null;
    }
    case "node.show":
    case "node.hide":
    case "node.toggle": {
      const id = str("id");
      const how = action.slice(5) as "show" | "hide" | "toggle";
      if (!w.screens.setNode(id, how)) throw new Error(`${action}: no node ${id} on this screen`);
      return null;
    }
    case "notify":
      w.notice(`${part}: ${str("text").slice(0, 200)}`);
      return null;
    case "settings":
    case "themes":
    case "shortcuts":
    case "workspaces":
    case "screens":
      w.run({ kind: action }, w.focusedPane);
      return null;
    default: {
      const never: never = action;
      throw new Error(`no action ${String(never)}`);
    }
  }
}
