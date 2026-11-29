// The app's questions (chrome/ask.ts), in the workspace harness
// (src/dev/workspace.ts).

import { expect, test } from "@playwright/test";
import { open, typed } from "../ws";

const q = (id: number, extra: object = {}) => ({
  id,
  title: `Question ${id}`,
  message: "Some detail.",
  kind: "warning",
  ok: "Restart",
  cancel: "Cancel",
  ...extra,
});

const answers = (page: import("@playwright/test").Page) => page.evaluate(() => window.__ws.answers);

test.describe("ask", () => {
  test("one shows at a time, oldest first; buttons and Esc answer", async ({ page }) => {
    await open(page);
    await page.evaluate(([a, b]) => {
      window.__ws.ask(a as never);
      window.__ws.ask(b as never);
      // Heard twice (the event and the pending list): asked once.
      window.__ws.ask(a as never);
    }, [q(1), q(2)]);
    const modal = page.locator(".ask-modal");
    await expect(modal).toBeVisible();
    await expect(modal.locator(".ask-title")).toHaveText("Question 1");
    // A warning's yes isn't the default: Enter does nothing, and the
    // terminal gets no key.
    await page.keyboard.press("Enter");
    await expect(modal.locator(".ask-title")).toHaveText("Question 1");
    await modal.getByRole("button", { name: "Restart" }).click();
    await expect(modal.locator(".ask-title")).toHaveText("Question 2");
    await page.keyboard.press("Escape");
    await expect(modal).toBeHidden();
    expect(await answers(page)).toEqual([[1, true], [2, false]]);
    expect(Object.values(await typed(page)).join("")).toBe("");
  });

  test("an error has only its OK, which Enter takes", async ({ page }) => {
    await open(page);
    await page.evaluate((a) => window.__ws.ask(a as never), q(7, { kind: "error", ok: "OK", cancel: null }));
    const modal = page.locator(".ask-modal");
    await expect(modal.getByRole("button")).toHaveCount(1);
    await page.keyboard.press("Enter");
    await expect(modal).toBeHidden();
    expect(await answers(page)).toEqual([[7, true]]);
  });

  test("Settings opening answers no", async ({ page }) => {
    await open(page);
    await page.evaluate((a) => window.__ws.ask(a as never), q(3));
    await expect(page.locator(".ask-modal")).toBeVisible();
    await page.evaluate(() => window.__ws.ws.openSettings());
    await expect(page.locator(".ask-modal")).toBeHidden();
    expect(await answers(page)).toEqual([[3, false]]);
  });
});
