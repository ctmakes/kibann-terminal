// Tabs and splits in a browser, with fake transports and a fake backend in
// place of the daemon: each pane shows its number and logs its input.
// Playwright drives it through `window.__ws`.
//
// Params: w, h (CSS px), platform=mac|other, dpr, saved (a layout to start
// from, as the daemon would have it), links=1 (each pane shows a link the
// fake backend reports on hover).

import { KIBANN_DARK } from "../chrome/theme";
import { Workspace } from "../chrome/workspace";
import type { Host, ScreenApi, SettingsApi, ThemeApi, WorkspaceApi } from "../host";
import type { Ask } from "../proto/generated/Ask";
import type { ConfigInfo } from "../proto/generated/ConfigInfo";
import type { InputEvent } from "../proto/generated/InputEvent";
import type { Screen } from "../proto/generated/Screen";
import type { ScreenNode } from "../proto/generated/ScreenNode";
import type { ScreenNow } from "../proto/generated/ScreenNow";
import type { Settings } from "../proto/generated/Settings";
import type { Theme } from "../proto/generated/Theme";
import type { UpdateStatus } from "../proto/generated/UpdateStatus";
import { FakeBackend } from "./fake-backend";
import { FakeSession } from "./fake-session";
import { Screen as FakeScreen } from "./screen";

const params = Object.fromEntries(new URLSearchParams(location.search));
const root = document.getElementById("ws")!;
if (params.w) root.style.setProperty("--w", `${params.w}px`);
if (params.h) root.style.setProperty("--h", `${params.h}px`);

const backend = new FakeBackend(params.saved ? JSON.parse(params.saved) : undefined);
const transports: FakeSession[] = [];
/** Input per transport number, in order. */
const inputs: Array<{ n: number; e: InputEvent }> = [];
let titles: string[] = [];
let quit = false;
/** Targets opened with Cmd+click. */
const opened: string[] = [];

function transport(n: number): FakeSession {
  const from = backend.origin.get(n) ?? 0;
  const t = new FakeSession({
    build: (cols, rows) => {
      const s = new FakeScreen(cols, rows);
      s.write(0, 0, `pane ${n}${from ? ` from ${from}` : ""}`);
      s.write(0, 1, `${cols}x${rows}`);
      if (params.links) {
        // A link wrapped over two rows, as the backend would report it.
        s.write(0, 2, "see https://example.com/very/");
        s.write(0, 3, "long/path ok");
      }
      return s;
    },
  });
  if (params.links) t.links = [
    {
      uri: "https://example.com/very/long/path",
      target: "https://example.com/very/long/path",
      spans: [
        { y: 2, x: 4, len: 25 },
        { y: 3, x: 0, len: 9 },
      ],
    },
  ];
  t.onInput = (e) => inputs.push({ n, e });
  t.onExit = () => backend.exited(n);
  transports.push(t);
  return t;
}

// A few themes, as the app would list them; `previews` records each step.
const THEMES: Record<string, Theme> = {
  "Kibann Dark": KIBANN_DARK,
  "Kibann Light": {
    ...KIBANN_DARK,
    palette: [...KIBANN_DARK.palette.slice(0, 4), 0x0969da, ...KIBANN_DARK.palette.slice(5)],
    background: 0xffffff,
    foreground: 0x1f2328,
  },
  Dracula: { ...KIBANN_DARK, palette: [...KIBANN_DARK.palette.slice(0, 4), 0xbd93f9, ...KIBANN_DARK.palette.slice(5)], background: 0x282a36, foreground: 0xf8f8f2 },
  Nord: { ...KIBANN_DARK, background: 0x2e3440, foreground: 0xd8dee9 },
  "Solarized Light": { ...KIBANN_DARK, background: 0xfdf6e3, foreground: 0x657b83 },
};
let kept = "Kibann Dark";
let showing = kept;
const previews: Array<string | null> = [];
const themes: ThemeApi = {
  list: async () =>
    Object.keys(THEMES).map((name) => ({ name, dark: name !== "Kibann Light" && name !== "Solarized Light" })),
  preview: async (name) => {
    previews.push(name);
    showing = name ?? kept;
    ws.setTheme(THEMES[showing]);
  },
  choose: async (name) => {
    kept = showing = name;
    ws.setTheme(THEMES[name]);
  },
  current: () => kept,
};

