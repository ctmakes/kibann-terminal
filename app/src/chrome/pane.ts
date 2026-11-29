// A pane: the header above its terminal (where it is: directory, or repo,
// worktree and branch; what changed; the agent dot), the terminal, and its
// find bar. The header is always there, so moving between directories
// never resizes the terminal.

import type { GitOp } from "../proto/generated/GitOp";
import type { PaneDir } from "../proto/generated/PaneDir";
import type { Platform } from "../term/input/keyboard";
import type { Transport } from "../term/transport";
import { TerminalView, type TerminalOptions } from "../term/view";
import { el } from "../ui/dom";
import { FindBar } from "./find";
import type { PaneId } from "./layout";
import { makeDot } from "./status";
import type { Tab } from "./workspace";
import "../ui/ui.css";
import "./pane.css";

/** Every pane's place, by pane id (JSON object keys are strings). */
export type GitMap = Record<string, PaneDir>;

/** What a pane is called: its program's title, or "shell" until it sets one. */
export function paneName(title: string | undefined): string {
  return title || "shell";
}

export type PartKind = "place" | "worktree" | "branch" | "op" | "conflicts" | "changed" | "sync";

export interface Part {
  kind: PartKind;
  text: string;
}

const OPS: Record<GitOp, string> = {
  merge: "MERGING",
  rebase: "REBASING",
  apply: "APPLYING",
  cherry_pick: "CHERRY-PICKING",
  revert: "REVERTING",
  bisect: "BISECTING",
};

/** What the header says, piece by piece. */
export function headerParts(place: PaneDir | undefined): Part[] {
  if (!place) return [];
  const g = place.git;
  if (!g) return [{ kind: "place", text: place.shown }];
  const parts: Part[] = [{ kind: "place", text: g.repo }];
  if (g.worktree) parts.push({ kind: "worktree", text: `› ${g.worktree}` });
  parts.push({ kind: "branch", text: `⎇ ${g.branch ?? g.detached ?? "?"}` });
  if (g.operation) parts.push({ kind: "op", text: OPS[g.operation] });
  if (g.conflicts > 0) parts.push({ kind: "conflicts", text: `!${g.conflicts}` });
  if (g.changed > 0) parts.push({ kind: "changed", text: `●${g.changed}` });
  const sync = [g.ahead > 0 ? `↑${g.ahead}` : "", g.behind > 0 ? `↓${g.behind}` : ""].filter(Boolean);
  if (sync.length) parts.push({ kind: "sync", text: sync.join(" ") });
  return parts;
}

/** The parts as spans, each classed by its kind (`pane-branch`). */
export function partSpans(parts: Part[]): HTMLSpanElement[] {
  return parts.map((p) => el("span", `pane-${p.kind}`, p.text));
}

/** A click that was on ●N (which opens the diff, not what's under it). */
export const onChanged = (e: Event) => (e.target as HTMLElement).classList.contains("pane-changed");

export class PaneHeader {
  readonly el: HTMLDivElement;
  private readonly text: HTMLDivElement;
  private last = "";

  /** `onDiff`: the changed count (●N) was clicked. */
  constructor(dot: HTMLElement, onDiff: () => void) {
    this.text = el("div", "pane-place");
    this.el = el("div", "pane-header", null, this.text, dot);
    this.el.addEventListener("mousedown", (e) => {
      if (!onChanged(e)) return;
      e.preventDefault();
      e.stopPropagation();
      onDiff();
    });
  }

  setActive(active: boolean): void {
    this.el.classList.toggle("active", active);
  }

  show(place: PaneDir | undefined): void {
    const parts = headerParts(place);
    const key = JSON.stringify(parts);
    if (key === this.last) return;
    this.last = key;
    this.text.replaceChildren(...partSpans(parts));
    this.el.title = place ? (place.git ? `${place.git.root}` : place.dir) : "";
  }
}

