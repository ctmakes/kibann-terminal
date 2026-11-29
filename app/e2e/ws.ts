// The workspace harness (src/dev/workspace.ts) as the specs drive it:
// `window.__ws`, typed, and the steps every spec takes.

import type { Page } from "@playwright/test";
import type { Harness } from "../src/dev/workspace";

export type State = ReturnType<Harness["state"]>;

/** The collapsed sidebar's width (it's never hidden). */
export const RAIL = 44;

/** Open the harness; `w` is the width beside the sidebar's rail, so pane
 * sizes read the same as without it. */
export async function open(page: Page, extra: Record<string, string> = {}): Promise<void> {
  const o = { w: "800", h: "500", platform: "mac", ...extra };
  const q = new URLSearchParams({ ...o, w: String(Number(o.w) + RAIL) });
  await page.goto(`/src/dev/workspace.html?${q}`);
  await settle(page);
}

/** Wait until every pane's view exists and two frames have painted. */
export async function settle(page: Page): Promise<void> {
  await page.waitForFunction(() => window.__ws?.ready() === true);
  await frames(page);
}

/** Wait two frames. */
export async function frames(page: Page): Promise<void> {
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
}

/** Pane ids of the active tab in reading order, with the focused one. */
export const state = (page: Page): Promise<State> => page.evaluate(() => window.__ws.state());

/** Text typed into each pane, by transport number. */
export const typed = (page: Page): Promise<Record<number, string>> =>
  page.evaluate(() => {
    const out: Record<number, string> = {};
    for (const { n, e } of window.__ws.inputs) {
      if (e.kind === "key" && e.action === "press" && e.text) out[n] = (out[n] ?? "") + e.text;
    }
    return out;
  });

/** Press `keys`, then let the window settle. */
export async function press(page: Page, keys: string): Promise<void> {
  await page.keyboard.press(keys);
  await settle(page);
}