// Settings: writes go to `saved` and come back as the file's watcher would
// bring them; `fonts=none` makes the font a typed name, as off macOS.
const DEFAULTS: Settings = {
  font_family: [],
  font_size: null,
  agent_notifications: true,
  keybind: [],
  restore_layout: true,
  menu_bar_icon: true,
  sidebar_preview: true,
  screen: "default",
};
let current: Settings = { ...DEFAULTS };
const saved: Array<[string, string[]]> = [];
const configCalls: string[] = [];
let problems: string[] = [];
let update: UpdateStatus = { state: "idle", version: null, error: null, checked: null };
const CHANGELOG = `# Changelog

Intro, not shown.

## [0.2.0] - Unreleased

- Settings, with **tabs**.

## [0.1.0] - 2026-11-14

The first build.

- Tabs and \`splits\`.
`;
const FIELDS: Record<string, keyof Settings> = {
  "agent-notifications": "agent_notifications",
  "menu-bar-icon": "menu_bar_icon",
  "restore-layout": "restore_layout",
  "sidebar-preview": "sidebar_preview",
  "font-family": "font_family",
  "font-size": "font_size",
};
const info = (): ConfigInfo => ({ path: "/Users/x/.config/kibann/config", problems, light: "Kibann Light", dark: kept });
const settingsApi: SettingsApi = {
  set: async (key, values) => {
    saved.push([key, values]);
    const f = FIELDS[key];
    const v =
      f === "font_family" ? values : f === "font_size" ? (values[0] ? Number(values[0]) : null) : values[0] === "true";
    current = { ...current, [f]: v };
    // The watcher's echo, a moment later.
    setTimeout(() => api.setSettings(current), 20);
  },
  info: async () => info(),
  openConfig: async (reveal) => void configCalls.push(reveal ? "reveal" : "edit"),
  fonts: async () => (params.fonts === "none" ? null : ["Berkeley Mono", "Menlo", "SF Mono"]),
  updateStatus: async () => update,
  checkUpdates: async () => {
    configCalls.push("check");
    api.setUpdate({ state: "latest", version: null, error: null, checked: Date.now() });
  },
  installUpdate: async () => void configCalls.push("install"),
  changelog: async () => [CHANGELOG, "0.1.0"],
  openUrl: (url) => void opened.push(url),
};

// Workspaces, as the app would list them; opening one sends the daemon's
// action with a made-up workspace, and saving records the name.
const workspaceCalls: string[] = [];
const workspacesApi: WorkspaceApi = {
  list: async () => [
    { name: "myapp", origin: "project", path: "/src/myapp/.kibann/workspace.toml", about: "The app and its API." },
    { name: "system", origin: "builtin", about: "What the machine is doing." },
    { name: "agents", origin: "builtin", about: "Two agents side by side." },
  ],
  open: async (entry) => {
    workspaceCalls.push(`open ${entry.name}`);
    const leaf = { kind: "leaf" as const, cwd: "/src/myapp" };
    await backend.act({
      t: "open_workspace",
      workspace: {
        name: entry.name,
        tabs: [
          {
            title: entry.name,
            tree: { kind: "split", dir: "row", ratio: 0.6, a: leaf, b: leaf },
            focused: 1,
          },
        ],
        active: 0,
      },
    });
    return true;
  },
  save: async (name, force) => {
    workspaceCalls.push(`save ${name}${force ? " force" : ""}`);
    if (name === "system" && !force) throw new Error("/x/workspaces/system.toml exists");
    return `/x/workspaces/${name}.toml`;
  },
};

