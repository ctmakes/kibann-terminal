// What the sidebar shows, from the window as parts see it (PartState): the
// panes grouped by repository, and each pane's rail badge.

import type { PartPane } from "../../proto/generated/PartPane";
import { urgency } from "../status";

export interface Group {
  key: string;
  label: string;
  panes: PartPane[];
}

/** Panes grouped by repository (or directory), the groups with the most
 * urgent agent first, then in the order their first pane appears. Panes
 * keep their own order within a group. */
export function groupPanes(panes: PartPane[]): Group[] {
  const groups = new Map<string, Group>();
  for (const p of panes) {
    const key = p.repo ? `repo:${p.repo}` : p.cwd ? `dir:${p.cwd}` : "unknown";
    let g = groups.get(key);
    if (!g) groups.set(key, (g = { key, label: p.repo ?? (p.cwd || "…"), panes: [] }));
    g.panes.push(p);
  }
  const rank = (g: Group) => Math.min(...g.panes.map((p) => urgency(p.state)));
  return [...groups.values()]
    .map((g, i) => ({ g, i, r: rank(g) }))
    .sort((a, b) => a.r - b.r || a.i - b.i)
    .map((x) => x.g);
}

/** Titles that only name the shell: a pane showing one is told apart by
 * its directory instead. */
const SHELLS = new Set(["shell", "sh", "bash", "zsh", "fish", "nu", "dash", "ksh", "tcsh", "pwsh", "powershell", "cmd"]);

/** What a pane's rail badge is made from: the program it runs, else its
 * directory's name (`cwd`, "" until known). */
export function badgeSource(title: string, cwd: string): string {
  const t = title.trim().replace(/^-/, "");
  if (t && !SHELLS.has(t.toLowerCase().replace(/\.exe$/, ""))) return t;
  if (!cwd) return "·";
  const name = cwd.split(/[\\/]/).filter(Boolean).pop() ?? "";
  return name === "" ? "/" : name;
}

/** The rail badges for panes in order (as their sources): one letter each,
 * two where a pane would read the same as the one before or after it. */
export function badgeTexts(sources: string[]): string[] {
  const chars = sources.map((s) => [...(s.replace(/^[^\p{L}\p{N}~/]+/u, "") || s)]);
  const one = chars.map((c) => (c[0] ?? "·").toUpperCase());
  return one.map((b, i) => {
    const clash = (j: number) => j >= 0 && j < one.length && one[j] === b && sources[j] !== sources[i];
    if (!clash(i - 1) && !clash(i + 1)) return b;
    const rest = chars[i].slice(1).find((ch) => /[\p{L}\p{N}]/u.test(ch));
    return rest ? b + rest.toLowerCase() : b;
  });
}
