// Changes to a split tree that only the daemon makes (crates/daemon/src/
// layout.rs), for the harness's model (model.ts) and the tests. The window
// gets its trees from the daemon; chrome/layout.ts has what it needs.

import type { Dir, Direction, Path, PaneId, Rect, Tree } from "../chrome/layout";
import { pathOf, replace, resizeTarget, setRatio } from "../chrome/layout";

export const leaf = (pane: PaneId): Tree => ({ kind: "leaf", pane });

/** The node at `path`, or null when the path runs through a leaf. */
export function nodeAt(t: Tree, path: Path): Tree | null {
  let n: Tree = t;
  for (const step of path) {
    if (n.kind !== "split") return null;
    n = n[step];
  }
  return n;
}

/** Split `target` in two, putting `pane` right of it ("row") or below it ("column"). */
export function split(t: Tree, target: PaneId, dir: Dir, pane: PaneId): Tree {
  const path = pathOf(t, target);
  if (!path) return t;
  return replace(t, path, (n) => ({ kind: "split", dir, ratio: 0.5, a: n, b: leaf(pane) }));
}

/** Remove `pane`; its sibling takes the space. Null when it was the last pane. */
export function remove(t: Tree, pane: PaneId): Tree | null {
  const path = pathOf(t, pane);
  if (!path) return t;
  if (path.length === 0) return null;
  const parent = path.slice(0, -1);
  const sibling = path[path.length - 1] === "a" ? "b" : "a";
  return replace(t, parent, (n) => (n.kind === "split" ? n[sibling] : n));
}

/** Move the divider nearest `pane` on its `toward` side by `delta` px (see
 * `resizeTarget`); the tree unchanged when there's none that way. */
export function resize(t: Tree, box: Rect, pane: PaneId, toward: Direction, delta: number): Tree {
  const r = resizeTarget(t, box, pane, toward, delta);
  return r ? setRatio(t, r.path, r.ratio) : t;
}

/** Give every pane in a run of same-direction splits an equal share. */
export function equalize(t: Tree): Tree {
  if (t.kind === "leaf") return t;
  const weight = (n: Tree, dir: Dir): number =>
    n.kind === "split" && n.dir === dir ? weight(n.a, dir) + weight(n.b, dir) : 1;
  const wa = weight(t.a, t.dir);
  const wb = weight(t.b, t.dir);
  return { ...t, ratio: wa / (wa + wb), a: equalize(t.a), b: equalize(t.b) };
}