// Screens: the repo's (and the e2e tests' fixtures), served by the Vite
// plugin in dev/vite-plugins.ts as the app's kpart:// serves them. `screen=NAME`
// starts with one; `deny=1` gives parts none of their permissions.
let screenName = params.screen ?? "default";
/** Programs parts ran, as "part: program args". */
const execs: string[] = [];
/** serde's defaults, which the app's backend fills in. */
function node(n: any): ScreenNode {
  return {
    ...n,
    resizable: n.resizable ?? false,
    hidden: n.hidden ?? false,
    style: n.style ?? {},
    children: (n.children ?? []).map(node),
  };
}
async function loadScreen(name: string): Promise<ScreenNow> {
  const r = await fetch(`/kscreens/${name}`);
  if (!r.ok) throw new Error(`no screen named ${name}`);
  const raw = await r.json();
  const screen: Screen = {
    about: raw.about,
    chrome: { colors: {}, ...(raw.chrome ?? {}) },
    root: node(raw.root),
    floating: (raw.floating ?? []).map((f: any) => ({ align: "center", peek: 0, open: false, style: {}, ...f })),
  };
  const names = new Set<string>();
  const walk = (n: ScreenNode) => {
    if (n.content?.part) names.add(n.content.part);
    n.children.forEach(walk);
  };
  walk(screen.root);
  for (const f of screen.floating) if (f.content.part) names.add(f.content.part);
  names.delete("sidebar");
  names.delete("tabs");
  const parts: ScreenNow["parts"] = {};
  for (const p of names) {
    const m = await (await fetch(`/kpart/${p}/part.json`)).json();
    const permissions = { read: false, type: false, exec: [], net: [], ...(m.permissions ?? {}) };
    const manifest = { about: m.about, focusable: m.focusable ?? false, permissions };
    const granted = params.deny ? { read: false, type: false, exec: [], net: [] } : permissions;
    parts[p] = { url: `/kpart/${p}/index.html`, manifest, granted };
  }
  return { name, screen, parts, problem: "" };
}
const screensApi: ScreenApi = {
  current: () => loadScreen(screenName),
  list: async () => (await fetch("/kscreens/")).json(),
  load: loadScreen,
  choose: async (name) => {
    screenName = name;
    ws.useScreen(await loadScreen(name));
  },
  exec: async (part, program, args) => {
    execs.push(`${part}: ${[program, ...args].join(" ")}`);
    return { code: 0, stdout: `${program} ran\n`, stderr: "" };
  },
};

/** System notifications asked for, and whether the window "has focus". */
const notes: Array<{ pane: number; title: string; body: string }> = [];
let windowFocused = true;
let badge = 0;
/** Panes whose diff was asked for. */
const diffs: number[] = [];

// The app, as far as the window can tell: the fake backend for the daemon,
// and records of what the window asked of the app.
const host: Host = {
  act: (a) => backend.act(a),
  looking: (pane) => backend.looking(pane),
  transport,
  themes,
  settings: settingsApi,
  workspaces: workspacesApi,
  screens: screensApi,
  setTitle: (t) => void titles.push(t),
  empty: () => void (quit = true),
  setBadge: (n) => void (badge = n),
  notify: (n) => void notes.push(n),
  windowFocused: () => windowFocused,
  setMenuKeys: () => {},
  openLink: (t) => void opened.push(t),
  openDiff: (pane) => void diffs.push(pane),
};

const ws = new Workspace(root, host, {
  firstRunHint: params.hint === "1",
  platform: params.platform === "mac" || params.platform === "other" ? params.platform : undefined,
  view: { dpr: params.dpr ? Number(params.dpr) : undefined },
});
// The app sends the file's settings at start; here only Settings needs them.
ws.settings.setSettings(current);
backend.onLayout = (l) => ws.apply(l);
backend.onStatus = (m) => ws.setStatus(m);
backend.onGit = (m) => ws.setGit(m);
// The daemon sends its status map right after the first layout.
ws.setStatus({});
// `saved`: a layout from `__ws.snapshot()`, as if the daemon kept it.
if (params.saved) ws.apply(backend.layout);
else void backend.act({ t: "new_tab", focus: true });
if (screenName !== "default") void screensApi.current().then((now) => ws.useScreen(now));

