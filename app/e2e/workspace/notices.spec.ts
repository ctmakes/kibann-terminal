// Notices in the window's corner, in the workspace harness (src/dev/workspace.ts).

import { expect, test } from "@playwright/test";
import { open } from "../ws";

test.describe("notices", () => {
  test("a notice with a button stays until used or dismissed", async ({ page }) => {
    await open(page);
    await page.evaluate(() => window.__ws.noticeWithButton("Kibann Terminal 0.2.0 is ready.", "Restart to update"));
    const n = page.locator(".notice", { hasText: "0.2.0 is ready" });
    await expect(n).toBeVisible();
    await page.waitForTimeout(300);
    await n.locator(".notice-action").click();
    await expect(n).toHaveCount(0);
    expect(await page.evaluate(() => window.__ws.clicked)).toBe(1);
    await page.evaluate(() => window.__ws.noticeWithButton("again", "Go"));
    await page.locator(".notice", { hasText: "again" }).locator(".notice-close").click();
    await expect(page.locator(".notice", { hasText: "again" })).toHaveCount(0);
    expect(await page.evaluate(() => window.__ws.clicked)).toBe(1);
  });
});
