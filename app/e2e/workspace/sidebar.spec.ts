// The sidebar: every pane grouped by repository, the rail, the preview, in the workspace harness (src/dev/workspace.ts).

import { expect, test, type Page } from "@playwright/test";
import { open, press, settle, state, typed } from "../ws";

test.describe("sidebar", () => {
  const repo = (name: string, g: Record<string, unknown> = {}) => ({
    dir: `/r/${name}`,
    shown: `~/${name}`,
    git: {
      root: `/r/${name}`,
      repo: name,
      worktree: null,
      branch: "main",
      detached: null,
      upstream: null,
      ahead: 0,
      behind: 0,
      changed: 0,
      conflicts: 0,
      operation: null,
      ...g,
    },
  });
  async function place(page: Page, pane: number, p: unknown): Promise<void> {
    await page.evaluate(([id, pl]) => window.__ws.setPlace(id, pl), [pane, p] as const);
    await settle(page);
  }
  const sidebar = (page: Page) => page.evaluate(() => window.__ws.sidebar());

  /** Three tabs: 1|2, 3, 4. */
  async function three(page: Page): Promise<void> {
    await open(page, { w: "900", h: "560" });
    await press(page, "Meta+d");
    await press(page, "Meta+t");
    await press(page, "Meta+t");
    await place(page, 1, repo("alpha", { changed: 3 }));
    await place(page, 2, { dir: "/Users/x", shown: "~", git: null });
    await place(page, 3, repo("beta", { branch: "feature/x", ahead: 1 }));
    await place(page, 4, repo("alpha", { worktree: "alpha-wt", branch: "fix" }));
  }

  test("Cmd+Shift+B and its button expand and collapse it; it's never gone", async ({ page }) => {
    await three(page);
    const side = page.locator(".sidebar");
    // Collapsed: a rail, one badge per pane of the tab's ones too.
    expect((await sidebar(page)).expanded).toBe(false);
    expect((await side.boundingBox())!.width).toBeLessThan(50);
    expect(await page.locator(".sidebar-badge:visible").allTextContents()).toHaveLength(4);
    const before = (await state(page)).panes[0].w;
    await press(page, "Meta+Shift+b");
    expect((await sidebar(page)).expanded).toBe(true);
    const after = (await state(page)).panes[0].w;
    expect(before - after).toBeGreaterThan(150);
    await expect(page.locator(".sidebar-badge:visible")).toHaveCount(0);
    await press(page, "Meta+Shift+b");
    expect((await sidebar(page)).expanded).toBe(false);
    await expect(side).toBeVisible();

    // The button at its bottom does the same, and says so with its key.
    const fold = page.locator(".sidebar-fold");
    expect((await fold.boundingBox())!.y).toBeGreaterThan(500);
    await fold.hover();
    await expect(page.locator(".tooltip")).toHaveText("Expand sidebar⇧⌘B");
    await fold.click();
    expect((await sidebar(page)).expanded).toBe(true);
    await page.mouse.move(400, 300);
    await fold.hover();
    await expect(page.locator(".tooltip")).toHaveText("Collapse sidebar⇧⌘B");
    // Above the button, since the bar is at the bottom.
    expect((await page.locator(".tooltip").boundingBox())!.y).toBeLessThan((await fold.boundingBox())!.y);
    await expect(page.locator("#ws")).toHaveScreenshot("workspace-sidebar-button.png");
    // Focus stays in the pane.
    await page.locator(".sidebar-fold").click();
    expect((await sidebar(page)).expanded).toBe(false);
    await page.keyboard.type("x");
    expect((await typed(page))[4]).toBe("x");
  });

  test("each row shows its tab's number, with more than one tab", async ({ page }) => {
    await three(page);
    await press(page, "Meta+Shift+b");
    const nums = () =>
      page.locator(".sidebar-card").evaluateAll((els) =>
        els.map((e) => {
          const n = e.querySelector<HTMLElement>(".sidebar-tab")!;
          return `${(e as HTMLElement).dataset.pane}:${n.hidden ? "-" : n.textContent}`;
        }),
      );
    // Grouped by repo (alpha: 1 and 4, then ~, then beta), each with its tab.
    expect(await nums()).toEqual(["1:1", "4:3", "2:1", "3:2"]);
    // On the rail, the badge's tooltip names the tab.
    await press(page, "Meta+Shift+b");
    expect(await page.locator('.sidebar-card[data-pane="3"]').getAttribute("title")).toContain("Tab 2");
    // Down to one tab: no numbers.
    await press(page, "Meta+Shift+b");
    await press(page, "Meta+w");
    await press(page, "Meta+w");
    await settle(page);
    expect((await nums()).every((n) => n.endsWith(":-"))).toBe(true);
    await expect(page.locator(".tab-bar")).toBeHidden();
  });

  test("a shortcut with Settings or a picker open does nothing, and is prevented", async ({ page }) => {
    await open(page, { w: "900", h: "560" });
    // Prevented is what keeps WebKit from handing it to the app's menu.
    await page.evaluate(() => {
      const w = window as any;
      w.__prevented = [];
      window.addEventListener("keydown", (e) => e.code === "KeyD" && w.__prevented.push(e.defaultPrevented));
    });
    const prevented = () => page.evaluate(() => (window as any).__prevented);
    await press(page, "Meta+,");
    await expect(page.locator(".settings-modal")).toBeVisible();
    await press(page, "Meta+d");
    await page.keyboard.press("Escape");
    await expect(page.locator(".settings-modal")).toBeHidden();

    await press(page, "Meta+Shift+b");
    await page.locator(".sidebar-themes").click();
    await expect(page.locator(".picker.theme .picker-input")).toBeFocused();
    await press(page, "Meta+d");
    await page.keyboard.type("x");
    await expect(page.locator(".picker.theme .picker-input")).toHaveValue("x");
    await page.keyboard.press("Escape");

    expect(await prevented()).toEqual([true, true]);
    expect((await state(page)).panes.map((p) => p.id)).toEqual([1]);
  });

  test("its gear opens Settings, and says its key", async ({ page }) => {
    await three(page);
    await press(page, "Meta+Shift+b");
    const gear = page.locator(".sidebar-settings");
    await gear.hover();
    await expect(page.locator(".tooltip")).toHaveText("Settings⌘,");
    await gear.click();
    await expect(page.locator(".settings-modal")).toBeVisible();
    // Like the other extras, it isn't on the rail.
    await page.keyboard.press("Escape");
    await press(page, "Meta+Shift+b");
    await expect(gear).toBeHidden();
  });

  test("a downloaded update stays as a button, with a red dot on the rail", async ({ page }) => {
    await three(page);
    const btn = page.locator(".sidebar-update");
    const foldDot = page.locator(".sidebar-fold .update-dot");
    await expect(btn).toBeHidden();
    await expect(foldDot).toBeHidden();
    await page.evaluate(() =>
      window.__ws.setUpdate({ state: "ready", version: "0.3.0", error: null, checked: 0 }),
    );
    // On the rail: only a dot on the expand button.
    await expect(btn).toBeHidden();
    await expect(foldDot).toBeVisible();
    await press(page, "Meta+Shift+b");
    await expect(foldDot).toBeHidden();
    await expect(btn).toBeVisible();
    await btn.hover();
    await expect(page.locator(".tooltip")).toHaveText("Kibann Terminal 0.3.0 is ready: restart to update");
    await btn.click();
    expect(await page.evaluate(() => window.__ws.configCalls)).toContain("install");
    // Not ready any more (a later check): gone.
    await page.evaluate(() =>
      window.__ws.setUpdate({ state: "checking", version: null, error: null, checked: 0 }),
    );
    await expect(btn).toBeHidden();
  });

  test("sidebar-preview = false: hovering shows no preview, and Settings turns it back on", async ({ page }) => {
    await three(page);
    await page.evaluate(() => window.__ws.setSettings({ sidebar_preview: false }));
    await page.locator('.sidebar-card[data-pane="3"]').hover();
    await page.waitForTimeout(100);
    await expect(page.locator(".sidebar-preview")).toBeHidden();
    await press(page, "Meta+Comma");
    await page.locator('.settings-tab[data-tab="general"]').click();
    const sw = page.locator('.settings-switch[data-key="sidebar-preview"]');
    await expect(sw).toHaveAttribute("aria-checked", "false");
    await sw.click();
    expect(await page.evaluate(() => window.__ws.saved)).toEqual([["sidebar-preview", ["true"]]]);
    await page.keyboard.press("Escape");
    await page.mouse.move(600, 300);
    await page.locator('.sidebar-card[data-pane="2"]').hover();
    await expect(page.locator(".sidebar-preview")).toBeVisible();
  });

  test("the rail: a badge shows its pane and previews it", async ({ page }) => {
    await three(page);
    await page.locator('.sidebar-card[data-pane="2"]').click();
    await settle(page);
    expect((await state(page)).focused).toBe(2);
    await page.locator('.sidebar-card[data-pane="3"]').hover();
    await expect(page.locator(".sidebar-preview")).toBeVisible();
    await expect(page.locator("#ws")).toHaveScreenshot("workspace-sidebar-rail.png");
  });

  test("dragging the edge in folds it to the rail, and out opens it", async ({ page }) => {
    await three(page);
    await press(page, "Meta+Shift+b");
    const drag = async (to: number) => {
      const box = (await page.locator(".sidebar").boundingBox())!;
      await page.mouse.move(box.x + box.width - 1, box.y + 100);
      await page.mouse.down();
      await page.mouse.move(box.x + to, box.y + 100, { steps: 4 });
      await page.mouse.up();
      await settle(page);
    };
    await drag(40);
    expect((await sidebar(page)).expanded).toBe(false);
    await drag(250);
    const s = await sidebar(page);
    expect(s.expanded).toBe(true);
    expect(s.width).toBeGreaterThan(200);
  });

  test("every pane in every tab, grouped by repository", async ({ page }) => {
    await three(page);
    await press(page, "Meta+Shift+b");
    expect((await sidebar(page)).items).toEqual(["# alpha", 1, 4, "# ~", 2, "# beta", 3]);
    // An agent waiting for you brings its group to the top.
    await page.evaluate(() => window.__ws.setAgent(3, "blocked"));
    await settle(page);
    expect((await sidebar(page)).items).toEqual(["# beta", 3, "# alpha", 1, 4, "# ~", 2]);
  });

  test("clicking a card shows its pane; ●N asks for the diff", async ({ page }) => {
    await three(page);
    await press(page, "Meta+Shift+b");
    await page.locator('.sidebar-card[data-pane="2"] .sidebar-title').click();
    await settle(page);
    let s = await state(page);
    expect(s.active).toBe(0);
    expect(s.focused).toBe(2);
    await page.keyboard.type("x");
    expect((await typed(page))[2]).toBe("x");

    await page.locator('.sidebar-card[data-pane="1"] .pane-changed').click();
    // And from the pane's own header.
    await page.locator('.pane[data-pane="2"]').waitFor();
    await page.locator('.pane[data-pane="1"] .pane-header .pane-changed').click();
    expect(await page.evaluate(() => window.__ws.diffs)).toEqual([1, 1]);
    s = await state(page);
    expect(s.focused).toBe(2); // ●N doesn't move focus
  });

  test("dragging the edge resizes it, and it's remembered", async ({ page }) => {
    await three(page);
    await press(page, "Meta+Shift+b");
    const box = (await page.locator(".sidebar").boundingBox())!;
    await page.mouse.move(box.x + box.width - 1, box.y + 100);
    await page.mouse.down();
    await page.mouse.move(box.x + 320, box.y + 100, { steps: 4 });
    await page.mouse.up();
    await settle(page);
    expect((await sidebar(page)).width).toBeGreaterThan(300);
    await page.reload();
    await settle(page);
    const s = await sidebar(page);
    expect(s.expanded).toBe(true);
    expect(s.width).toBeGreaterThan(300);
  });

  test("rows are compact; hovering one previews its pane", async ({ page }) => {
    await three(page);
    await press(page, "Meta+Shift+b");
    const rows = await page.locator(".sidebar-card").evaluateAll((els) =>
      els.map((e) => e.getBoundingClientRect().height),
    );
    expect(rows.length).toBe(4);
    for (const h of rows) expect(h).toBeLessThanOrEqual(26);

    const preview = page.locator(".sidebar-preview");
    await expect(preview).toBeHidden();
    await page.locator('.sidebar-card[data-pane="3"]').hover();
    await expect(preview).toBeVisible();
    // Beside the sidebar, with the pane's text drawn in it.
    const side = (await page.locator(".sidebar").boundingBox())!;
    const box = (await preview.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(side.x + side.width);
    const lit = await preview.evaluate((c: HTMLCanvasElement) => {
      const d = c.getContext("2d")!.getImageData(0, 0, c.width, c.height).data;
      let n = 0;
      for (let i = 0; i < d.length; i += 4) if (d[i + 3] > 0 && d[i] + d[i + 1] + d[i + 2] > 300) n++;
      return n;
    });
    expect(lit).toBeGreaterThan(50);
    await expect(page.locator("#ws")).toHaveScreenshot("workspace-sidebar.png");

    // It follows the pointer, and goes away when the pointer leaves.
    await page.locator('.sidebar-card[data-pane="1"]').hover();
    const moved = (await preview.boundingBox())!;
    expect(moved.y).not.toBe(box.y);
    await page.mouse.move(side.x + side.width + 300, side.y + 300);
    await expect(preview).toBeHidden();
  });
});
