// Panes agents open, and splits in a hidden window, in the workspace harness (src/dev/workspace.ts).

import { expect, test } from "@playwright/test";
import { open, settle, state, typed } from "../ws";

test.describe("agents", () => {
  test("a split in a hidden window resizes both panes", async ({ page }) => {
    // As in a covered or closed window: the page is hidden, and WebKit runs
    // no ResizeObserver for it.
    await page.addInitScript(() => {
      const w = window as any;
      Object.defineProperty(Document.prototype, "hidden", { get: () => w.__hidden === true });
      const Real = window.ResizeObserver;
      window.ResizeObserver = class extends Real {
        constructor(cb: ResizeObserverCallback) {
          super((entries, ro) => w.__hidden !== true && cb(entries, ro));
        }
      };
    });
    await open(page);
    const cols = () =>
      page.evaluate(() => window.__ws.transports.map((t: any) => t.resizes.at(-1)?.cols));
    const [whole] = await cols();
    await page.evaluate(() => ((window as any).__hidden = true));
    await page.evaluate(() => window.__ws.agent({ t: "split", pane: 1, dir: "row", focus: false }));
    await settle(page);
    const [left, right] = await cols();
    expect(left).toBeLessThan(whole / 2 + 1);
    expect(Math.abs(left - right)).toBeLessThanOrEqual(1);
  });

  test("a pane an agent opens appears without taking focus", async ({ page }) => {
    await open(page);
    await page.keyboard.type("a");
    // As `kibann pane split --direction down` from pane 1 would.
    const made = await page.evaluate(() =>
      window.__ws.agent({ t: "split", pane: 1, dir: "column", focus: false }),
    );
    expect(made.pane).toBe(2);
    await settle(page);
    let s = await state(page);
    expect(s.panes.map((p) => p.id)).toEqual([1, 2]);
    expect(s.panes[1].y).toBeGreaterThan(s.panes[0].y);
    expect(s.focused).toBe(1);
    await page.keyboard.type("b");
    expect(await typed(page)).toEqual({ 1: "ab" });

    // A new tab in the background leaves the tab shown.
    await page.evaluate(() => window.__ws.agent({ t: "new_tab", near: 2, focus: false }));
    await settle(page);
    s = await state(page);
    expect(s.tabs).toBe(2);
    expect(s.active).toBe(0);

    // Asked to, it focuses: the tab switches and typing goes there.
    await page.evaluate(() => window.__ws.agent({ t: "focus", pane: 3 }));
    await settle(page);
    s = await state(page);
    expect(s.active).toBe(1);
    expect(s.focused).toBe(3);
    await page.keyboard.type("c");
    expect(await typed(page)).toEqual({ 1: "ab", 3: "c" });

    // An agent closing a pane gives its space back.
    await page.evaluate(() => window.__ws.agent({ t: "close", pane: 3 }));
    await settle(page);
    s = await state(page);
    expect(s.tabs).toBe(1);
    expect(s.focused).toBe(1);
  });
});
