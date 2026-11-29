// What the window needs from the app around it: the Tauri app
// (host/tauri.ts, the only code that talks to it) or the browser harness
// (dev/workspace.ts). The window calls these; what the app tells the window
// arrives as calls on the Workspace (host/tauri.ts `listen`).

import type { PaneId } from "./chrome/layout";
import type { Command } from "./proto/generated/Command";
import type { ConfigInfo } from "./proto/generated/ConfigInfo";
import type { LayoutAction } from "./proto/generated/LayoutAction";
import type { Reply } from "./proto/generated/Reply";
import type { ScreenEntry } from "./proto/generated/ScreenEntry";
import type { ScreenNow } from "./proto/generated/ScreenNow";
import type { ThemeEntry } from "./proto/generated/ThemeEntry";
import type { UpdateStatus } from "./proto/generated/UpdateStatus";
import type { WorkspaceEntry } from "./proto/generated/WorkspaceEntry";
import type { Transport } from "./term/transport";

/** The pane and tab a layout action made or acted on. */
export type Acted = Omit<Extract<Reply, { t: "acted" }>, "t">;

export interface Host {
  // ---- the daemon ----

  /** A layout action. The window changes when the layout comes back. */
  act(action: LayoutAction): Promise<Acted>;
  /** The pane the user is looking at (the focused pane of the shown tab,
   * while the window has focus), or null: agents finishing there aren't
   * "done". */
  looking(pane: PaneId | null): void;
  /** The terminal session of pane `pane`. */
  transport(pane: PaneId): Transport;

  // ---- what the app keeps ----

  readonly themes: ThemeApi;
  readonly settings: SettingsApi;
  readonly workspaces: WorkspaceApi;
  readonly screens: ScreenApi;

  // ---- the window around the page ----

  /** The window's title (the focused pane's). */
  setTitle(title: string): void;
  /** The last pane closed. */
  empty(): void;
  /** How many panes' agents wait for the user (the Dock badge). */
  setBadge(blocked: number): void;
  /** An agent in a pane the user isn't looking at started waiting for them
   * or finished: a system notification. */
  notify(n: { pane: PaneId; title: string; body: string }): void;
  /** Whether the user is looking at the window (it has focus). */
  windowFocused(): boolean;
  /** Each action's first key as a menu accelerator, by action (JSON); null
   * for none (the config's `keybind` changed them). */
  setMenuKeys(keys: Record<string, string | null>): void;
  /** Cmd+click (Ctrl+click) on a link: a URL or an absolute path. */
  openLink(target: string): void;
  /** ●N was clicked: the uncommitted changes of `pane`'s checkout. */
  openDiff(pane: PaneId): void;
  /** Right-click in a pane whose program doesn't take the mouse: a menu
   * that runs `run`'s actions. Without it, right-click does nothing. */
  contextMenu?(pane: PaneId, can: { copy: boolean }, run: (action: Command) => void): void;
}

/** Themes to list, preview and keep (View → Theme…). */
export interface ThemeApi {
  list(): Promise<ThemeEntry[]>;
  /** Show `name` without keeping it; `null` goes back to the kept one. */
  preview(name: string | null): Promise<void>;
  /** Keep `name` (for the current appearance) and save it. */
  choose(name: string): Promise<void>;
  /** The theme in use now. */
  current(): string;
}

/** What Settings needs. The config file stays the source of truth: a change
 * is written to it, and comes back as an edit by hand would. */
export interface SettingsApi {
  /** Write `key = value` lines to the config file (none: the default). */
  set(key: string, values: string[]): Promise<void>;
  info(): Promise<ConfigInfo>;
  /** Open the config file in the text editor, or show it in the file manager. */
  openConfig(reveal: boolean): Promise<void>;
  /** The installed monospaced fonts, or null where they can't be listed. */
  fonts(): Promise<string[] | null>;
  updateStatus(): Promise<UpdateStatus>;
  checkUpdates(): Promise<void>;
  installUpdate(): Promise<void>;
  /** CHANGELOG.md and the running version. */
  changelog(): Promise<[string, string]>;
  openUrl(url: string): void;
}

/** Workspace files, read, checked and written by the app (View → Open
 * Workspace… / Save Workspace…). */
export interface WorkspaceApi {
  /** The workspaces for the directory `pane` is in. */
  list(pane: PaneId | null): Promise<WorkspaceEntry[]>;
  /** Open it (after asking, if it runs commands from someone else).
   * False when the user said no. */
  open(entry: WorkspaceEntry, pane: PaneId | null): Promise<boolean>;
  /** Save the window as `name` in the user's workspaces; the file's path.
   * Fails with a message containing "exists" unless `force`. */
  save(name: string, force: boolean): Promise<string>;
}

/** Screens: what the window shows where (screens/, parts/). */
export interface ScreenApi {
  /** The screen the config names, ready to show. When it can't be read,
   * the last good one comes back with `problem` saying why. */
  current(): Promise<ScreenNow>;
  list(): Promise<ScreenEntry[]>;
  /** The screen `name`, ready to show (for trying it). Fails with why. */
  load(name: string): Promise<ScreenNow>;
  /** Keep `name` (the config's `screen`). */
  choose(name: string): Promise<void>;
  /** Run `program` for part `part`. */
  exec(part: string, program: string, args: string[], cwd: string | null, timeout: number | null): Promise<ExecResult>;
}

export interface ExecResult {
  code: number | null;
  stdout: string;
  stderr: string;
}
