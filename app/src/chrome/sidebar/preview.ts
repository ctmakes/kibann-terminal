// The sidebar's hover preview: the pane under the pointer, live at half
// size beside its row. One canvas, fixed, so the sidebar's overflow doesn't
// clip it; it floats over the panes and never takes the pointer.

import { drawThumbnail } from "../../term/painter/thumbnail";
import { el } from "../../ui/dom";
import type { PaneId } from "../layout";

/** It redraws at most this often. */
const PREVIEW_MS = 250;
/** Its scale: half size is small but still readable. */
const PREVIEW_SCALE = 0.5;
/** Its largest size (CSS px); a bigger pane is cropped around the cursor. */
const PREVIEW_MAX = { w: 440, h: 260 };

/** A pane's picture, painted up to date, and what goes with it. */
export interface Picture {
  canvas: HTMLCanvasElement;
  /** The terminal's background, behind the picture. */
  bg: string;
  /** Where the cursor is, as a fraction of the screen's height. */
  cursor: number;
}

export class Preview {
  readonly el: HTMLCanvasElement;
  private pane: PaneId | null = null;
  private row: HTMLElement | null = null;
  private timer = 0;
  /** The config's `sidebar-preview`. */
  on = true;

  constructor(
    /** The sidebar, which it goes beside. */
    private readonly beside: HTMLElement,
    private readonly picture: (pane: PaneId) => Picture | null,
  ) {
    this.el = el("canvas", "sidebar-preview");
    this.el.hidden = true;
  }

  /** The pane previewed, if any. */
  get showing(): PaneId | null {
    return this.pane;
  }

  /** Preview `pane`, beside its `row`. */
  show(pane: PaneId, row: HTMLElement): void {
    if (!this.on) return;
    this.pane = pane;
    this.row = row;
    this.paint();
  }

  hide(): void {
    this.pane = null;
    this.row = null;
    clearTimeout(this.timer);
    this.timer = 0;
    this.el.hidden = true;
  }

  /** `pane` painted: if it's the one previewed, redraw soon. */
  painted(pane: PaneId): void {
    if (pane !== this.pane || this.timer) return;
    this.timer = window.setTimeout(() => {
      this.timer = 0;
      this.paint();
    }, PREVIEW_MS);
  }

  /** Draw it again (its row may have moved), beside `row` if given. */
  paint(row?: HTMLElement): void {
    if (row) this.row = row;
    const p = this.pane === null ? null : this.picture(this.pane);
    const src = p?.canvas;
    if (!p || !src || !this.row || src.width === 0 || src.height === 0) {
      this.el.hidden = true;
      return;
    }
    const dpr = window.devicePixelRatio || 1;
    const w = Math.min(PREVIEW_MAX.w, Math.round((src.width / dpr) * PREVIEW_SCALE));
    const h = Math.min(PREVIEW_MAX.h, Math.round((src.height / dpr) * PREVIEW_SCALE));
    const c = this.el;
    if (c.width !== Math.round(w * dpr) || c.height !== Math.round(h * dpr)) {
      c.width = Math.round(w * dpr);
      c.height = Math.round(h * dpr);
      c.style.width = `${w}px`;
      c.style.height = `${h}px`;
    }
    const side = this.beside.getBoundingClientRect();
    const at = this.row.getBoundingClientRect();
    const top = Math.max(4, Math.min(window.innerHeight - h - 6, at.top + at.height / 2 - h / 2));
    c.style.left = `${side.right + 6}px`;
    c.style.top = `${top}px`;
    c.style.background = p.bg;
    c.hidden = false;
    const ctx = c.getContext("2d");
    if (!ctx) return;
    ctx.clearRect(0, 0, c.width, c.height);
    drawThumbnail(ctx, src, PREVIEW_SCALE, p.cursor);
  }
}
