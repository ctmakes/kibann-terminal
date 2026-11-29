// Tabs: the tab bar, and the titles tabs and the window show, in the workspace harness (src/dev/workspace.ts).

import { expect, test } from "@playwright/test";
import { open, press, settle, state, typed } from "../ws";

test.describe("tabs", () => {
  test("the tab bar appears with a second tab and switches tabs", async ({ page }) => {
    await open(page);
    await expect(page.locator(".tab-bar")).toBeHidden();
    await press(page, "Meta+t");
    await expect(page.locator(".tab-bar")).toBeVisible();
    let s = await state(page);
    expect(s.tabs).toBe(2);
    expect(s.active).toBe(1);
    // New tabs start next to the pane that was focused (its directory).
    expect(await page.evaluate(() => window.__ws.transports.length)).toBe(2);

    await page.keyboard.type("t");
    await press(page, "Meta+1");
    expect((await state(page)).active).toBe(0);
    await page.keyboard.type("o");
    expect(await typed(page)).toEqual({ 1: "o", 2: "t" });

    await press(page, "Meta+Shift+BracketRight");
    expect((await state(page)).active).toBe(1);
    await press(page, "Control+Tab");
    expect((await state(page)).active).toBe(0);

    await page.locator(".tab").nth(1).click();
    await settle(page);
    expect((await state(page)).active).toBe(1);

    await press(page, "Meta+w");
    s = await state(page);
    expect(s.tabs).toBe(1);
    await expect(page.locator(".tab-bar")).toBeHidden();
  });

  test("tabs and the window show the focused pane's title", async ({ page }) => {
    await open(page);
    await press(page, "Meta+t");
    await page.evaluate(() => {
      const t = window.__ws.transports;
      t[0].title = "vim";
      t[0].requestFull();
      t[1].title = "zsh";
      t[1].requestFull();
    });
    await settle(page);
    await expect(page.locator(".tab-title")).toHaveText(["vim", "zsh"]);
    // Each tab shows its number, the one Cmd+N goes to.
    await expect(page.locator(".tab-number")).toHaveText(["1", "2"]);
    const titles = await page.evaluate(() => window.__ws.titles);
    expect(titles[titles.length - 1]).toBe("zsh");
    await press(page, "Meta+1");
    const after = await page.evaluate(() => window.__ws.titles);
    expect(after[after.length - 1]).toBe("vim");
  });
});
