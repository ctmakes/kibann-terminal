// The sidebar: every pane in every tab as one compact row (agent dot, title,
// branch, ●N), grouped by repository, the groups needing attention first.
// Hovering a row shows a live preview of the pane beside the sidebar.
// Clicking a row shows its pane; clicking ●N opens its diff.
//
// It's never hidden: collapsed, it's a narrow rail with one badge per pane
// (agent dot and first letter), which still click and preview. It shows the
// window as parts see it (PartState), as screens address it.

import type { PartPane } from "../../proto/generated/PartPane";
import type { PartState } from "../../proto/generated/PartState";
import { drag, el } from "../../ui/dom";
import { GEAR, KEYS, SIDEBAR as SIDEBAR_ICON, THEME, UPDATE } from "../../ui/icons";
import { load, save } from "../../ui/store";
import { tooltip } from "../../ui/tooltip";
import type { PaneId } from "../layout";
import { headerParts, onChanged, partSpans, type GitMap } from "../pane";
import { makeDot, showDot } from "../status";
import { badgeSource, badgeTexts, groupPanes } from "./model";
import { Preview, type Picture } from "./preview";
import "../../ui/ui.css";
import "./sidebar.css";

export const SIDEBAR = { min: 140, max: 480, default: 220 };
/** The collapsed rail's width. */
export const RAIL = 44;
/** Below this width the update button drops its word. */
const UPDATE_WORD_MIN = 200;
/** Dragging the edge narrower than this collapses it. */
const COLLAPSE_AT = 90;
const STORE = "kibann.sidebar";

const clampWidth = (w: number) => Math.round(Math.min(SIDEBAR.max, Math.max(SIDEBAR.min, w)));

interface Row {
  el: HTMLDivElement;
  title: HTMLSpanElement;
  dot: HTMLSpanElement;
  /** Its tab's number, when there's more than one tab. */
  num: HTMLSpanElement;
  line: HTMLSpanElement;
  /** The first letter, shown on the rail. */
  badge: HTMLSpanElement;
}

export interface SidebarOptions {
  /** Show this pane (its tab, focused). */
  pick(pane: PaneId): void;
  /** ●N was clicked on this pane's row. */
  diff(pane: PaneId): void;
  /** The bottom row's buttons. */
  shortcuts(): void;
  themes(): void;
  settings(): void;
  /** The update button (shown once a new version is downloaded). */
  update(): void;
  /** The keys shown in the buttons' tooltips. */
  keys: { shortcuts(): string; settings(): string; sidebar(): string };
  /** A pane's picture, for the hover preview. */
  picture(pane: PaneId): Picture | null;
}

/** The red dot that says an update is ready. */
const redDot = () => el("span", "update-dot");

export class Sidebar {
  readonly el: HTMLDivElement;
  private readonly list: HTMLDivElement;
  private readonly rows = new Map<PaneId, Row>();
  private readonly preview: Preview;
  /** Expanded to a list; otherwise the rail. */
  expanded = false;
  width = SIDEBAR.default;
  /** Restart into a downloaded version; shown while one waits. */
  private readonly updateBtn: HTMLDivElement;
  private readonly updateWord: HTMLSpanElement;
  /** On the rail, the red dot goes on the expand button instead. */
  private readonly foldDot: HTMLSpanElement;
  /** The downloaded version, or null. */
  private updateVersion: string | null = null;
  private last: { state: PartState; git: GitMap } | null = null;

  constructor(private readonly opts: SidebarOptions) {
    this.el = el("div", "sidebar");
    this.list = el("div", "sidebar-list");
    this.list.addEventListener("mouseleave", () => this.preview.hide());
    this.preview = new Preview(this.el, opts.picture);
    const grip = el("div", "sidebar-grip");
    grip.addEventListener("pointerdown", (e) => {
      this.preview.hide();
      const left = this.el.getBoundingClientRect().left;
      // Narrow enough, it folds to the rail; wider, it opens again.
      const move = (ev: PointerEvent) => {
        const x = ev.clientX - left;
        if (x < COLLAPSE_AT) this.setExpanded(false);
        else {
          this.width = clampWidth(x);
          if (this.expanded) this.apply();
          else this.setExpanded(true);
        }
      };
      drag(grip, e, move, () => this.save());
    });
    // Bottom: the theme picker, the shortcut sheet and Settings on the left
    // (not on the rail), the button that collapses and expands it on the right.
    const icon = (cls: string, svg: string, run: () => void) => {
      const b = el("div", `sidebar-icon ${cls}`);
      b.innerHTML = svg;
      b.addEventListener("mousedown", (e) => {
        e.preventDefault(); // keep focus in the terminal
        run();
      });
      return b;
    };
    const themes = icon("sidebar-themes sidebar-extra", THEME, opts.themes);
    tooltip(themes, "Theme…", "", true);
    const keys = icon("sidebar-shortcuts sidebar-extra", KEYS, opts.shortcuts);
    tooltip(keys, "Keyboard shortcuts", opts.keys.shortcuts, true);
    const gear = icon("sidebar-settings sidebar-extra", GEAR, opts.settings);
    tooltip(gear, "Settings", opts.keys.settings, true);
    // A downloaded update: a button that stays (the notice can be dismissed).
    this.updateBtn = icon("sidebar-update", UPDATE, opts.update);
    this.updateWord = el("span", undefined, "Update");
    this.updateBtn.append(this.updateWord, redDot());
    tooltip(this.updateBtn, () => `Kibann Terminal ${this.updateVersion} is ready: restart to update`, "", true);
    const fold = icon("sidebar-fold", SIDEBAR_ICON, () => this.toggle());
    this.foldDot = redDot();
    fold.append(this.foldDot);
    const foldTip = () =>
      this.expanded
        ? "Collapse sidebar"
        : this.updateVersion
          ? `Expand sidebar (Kibann Terminal ${this.updateVersion} is ready)`
          : "Expand sidebar";
    tooltip(fold, foldTip, opts.keys.sidebar, true);
    const bar = el("div", "sidebar-bar", null, themes, keys, gear, el("div", "sidebar-spacer sidebar-extra"), this.updateBtn, fold);
    this.el.append(bar, this.list, grip, this.preview.el);
    this.load();
    this.apply();
  }

