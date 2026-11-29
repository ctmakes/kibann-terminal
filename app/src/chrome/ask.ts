// A question from the app (ask.rs): restart the terminal service, quit and
// end the shells, run a workspace's commands, allow a part. One modal for
// all of them, in the page rather than a native dialog, so nothing in the
// app waits on it and the tests can answer it. Questions queue: one shows
// at a time, oldest first. Esc, or another overlay opening, answers no.

import type { Ask } from "../proto/generated/Ask";
import { el } from "../ui/dom";
import type { Overlay, Overlays } from "../ui/overlay";
import "./ask.css";

export class AskDialog implements Overlay {
  readonly keys = "modal";
  readonly el: HTMLDivElement;
  private readonly panel: HTMLDivElement;
  private readonly queue: Array<{ q: Ask; answer: (yes: boolean) => void }> = [];
  /** Every question seen, so one heard twice (event and pending list)
   * shows once. */
  private readonly seen = new Set<number>();

  constructor(
    private readonly overlays: Overlays,
    private readonly onClose: () => void,
  ) {
    this.el = el("div", "ask-modal");
    this.el.hidden = true;
    this.panel = el("div", "ask-panel");
    this.panel.setAttribute("role", "alertdialog");
    this.panel.tabIndex = -1;
    this.el.append(this.panel);
    overlays.add(this);
  }

  /** Ask `q`; `answer` gets the reply. */
  ask(q: Ask, answer: (yes: boolean) => void): void {
    if (this.seen.has(q.id)) return;
    this.seen.add(q.id);
    this.queue.push({ q, answer });
    if (this.queue.length === 1) this.show();
  }

  close(): void {
    this.reply(false);
  }

  private show(): void {
    const first = this.queue[0];
    if (!first) return;
    const { q } = first;
    const ok = el("button", "ask-button ask-primary", q.ok);
    ok.addEventListener("click", () => this.reply(true));
    const buttons = el("div", "ask-buttons");
    if (q.cancel !== null) {
      const cancel = el("button", "ask-button", q.cancel);
      cancel.addEventListener("click", () => this.reply(false));
      buttons.append(cancel);
    }
    buttons.append(ok);
    this.panel.replaceChildren(el("div", "ask-title", q.title), el("div", "ask-message", q.message), buttons);
    this.panel.dataset.kind = q.kind;
    this.overlays.opening(this);
    this.el.hidden = false;
    // A warning's yes isn't the default: Enter on it takes a deliberate tab.
    (q.kind === "warning" && q.cancel !== null ? this.panel : ok).focus();
  }

  private reply(yes: boolean): void {
    const first = this.queue.shift();
    if (!first) return;
    first.answer(yes);
    if (this.queue.length > 0) return this.show();
    this.el.hidden = true;
    this.overlays.closed(this);
    this.onClose();
  }
}