const api = {
  ws,
  execs,
  screensApi,
  transports,
  inputs,
  opened,
  get titles() {
    return titles;
  },
  get quit() {
    return quit;
  },
  get badge() {
    return badge;
  },
  diffs,
  /** What the window told the daemon the user looks at, in order. */
  lookingCalls: backend.lookingCalls,
  previews,
  notes,
  /** What the workspace picker asked the app for. */
  workspaceCalls,
  /** The app's questions as the page answered them, as [id, yes]. */
  answers: [] as Array<[number, boolean]>,
  /** A question from the app (ask.rs). */
  ask(q: Ask) {
    ws.ask(q, (yes) => void api.answers.push([q.id, yes]));
  },
  /** A notice with a button (as "update ready"); `clicked` counts uses. */
  clicked: 0,
  noticeWithButton(text: string, label: string) {
    ws.notice(text, 0, { label, run: () => (api.clicked += 1) });
  },
  /** Settings' writes to the config file, as [key, values]. */
  saved,
  /** Open in Editor ("edit"), Show in Finder ("reveal"), Check ("check"), Restart ("install"). */
  configCalls,
  /** The config file's problems, as the app would report them. */
  setProblems(p: string[]) {
    problems = p;
    ws.setConfigInfo(info());
  },
  /** Where updating stands. */
  setUpdate(u: UpdateStatus) {
    update = u;
    ws.setUpdateStatus(u);
  },
  /** The menu-bar icon's "N agents are waiting". */
  showWaiting: () => ws.showWaiting(),
  /** The window gains or loses focus (as far as notifications care). */
  setWindowFocused(on: boolean) {
    windowFocused = on;
    window.dispatchEvent(new Event(on ? "focus" : "blur"));
  },
  /** The config file's settings changed. */
  setSettings(s: Partial<Settings>) {
    current = { ...DEFAULTS, ...s };
    ws.setSettings(current);
  },
  /** The font size in use, and each pane's cell size (device px). */
  font() {
    return {
      size: ws.fontSize,
      cells: [...ws.panes.values()].map((p) => (p.view ? [p.view.m.cellW, p.view.m.cellH] : null)),
    };
  },
  /** The theme kept and the one showing. */
  theme: () => ({ kept, showing }),
  /** Show a theme as the app would after a config change. */
  setTheme(name: string) {
    kept = showing = name;
    ws.setTheme(THEMES[name]);
  },
  /** The shortcut sheet: shown or not, and each row as "label: keys". */
  shortcuts() {
    const el = document.querySelector<HTMLElement>(".shortcut-sheet")!;
    return {
      visible: !el.hidden,
      rows: [...el.querySelectorAll(".shortcut-row")].map(
        (r) => `${r.querySelector("span")!.textContent}: ${[...r.querySelectorAll("kbd")].map((k) => k.textContent).join(" | ")}`,
      ),
    };
  },
  /** The sidebar's groups and cards, in order. */
  sidebar() {
    const els = [...ws.sidebar.el.querySelectorAll<HTMLElement>(".sidebar-group, .sidebar-card")];
    return {
      expanded: ws.sidebar.expanded,
      width: ws.sidebar.width,
      items: els.map((e) =>
        e.classList.contains("sidebar-group") ? `# ${e.textContent}` : Number(e.dataset.pane),
      ),
    };
  },
  /** A pane's agent changes state (as the daemon would detect it). */
  setAgent(pane: number, state: string | null, agent?: string) {
    backend.setAgent(pane, state as never, agent);
  },
  /** Where a pane is, as the daemon would report it. */
  setPlace(pane: number, place: unknown) {
    backend.setPlace(pane, place as never);
  },
  /** Each pane's header text, and each tab's title. */
  headers() {
    return {
      panes: Object.fromEntries(
        [...ws.panes.values()].map((p) => [p.id, [...p.header.el.querySelectorAll(".pane-place > span")].map((s) => s.textContent).join(" ")]),
      ),
      tabs: ws.tabs.map((t) => ws.tabBar.buttons.get(t.id)!.el.title),
    };
  },
  /** Which dots show: per pane, and per tab in bar order. */
  dots() {
    const pick = (el: Element | null) => (el as HTMLElement | null)?.dataset.state ?? null;
    return {
      panes: Object.fromEntries([...ws.panes.values()].map((p) => [p.id, pick(p.dot)])),
      tabs: ws.tabs.map((t) => pick(ws.tabBar.buttons.get(t.id)!.dot)),
    };
  },
  /** Pane ids of the active tab in reading order, with the focused one. */
  state() {
    const tab = ws.active!;
    const els = [...tab.el.querySelectorAll<HTMLElement>(".pane")].filter((e) => !e.hidden);
    return {
      tabs: ws.tabs.length,
      active: ws.tabs.indexOf(tab),
      focused: tab.focused,
      zoomed: tab.zoomed,
      panes: els.map((e) => {
        const r = e.getBoundingClientRect();
        return { id: Number(e.dataset.pane), x: r.x, y: r.y, w: r.width, h: r.height };
      }),
    };
  },
  /** The layout as the backend keeps it. */
  snapshot() {
    return backend.layout;
  },
  /** An action from an agent (the CLI), not the app. */
  agent(action: unknown) {
    return backend.external(action as never);
  },
  /** Every pane's view is created. */
  ready() {
    return [...ws.panes.values()].every((p) => p.view !== null);
  },
};
/** What the specs drive (e2e/ws.ts). */
export type Harness = typeof api;
declare global {
  interface Window {
    __ws: Harness;
  }
}
window.__ws = api;
