import type { Find } from "../proto/generated/Find";
import type { Frame } from "../proto/generated/Frame";
import type { InputEvent } from "../proto/generated/InputEvent";
import type { Link } from "../proto/generated/Link";
import type { Resize } from "../proto/generated/Resize";
import { linkCovers } from "../term/layers/links";
import { buildFrame, Screen } from "./screen";
import type { Transport } from "../term/transport";

/** Produces the screen for a fixture at a size and animation tick. */
export interface ScreenSource {
  build(cols: number, rows: number, tick: number): Screen;
  /** Milliseconds between ticks; omit for a still fixture. */
  interval?: number;
}

/**
 * Plays a fixture as if it were the backend: full frame on attach, resize or
 * request; partial frames on each tick, held back while two are unacked.
 */
export class FakeSession implements Transport {
  readonly inputs: InputEvent[] = [];
  readonly resizes: Resize[] = [];
  onInput?: (e: InputEvent) => void;
  framesSent = 0;
  fullRequests = 0;
  /** Test hook: skip sending the next frame, as if it were lost. */
  dropNext = false;
  /** Test hook: every frame is lost until `reattach`, as over a wedged channel. */
  stuck = false;
  reattaches = 0;
  onExit?: (code: number | null) => void;
  closed = false;
  /** Sent with the next frame when it changes. */
  title = "";
  private sentTitle = "";
  /** Test hook: links on the screen. A hover over one sends it, as the
   * backend would. */
  links: Link[] = [];
  private sentLink: Link | null = null;
  /** The search, as the backend would run it, over the screen only. */
  private needle: string | null = null;
  private findIndex: number | null = null;
  private onFrame: ((f: Frame) => void) | null = null;
  private seq = 0;
  private acked = 0;
  private tick = 0;
  private size: Resize = { cols: 80, rows: 24, cell_w: 8, cell_h: 16 };
  private last: Screen | null = null;
  private timer: ReturnType<typeof setInterval> | null = null;

  constructor(private readonly source: ScreenSource) {}

  async attach(onFrame: (f: Frame) => void): Promise<void> {
    this.onFrame = onFrame;
    this.sendFull();
    if (this.source.interval) {
      this.timer = setInterval(() => this.step(), this.source.interval);
    }
  }

  /** Advance one tick and send a partial frame, unless the frontend is behind. */
  step(): boolean {
    if (this.seq - this.acked > 1) return false;
    this.tick++;
    this.send(false);
    return true;
  }

  input(e: InputEvent): void {
    this.inputs.push(e);
    this.onInput?.(e);
    this.onFind(e);
    if (e.kind === "hover") {
      const x = Math.floor(e.x);
      const y = Math.floor(e.y);
      const link = (e.on && this.links.find((l) => linkCovers(l, x, y))) || null;
      if (link !== this.sentLink) {
        this.sentLink = link;
        this.send(false, link ?? { uri: "", target: "", spans: [] });
      }
    }
  }

  private findState(): Find {
    if (this.needle === null) return { open: false, total: 0, index: null, searching: false, spans: [] };
    const found: Array<{ y: number; x: number }> = [];
    const n = this.needle.toLowerCase();
    if (n && this.last) {
      // Newest first, as libghostty orders them: bottom row up.
      for (let y = this.last.rows - 1; y >= 0; y--) {
        const line = this.last.cells[y].map((c) => c.text || " ").join("").toLowerCase();
        const at: number[] = [];
        for (let x = line.indexOf(n); x >= 0; x = line.indexOf(n, x + 1)) at.push(x);
        for (const x of at.reverse()) found.push({ y, x });
      }
    }
    if (this.findIndex !== null && this.findIndex >= found.length) this.findIndex = null;
    return {
      open: true,
      total: found.length,
      index: this.findIndex,
      searching: false,
      spans: found.map((f, i) => ({ y: f.y, x: f.x, len: n.length, selected: i === this.findIndex })),
    };
  }

  private onFind(e: InputEvent): void {
    if (e.kind === "find") {
      if (e.needle !== this.needle) this.findIndex = null;
      this.needle = e.needle;
    } else if (e.kind === "find_step") {
      const total = this.findState().total;
      if (total > 0) {
        const i = this.findIndex === null ? (e.older ? 0 : total - 1) : this.findIndex + (e.older ? 1 : -1);
        this.findIndex = (i + total) % total;
      }
    } else if (e.kind === "find_end") {
      this.needle = null;
      this.findIndex = null;
    } else {
      return;
    }
    this.send(false, undefined, this.findState());
  }

  resize(size: Resize): void {
    this.resizes.push(size);
    this.size = size;
    if (this.onFrame) this.sendFull();
  }

  ack(seq: number): void {
    this.acked = Math.max(this.acked, seq);
  }

  requestFull(): void {
    this.fullRequests++;
    this.sendFull();
  }

  async reattach(): Promise<void> {
    this.reattaches++;
    this.stuck = false;
    this.acked = this.seq;
    this.sendFull();
  }

  private sendFull(): void {
    this.send(true);
  }

  private send(full: boolean, link?: Link, find?: Find): void {
    if (!this.onFrame) return;
    const next = this.source.build(this.size.cols, this.size.rows, this.tick);
    const frame = buildFrame(++this.seq, next, full ? null : this.last);
    if (link) frame.link = link;
    if (find) frame.find = find;
    this.last = next;
    if (full || this.title !== this.sentTitle) {
      frame.title = this.title;
      this.sentTitle = this.title;
    }
    if (this.stuck) return;
    if (this.dropNext && !full) {
      this.dropNext = false;
      return;
    }
    this.framesSent++;
    this.onFrame(frame);
  }

  /** Test hook: the program exits. */
  exit(code: number | null = 0): void {
    this.onExit?.(code);
  }

  close(): void {
    this.closed = true;
    this.dispose();
  }

  dispose(): void {
    if (this.timer) clearInterval(this.timer);
  }
}
