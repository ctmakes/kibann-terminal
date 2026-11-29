// Themes and the pickers: the window follows the theme; workspaces open and save, in the workspace harness (src/dev/workspace.ts).

import { expect, test, type Page } from "@playwright/test";
import { open, press, settle, state, typed } from "../ws";

test.describe("themes", () => {
  const theme = (page: Page) => page.evaluate(() => window.__ws.theme());
  const bg = (page: Page, sel: string) =>
    page.evaluate((s) => getComputedStyle(document.querySelector(s)!).backgroundColor, sel);

  test("the window follows the theme", async ({ page }) => {
    await open(page, { w: "900", h: "560" });
    await press(page, "Meta+t");
    await press(page, "Meta+Shift+b");
    expect(await bg(page, ".sidebar")).toBe("rgb(16, 16, 16)");
    await page.evaluate(() => window.__ws.setPlace(2, {
      dir: "/r/app", shown: "~/app",
      git: { root: "/r/app", repo: "app", worktree: null, branch: "main", detached: null, upstream: null,
             ahead: 0, behind: 0, changed: 4, conflicts: 0, operation: null },
    }));
    await page.evaluate(() => window.__ws.setAgent(2, "blocked"));
    await page.evaluate(() => window.__ws.setTheme("Kibann Light"));
    await settle(page);
    // Light surfaces, dark text, and the status colors' light set.
    const [r] = (await bg(page, ".sidebar")).match(/\d+/g)!.map(Number);
    expect(r).toBeGreaterThan(230);
    expect(await bg(page, ".tab-bar")).not.toBe("rgb(17, 17, 17)");
    const changed = await page.evaluate(
      () => getComputedStyle(document.querySelector(".pane-header .pane-changed")!).color,
    );
    expect(changed).toBe("rgb(154, 103, 0)");
    await expect(page.locator("#ws")).toHaveScreenshot("workspace-theme-light.png");
  });

  test("the picker previews as you move, Enter keeps, Esc goes back", async ({ page }) => {
    await open(page, { w: "900", h: "560" });
    await press(page, "Meta+Shift+b");
    await page.locator(".sidebar-themes").click();
    const input = page.locator(".picker.theme .picker-input");
    await expect(input).toBeFocused();
    const rows = () => page.locator(".picker.theme .picker-row").evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.name));
    expect((await rows())[0]).toBe("Kibann Dark");

    // Searching, then moving: each row is shown on the real window.
    await page.keyboard.type("light");
    expect(await rows()).toEqual(["Kibann Light", "Solarized Light"]);
    await page.keyboard.press("ArrowDown");
    await expect.poll(async () => (await theme(page)).showing).toBe("Solarized Light");
    await expect(page.locator("#ws")).toHaveScreenshot("workspace-theme-picker.png");
    // Esc goes back to the theme from before; nothing was kept.
    await page.keyboard.press("Escape");
    await expect.poll(() => theme(page)).toEqual({ kept: "Kibann Dark", showing: "Kibann Dark" });
    expect((await page.evaluate(() => window.__ws.previews)).at(-1)).toBe(null);
    await expect(page.locator(".picker.theme")).toBeHidden();

    // Enter keeps it; the keys typed in the picker never reached a pane.
    await page.locator(".sidebar-themes").click();
    await page.keyboard.type("drac");
    await page.keyboard.press("Enter");
    await expect.poll(() => theme(page)).toEqual({ kept: "Dracula", showing: "Dracula" });
    expect((await typed(page))[1] ?? "").toBe("");
    // And focus is back in the terminal.
    await page.keyboard.type("x");
    expect((await typed(page))[1]).toBe("x");
  });

  test("workspaces open from the picker, with their tab's name, and save by name", async ({ page }) => {
    await open(page, { w: "900", h: "560" });
    const run = (kind: "workspaces" | "saveWorkspace") => page.evaluate((k) => window.__ws.ws.run({ kind: k }), kind);
    const rows = () => page.locator(".picker.workspaces .picker-row").evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.name));
    const calls = () => page.evaluate(() => window.__ws.workspaceCalls);
    await run("workspaces");
    await expect(page.locator(".picker.workspaces .picker-input")).toBeFocused();
    await expect.poll(rows).toEqual(["myapp", "system", "agents"]);
    // Searching looks at the descriptions too.
    await page.keyboard.type("machine");
    expect(await rows()).toEqual(["system"]);
    await page.keyboard.press("Escape");
    await expect(page.locator(".picker.workspaces")).toBeHidden();
    expect(await calls()).toEqual([]);

    await run("workspaces");
    await expect.poll(rows).toHaveLength(3);
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await expect.poll(calls).toEqual(["open system"]);
    await settle(page);
    const s = await state(page);
    expect(s.tabs).toBe(2);
    expect(s.panes).toHaveLength(2);
    // The new tab shows the workspace's name, and its second pane has focus.
    await expect(page.locator(".tab-title").nth(1)).toHaveText("system");
    expect(s.focused).toBe(Math.max(...s.panes.map((p) => p.id)));
    // Keys typed in the picker never reached a pane.
    expect((await typed(page))[0] ?? "").toBe("");

    // Saving: a name taken asks before replacing it.
    await run("saveWorkspace");
    await expect(page.locator(".picker.workspaces .picker-input")).toBeFocused();
    await page.keyboard.type("system");
    await page.keyboard.press("Enter");
    await expect(page.locator(".picker.workspaces")).toContainText("system exists");
    await page.keyboard.press("Enter");
    await expect.poll(calls).toEqual(["open system", "save system", "save system force"]);
    await expect(page.locator(".picker.workspaces")).toBeHidden();
    await expect(page.locator(".notice").last()).toContainText("Saved the workspace as system");
  });

  test("the shortcut sheet is a click away; the first launch says so", async ({ page }) => {
    await open(page, { w: "900", h: "560", hint: "1" });
    await expect(page.locator(".notice")).toContainText("⌘/");
    await page.reload();
    await settle(page);
    await expect(page.locator(".notice")).toHaveCount(0);

    await press(page, "Meta+t");
    await page.locator(".tab-help").click();
    expect((await page.evaluate(() => window.__ws.shortcuts())).visible).toBe(true);
    await press(page, "Escape");
    await press(page, "Meta+Shift+b");
    await page.locator(".sidebar-shortcuts").click();
    expect((await page.evaluate(() => window.__ws.shortcuts())).visible).toBe(true);
  });
});
