// A tooltip with a label and its shortcut ("Collapse sidebar  ⇧⌘B"), shown
// shortly after the pointer rests on an element, below it or above. One
// element serves them all.

import { el as make } from "./dom";
import "./ui.css";
import "./tooltip.css";

const DELAY_MS = 450;

let tip: HTMLDivElement | null = null;
let timer = 0;

function tipEl(): HTMLDivElement {
  if (tip) return tip;
  tip = make("div", "tooltip");
  tip.hidden = true;
  document.body.append(tip);
  return tip;
}

function hide(): void {
  clearTimeout(timer);
  if (tip) tip.hidden = true;
}

/** Show `label` (and `key`, dimmer) by `el` while the pointer rests on
 * it: below it, or `above` (as for a bar at the bottom), or above anyway
 * when there's no room below. `label` may be a function, for a label that
 * follows state. */
export function tooltip(
  el: HTMLElement,
  label: string | (() => string),
  key: string | (() => string) = "",
  above = false,
): void {
  el.addEventListener("mouseenter", () => {
    clearTimeout(timer);
    timer = window.setTimeout(() => {
      const t = tipEl();
      const text = typeof key === "function" ? key() : key;
      const name = make("span", undefined, typeof label === "function" ? label() : label);
      t.replaceChildren(name, ...(text ? [make("span", "tooltip-key", text)] : []));
      t.hidden = false;
      const r = el.getBoundingClientRect();
      const w = t.offsetWidth;
      t.style.left = `${Math.max(4, Math.min(window.innerWidth - w - 4, r.left))}px`;
      const h = t.offsetHeight;
      const up = above || r.bottom + 6 + h > window.innerHeight - 4;
      t.style.top = `${up ? r.top - h - 6 : r.bottom + 6}px`;
    }, DELAY_MS);
  });
  el.addEventListener("mouseleave", hide);
  el.addEventListener("mousedown", hide);
}
