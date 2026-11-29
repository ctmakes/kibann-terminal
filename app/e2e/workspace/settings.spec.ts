// Font size and family from the config file, in the workspace harness (src/dev/workspace.ts).

import { expect, test, type Page } from "@playwright/test";
import { open, press, state, typed } from "../ws";

test.describe("settings", () => {
  const font = (page: Page) => page.evaluate(() => window.__ws.font());

  test("Cmd+= and Cmd+- zoom every pane; Cmd+0 goes back to the config's size", async ({ page }) => {
    await open(page, { w: "800", h: "500" });
    await press(page, "Meta+d");
    const before = await font(page);
    expect(before.size).toBe(14);
    const cols = (await state(page)).panes[0].w;
    await press(page, "Meta+Equal");
    await press(page, "Meta+Equal");
    await expect.poll(async () => (await font(page)).cells[0]![0]).toBeGreaterThan(before.cells[0]![0]);
    const big = await font(page);
    expect(big.size).toBe(16);
    expect(big.cells[0]).toEqual(big.cells[1]); // every pane
    expect((await state(page)).panes[0].w).toBe(cols); // the layout stays
    // A new pane starts at the zoomed size.
    await press(page, "Meta+t");
    await expect.poll(async () => (await font(page)).cells[2]?.[0]).toBe(big.cells[0]![0]);
    await press(page, "Meta+Minus");
    expect((await font(page)).size).toBe(15);
    await press(page, "Meta+0");
    expect((await font(page)).size).toBe(14);
    // Typing never reached a terminal.
    expect(await typed(page)).toEqual({});
  });

  test("the config's font size and family apply live", async ({ page }) => {
    await open(page);
    const before = await font(page);
    await page.evaluate(() => window.__ws.setSettings({ font_size: 18 }));
    await expect.poll(async () => (await font(page)).cells[0]![1]).toBeGreaterThan(before.cells[0]![1]);
    // Zoom is from the config's size; Cmd+0 comes back to it.
    await press(page, "Meta+Equal");
    await press(page, "Meta+0");
    expect((await font(page)).size).toBe(18);
    // A family the system has (a wide one, so the cells change): Verdana on
    // macOS, one of the others on Linux (CI).
    const mono = (await font(page)).cells[0]![0];
    await page.evaluate(() =>
      window.__ws.setSettings({
        font_size: 18,
        font_family: ["Verdana", "DejaVu Sans", "Liberation Sans", "FreeSans"],
      }),
    );
    await expect.poll(async () => (await font(page)).cells[0]![0]).not.toBe(mono);
  });
});