export interface PaneOptions {
  platform: Platform;
  view?: Pick<TerminalOptions, "dpr" | "onPaint">;
  /** The font size to make the terminal with, and a count bumped whenever
   * the font changes (a terminal made meanwhile catches up). */
  font(): { size: number; gen: number };
  /** Its terminal took keyboard focus. */
  focused(pane: PaneView): void;
  painted(pane: PaneView): void;
  titled(pane: PaneView): void;
  /** Its terminal is made (`pane.view`). */
  ready(pane: PaneView): void;
  /** ●N was clicked. */
  diff(pane: PaneView): void;
  /** The header was double-clicked. */
  zoom(pane: PaneView): void;
  openLink(target: string): void;
  contextMenu?(pane: PaneView): void;
}

/** A pane in a tab: its element, header and terminal. */
export class PaneView {
  readonly el: HTMLDivElement;
  /** The agent status dot, in the header. */
  readonly dot: HTMLSpanElement;
  readonly header: PaneHeader;
  view: TerminalView | null = null;
  title = "";
  closed = false;
  private readonly body: HTMLDivElement;
  /** Made the first time it's opened. */
  private find: FindBar | null = null;

  constructor(
    readonly id: PaneId,
    public tab: Tab,
    readonly transport: Transport,
    opts: PaneOptions,
  ) {
    this.dot = makeDot();
    this.header = new PaneHeader(this.dot, () => opts.diff(this));
    // Double-clicking the header zooms the split, and again restores the
    // layout (as Cmd+Shift+Enter). Not on ●N, which opens the diff.
    this.header.el.addEventListener("dblclick", (e) => {
      if (onChanged(e)) return;
      e.preventDefault();
      opts.zoom(this);
    });
    // The terminal fills what the header leaves.
    this.body = el("div", "pane-body");
    this.el = el("div", "pane", null, this.header.el, this.body);
    this.el.dataset.pane = String(id);
    tab.el.append(this.el);
    const font = opts.font();
    void TerminalView.create(this.body, transport, {
      ...opts.view,
      fontSize: font.size,
      platform: opts.platform,
      autofocus: false,
      onFocusChange: (focused) => focused && opts.focused(this),
      onPaint: (info) => {
        opts.view?.onPaint?.(info);
        opts.painted(this);
      },
      onTitle: (title) => {
        this.title = title;
        opts.titled(this);
      },
      onFind: (find) => this.find?.show(find),
      onOpenLink: (target) => opts.openLink(target),
      onContextMenu: opts.contextMenu ? () => opts.contextMenu!(this) : undefined,
    }).then((view) => {
      if (this.closed) {
        view.dispose();
        return;
      }
      this.view = view;
      const now = opts.font();
      if (now.gen !== font.gen) void view.setFont(now.size);
      opts.ready(this);
    });
  }

  setActive(active: boolean): void {
    this.view?.setActive(active);
    this.header.setActive(active);
  }

  /** Open the find bar (made on first use), its text selected. */
  openFind(): void {
    this.findBar().open();
  }

  /** The next match (older) or the previous, once the bar is open. */
  findStep(older: boolean): void {
    if (this.find?.visible) this.transport.input({ kind: "find_step", older });
    else this.openFind();
  }

  private findBar(): FindBar {
    if (this.find) return this.find;
    const bar = new FindBar({
      onNeedle: (needle) => this.transport.input({ kind: "find", needle }),
      onStep: (older) => this.transport.input({ kind: "find_step", older }),
      onClose: () => {
        this.transport.input({ kind: "find_end" });
        if (this.tab.focused === this.id) this.view?.focus();
      },
    });
    bar.show(this.view?.grid.find ?? null);
    this.body.append(bar.el);
    this.find = bar;
    return bar;
  }

  /** It left the layout (closed, or its program exited). */
  dispose(): void {
    this.closed = true;
    this.view?.dispose();
    this.el.remove();
    this.transport.close?.();
  }
}
