// Small DOM helpers for the chrome. Elements get their look from classes
// and data attributes in .css files; inline styles are only for geometry
// that changes as it runs (CSSOM, which the release CSP allows).

type Tag = keyof HTMLElementTagNameMap;

/** `<tag class="cls">text</tag>` with `kids` after the text. */
export function el<K extends Tag>(
  tag: K,
  cls?: string,
  text?: string | null,
  ...kids: Array<Node | string>
): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined && text !== null) e.textContent = text;
  if (kids.length) e.append(...kids);
  return e;
}

/** Listen for `type` on `target` until the returned function is called. */
export function on<K extends keyof WindowEventMap>(
  target: Window,
  type: K,
  fn: (e: WindowEventMap[K]) => void,
  opts?: AddEventListenerOptions,
): () => void;
export function on<K extends keyof DocumentEventMap>(
  target: Document,
  type: K,
  fn: (e: DocumentEventMap[K]) => void,
  opts?: AddEventListenerOptions,
): () => void;
export function on<K extends keyof HTMLElementEventMap>(
  target: HTMLElement,
  type: K,
  fn: (e: HTMLElementEventMap[K]) => void,
  opts?: AddEventListenerOptions,
): () => void;
export function on(target: EventTarget, type: string, fn: (e: Event) => void, opts?: AddEventListenerOptions): () => void {
  target.addEventListener(type, fn, opts);
  return () => target.removeEventListener(type, fn, opts);
}

/** Follow the pointer from `down` (a pointerdown on `el`) until it's let go
 * or lost: `move` for each move, then `end`. The pointer is captured, so
 * the drag keeps going outside `el`. */
export function drag(
  el: HTMLElement,
  down: PointerEvent,
  move: (e: PointerEvent) => void,
  end: () => void = () => {},
): void {
  down.preventDefault();
  el.setPointerCapture(down.pointerId);
  const stops = [
    on(el, "pointermove", move),
    on(el, "pointerup", () => done()),
    on(el, "pointercancel", () => done()),
  ];
  const done = () => {
    for (const s of stops) s();
    end();
  };
}
