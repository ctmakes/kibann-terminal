// Agent status: the dots on panes and tabs, the badge, and where the user looks, in the workspace harness (src/dev/workspace.ts).

import { expect, test, type Page } from "@playwright/test";
import { open, press, settle, state } from "../ws";

test.describe("agent status", () => {
  type Dots = { panes: Record<number, string | null>; tabs: (string | null)[] };
  const dots = (page: Page): Promise<Dots> => page.evaluate(() => window.__ws.dots());
  async function agent(page: Page, pane: number, s: string | null): Promise<void> {
    await page.evaluate(([p, st]) => window.__ws.setAgent(p, st), [pane, s] as const);
    await settle(page);
  }
  const badge = (page: Page): Promise<number> => page.evaluate(() => window.__ws.badge);
  const looking = (page: Page): Promise<Array<number | null>> => page.evaluate(() => window.__ws.lookingCalls);

  test("the menu bar's waiting item shows the waiting agent's pane", async ({ page }) => {
    await open(page);
    await press(page, "Meta+d"); // panes 1 and 2
    await press(page, "Meta+t"); // tab 2: pane 3, shown
    expect(await page.evaluate(() => window.__ws.showWaiting())).toBe(false);
    await agent(page, 2, "blocked");
    expect(await page.evaluate(() => window.__ws.showWaiting())).toBe(true);
    await settle(page);
    const s = await state(page);
    expect(s.panes.map((p: { id: number }) => p.id)).toEqual([1, 2]);
    expect(s.focused).toBe(2);
  });

  test("dots on panes, the tab roll-up, the badge, and where the user looks", async ({ page }) => {
    await open(page);
    await press(page, "Meta+d"); // pane 2 beside 1, focused
    expect((await looking(page)).at(-1)).toBe(2);
    await agent(page, 1, "working");
    let d = await dots(page);
    expect(d.panes).toEqual({ 1: "working", 2: null });
    expect(await page.locator(".tab-bar").isVisible()).toBe(false); // one tab: no bar

    // Pane 1 finishes while pane 2 has focus: the daemon says done, and
    // clears it once told the user looks at pane 1.
    await agent(page, 1, "done");
    expect((await dots(page)).panes[1]).toBe("done");
    await press(page, "Meta+[");
    expect((await state(page)).focused).toBe(1);
    expect((await looking(page)).at(-1)).toBe(1);
    await agent(page, 1, "idle");
    expect((await dots(page)).panes[1]).toBe(null);

    // Tabs roll up their panes: blocked beats done beats working.
    await press(page, "Meta+t"); // tab 2 with pane 3, shown
    expect((await looking(page)).at(-1)).toBe(3);
    await agent(page, 1, "working");
    await agent(page, 2, "working");
    d = await dots(page);
    expect(d.tabs).toEqual(["working", null]);
    await agent(page, 2, "done");
    expect((await dots(page)).tabs[0]).toBe("done");
    await agent(page, 1, "blocked");
    expect((await dots(page)).tabs[0]).toBe("blocked");
    expect(await badge(page)).toBe(1);
    await agent(page, 3, "blocked");
    expect(await badge(page)).toBe(2);
    expect((await dots(page)).tabs).toEqual(["blocked", "blocked"]);
    await expect(page.locator("#ws")).toHaveScreenshot("workspace-agent-dots.png");

    await agent(page, 1, "working");
    await agent(page, 3, null);
    expect(await badge(page)).toBe(0);
    d = await dots(page);
    expect(d.tabs).toEqual(["done", null]);

    // Going back to the tab shows pane 1 (focused there), then pane 2.
    await press(page, "Meta+1");
    expect((await looking(page)).at(-1)).toBe(1);
    await press(page, "Meta+]");
    expect((await state(page)).focused).toBe(2);
    expect((await looking(page)).at(-1)).toBe(2);
    await agent(page, 2, "idle");
    d = await dots(page);
    expect(d.panes).toEqual({ 1: "working", 2: null, 3: null });
    expect(d.tabs[0]).toBe("working");
  });

  test("a pane's dot looks right", async ({ page }) => {
    await open(page, { w: "400", h: "200" });
    await agent(page, 1, "blocked");
    await expect(page.locator("#ws")).toHaveScreenshot("workspace-pane-dot.png");
  });
});