  // ---- open, close, width ----

  toggle(): void {
    this.setExpanded(!this.expanded);
    this.save();
  }

  private setExpanded(on: boolean): void {
    if (on === this.expanded) return;
    this.expanded = on;
    this.preview.hide();
    this.apply();
    // Rows say different things on the rail; fill them again.
    if (this.last) this.update(this.last.state, this.last.git);
  }

  private apply(): void {
    this.el.style.width = `${this.expanded ? this.width : RAIL}px`;
    this.el.dataset.expanded = String(this.expanded);
    const update = this.updateVersion !== null;
    this.updateBtn.hidden = !update;
    this.updateWord.hidden = this.width < UPDATE_WORD_MIN;
    this.foldDot.hidden = !update || this.expanded;
  }

  /** A downloaded version waiting for a restart, or null. */
  setUpdate(version: string | null): void {
    if (version === this.updateVersion) return;
    this.updateVersion = version;
    this.apply();
  }

  private load(): void {
    try {
      const s = JSON.parse(load(STORE) ?? "null");
      if (s && typeof s === "object") {
        this.expanded = s.expanded === true;
        if (typeof s.width === "number") this.width = clampWidth(s.width);
      }
    } catch {
      // Not JSON: the defaults stand.
    }
  }

  private save(): void {
    save(STORE, JSON.stringify({ expanded: this.expanded, width: this.width }));
  }

  // ---- content ----

  /** Show the panes of `state`, grouped, with their places (`git`, for the
   * parts of each row's line). */
  update(state: PartState, git: GitMap): void {
    this.last = { state, git };
    const tabs = new Map(state.tabs.map((t, i) => [t.id, { index: i, active: t.active }]));
    // Tab numbers only mean something with more than one tab.
    const tabbed = state.tabs.length > 1;
    const keep = new Set(state.panes.map((p) => p.id));
    for (const [id, r] of this.rows) {
      if (keep.has(id)) continue;
      r.el.remove();
      this.rows.delete(id);
    }
    if (this.preview.showing !== null && !keep.has(this.preview.showing)) this.preview.hide();
    const nodes: HTMLElement[] = [];
    for (const g of groupPanes(state.panes)) {
      const h = el("div", "sidebar-group", g.label);
      h.title = g.label;
      nodes.push(h);
      const badges = badgeTexts(g.panes.map((p) => badgeSource(p.title, p.cwd)));
      g.panes.forEach((p, i) => {
        const r = this.rows.get(p.id) ?? this.makeRow(p.id);
        const tab = tabs.get(p.tab) ?? { index: 0, active: false };
        this.fillRow(r, p, git, badges[i], tabbed ? tab.index + 1 : null, tab.active);
        nodes.push(r.el);
      });
    }
    this.list.replaceChildren(...nodes);
    if (this.preview.showing !== null) this.preview.paint();
  }

  private makeRow(id: PaneId): Row {
    // The dot's slot keeps titles aligned whether or not there's an agent.
    const dot = makeDot();
    const r: Row = {
      el: el("div", "sidebar-card"),
      dot,
      title: el("span", "sidebar-title"),
      line: el("span", "sidebar-line"),
      badge: el("span", "sidebar-badge"),
      num: el("span", "sidebar-tab"),
    };
    r.el.dataset.pane = String(id);
    r.el.append(el("span", "sidebar-slot", null, dot), r.badge, r.num, r.title, r.line);
    r.el.addEventListener("mousedown", (e) => {
      e.preventDefault(); // keep focus in the terminal
      if (onChanged(e)) this.opts.diff(id);
      else this.opts.pick(id);
    });
    r.el.addEventListener("mouseenter", () => this.preview.show(id, r.el));
    this.rows.set(id, r);
    return r;
  }

  /** `tab`: its tab's number, or null with only one tab. `inShown`: its tab is shown. */
  private fillRow(r: Row, p: PartPane, git: GitMap, badge: string, tab: number | null, inShown: boolean): void {
    const place = git[String(p.id)];
    r.title.textContent = p.title;
    r.badge.textContent = badge;
    r.num.textContent = tab === null ? "" : String(tab);
    r.num.title = tab === null ? "" : `Tab ${tab}`;
    r.num.hidden = tab === null;
    r.el.title = this.expanded
      ? (place?.dir ?? "")
      : [p.title, place?.shown, tab === null ? "" : `Tab ${tab}`].filter(Boolean).join(" — ");
    r.el.classList.toggle("shown", inShown);
    r.el.classList.toggle("current", p.focused && inShown);
    showDot(r.dot, p.state === "idle" ? null : p.state, p.agent);
    // The header's parts without the repo or directory (the group says it).
    r.line.replaceChildren(...partSpans(headerParts(place).filter((x) => x.kind !== "place")));
  }

  // ---- the hover preview ----

  /** Hovering a row shows the pane (the config's `sidebar-preview`). */
  setPreviews(on: boolean): void {
    this.preview.on = on;
    if (!on) this.preview.hide();
  }

  /** `pane` painted: the preview follows it. */
  painted(pane: PaneId): void {
    this.preview.painted(pane);
  }

  dispose(): void {
    this.preview.hide();
  }
}
