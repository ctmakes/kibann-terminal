// What Settings says, where it's worked out rather than written.

import type { UpdateStatus } from "../../proto/generated/UpdateStatus";

/** "just now", "5 min ago", "2 h ago", or the date. */
export function ago(ms: number, now = Date.now()): string {
  const s = Math.max(0, Math.round((now - ms) / 1000));
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return new Date(ms).toLocaleDateString();
}

/** What the Updates tab says for `u` (and whether Check is offered). */
export function updateText(u: UpdateStatus, version: string): { text: string; canCheck: boolean } {
  const when = u.checked ? `, checked ${ago(u.checked)}` : "";
  switch (u.state) {
    case "dev":
      return { text: "Dev builds don't update.", canCheck: false };
    case "checking":
      return { text: "Checking…", canCheck: false };
    case "downloading":
      return { text: `Downloading ${u.version ?? "an update"}…`, canCheck: false };
    case "ready":
      return { text: `${u.version} is ready. The shells keep running through the restart.`, canCheck: false };
    case "latest":
      return { text: `${version} is the newest version${when}.`, canCheck: true };
    case "error":
      return { text: `Couldn't check: ${u.error ?? "unknown error"}${when}.`, canCheck: true };
    default:
      return { text: "Checks every hour.", canCheck: true };
  }
}
