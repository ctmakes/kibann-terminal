// Splits: making, sizing, focusing, closing and zooming panes, in the workspace harness (src/dev/workspace.ts).

import { expect, test } from "@playwright/test";
import { RAIL, open, press, settle, state, typed } from "../ws";

test.describe("splits", () => {
  test("split right and down, typing reaches only the focused pane", async ({ page }) => {
    await open(page);
    await page.keyboard.type("a");
    await press(page, "Meta+d");
    let s = await state(page);
    expect(s.panes.map((p) => p.id)).toEqual([1, 2]);
    expect(s.focused).toBe(2);
    expect(s.panes[0].w).toBeCloseTo(400, -1);
    expect(s.panes[1].x).toBeGreaterThan(s.panes[0].x + s.panes[0].w - 1);
    await page.keyboard.type("b");

    await press(page, "Meta+Shift+d");
    s = await state(page);
    expect(s.panes.map((p) => p.id)).toEqual([1, 2, 3]);
    const [, two, three] = s.panes;
    expect(three.x).toBe(two.x);
    expect(three.y).toBeGreaterThan(two.y + two.h - 1);
    await page.keyboard.type("c");

    expect(await typed(page)).toEqual({ 1: "a", 2: "b", 3: "c" });
  });

  test("each pane is sized on its own", async ({ page }) => {
    await open(page);
    await press(page, "Meta+d");
    const sizes = await page.evaluate(() =>
      window.__ws.transports.map((t: any) => t.resizes[t.resizes.length - 1]?.cols),
    );
    // Half the width each, so well under the single pane's columns.
    expect(sizes[0]).toBeGreaterThan(30);
    expect(sizes[0]).toBeLessThan(55);
    expect(Math.abs(sizes[1] - sizes[0])).toBeLessThanOrEqual(1);
  });

  test("focus moves by direction, by cycling and by clicking", async ({ page }) => {
    await open(page);
    await press(page, "Meta+d");
    await press(page, "Meta+Shift+d"); // 1 | (2 over 3), 3 focused
    await press(page, "Meta+Alt+ArrowLeft");
    expect((await state(page)).focused).toBe(1);
    await press(page, "Meta+Alt+ArrowRight");
    expect((await state(page)).focused).toBe(2);
    await press(page, "Meta+Alt+ArrowDown");
    expect((await state(page)).focused).toBe(3);
    await press(page, "Meta+BracketRight");
    expect((await state(page)).focused).toBe(1);
    await press(page, "Meta+BracketLeft");
    expect((await state(page)).focused).toBe(3);

    const s = await state(page);
    const two = s.panes.find((p) => p.id === 2)!;
    await page.mouse.click(two.x + 40, two.y + 40);
    await settle(page);
    expect((await state(page)).focused).toBe(2);
    await page.keyboard.type("x");
    expect(await typed(page)).toEqual({ 2: "x" });
  });

  test("closing gives the space back; the last pane quits", async ({ page }) => {
    await open(page);
    await press(page, "Meta+d");
    await press(page, "Meta+w");
    let s = await state(page);
    expect(s.panes.map((p) => p.id)).toEqual([1]);
    expect(s.panes[0].w).toBeCloseTo(800, -1);
    expect(s.focused).toBe(1);
    expect(await page.evaluate(() => window.__ws.transports[1].closed)).toBe(true);

    // A program exiting closes its pane too.
    await press(page, "Meta+Shift+d");
    await page.evaluate(() => window.__ws.transports[2].exit(0));
    await settle(page);
    s = await state(page);
    expect(s.panes.map((p) => p.id)).toEqual([1]);

    await press(page, "Meta+w");
    expect(await page.evaluate(() => window.__ws.quit)).toBe(true);
  });

  test("dragging a divider resizes; shortcuts resize and equalize", async ({ page }) => {
    await open(page);
    await press(page, "Meta+d");
    const div = (await page.locator(".tab-stage:not([hidden]) .divider").boundingBox())!;
    await page.mouse.move(div.x + div.width / 2, 250);
    await page.mouse.down();
    await page.mouse.move(RAIL + 200, 250, { steps: 4 });
    await page.mouse.up();
    await settle(page);
    let s = await state(page);
    expect(s.panes[0].w).toBeCloseTo(200, -1);

    await press(page, "Meta+Alt+ArrowLeft"); // focus pane 1
    await press(page, "Meta+Control+ArrowRight");
    s = await state(page);
    expect(s.panes[0].w).toBeCloseTo(210, -1);

    await press(page, "Meta+Control+Equal");
    s = await state(page);
    expect(s.panes[0].w).toBeCloseTo(400, -1);
  });

  test("zoom fills the tab and comes back", async ({ page }) => {
    await open(page);
    await press(page, "Meta+d");
    await press(page, "Meta+Shift+Enter");
    let s = await state(page);
    expect(s.zoomed).toBe(2);
    expect(s.panes.map((p) => p.id)).toEqual([2]);
    expect(s.panes[0].w).toBeCloseTo(800, -1);
    await press(page, "Meta+Shift+Enter");
    s = await state(page);
    expect(s.zoomed).toBeNull();
    expect(s.panes).toHaveLength(2);
  });

  test("double-clicking a pane's header zooms it, and again comes back", async ({ page }) => {
    await open(page);
    await press(page, "Meta+d");
    // The left pane's header: it zooms that one, not the focused one.
    await page.locator('.pane[data-pane="1"] .pane-header').dblclick();
    await settle(page);
    let s = await state(page);
    expect(s.zoomed).toBe(1);
    expect(s.focused).toBe(1);
    await page.locator('.pane[data-pane="1"] .pane-header').dblclick();
    await settle(page);
    s = await state(page);
    expect(s.zoomed).toBeNull();
    expect(s.panes).toHaveLength(2);
    // One pane: nothing to zoom.
    await press(page, "Meta+w");
    await page.locator(".pane-header").first().dblclick();
    expect((await state(page)).zoomed).toBeNull();
  });

  test("Linux and Windows shortcuts", async ({ page }) => {
    await open(page, { platform: "other" });
    await press(page, "Control+Shift+o");
    await press(page, "Control+Shift+e");
    expect((await state(page)).panes).toHaveLength(3);
    await press(page, "Control+Alt+ArrowLeft");
    expect((await state(page)).focused).toBe(1);
    await press(page, "Control+Shift+t");
    expect((await state(page)).tabs).toBe(2);
  });

  test("three panes look right", async ({ page }) => {
    await open(page);
    await press(page, "Meta+d");
    await press(page, "Meta+Shift+d");
    await expect(page.locator("#ws")).toHaveScreenshot("workspace-three-panes.png");
  });
});
