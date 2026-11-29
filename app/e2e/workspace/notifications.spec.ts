// System notifications for agents out of sight, in the workspace harness (src/dev/workspace.ts).

import { expect, test, type Page } from "@playwright/test";
import { open, press, settle } from "../ws";

test.describe("notifications", () => {
  const notes = (page: Page) => page.evaluate(() => window.__ws.notes);
  const agent = (page: Page, pane: number, s: string) =>
    page.evaluate(([p, st]) => window.__ws.setAgent(p, st), [pane, s] as const);

  test("other agents are named in their notifications", async ({ page }) => {
    await open(page);
    await press(page, "Meta+t"); // pane 2, focused; pane 1 is in the hidden tab
    const set = (s: string) =>
      page.evaluate((st) => window.__ws.setAgent(1, st, "opencode"), s);
    await set("working");
    await set("blocked");
    await settle(page);
    expect((await notes(page)).at(-1)).toMatchObject({ pane: 1, title: "OpenCode is waiting for you" });
    await set("working");
    await set("idle");
    await settle(page);
    expect((await notes(page)).at(-1)).toMatchObject({ pane: 1, title: "OpenCode finished" });
  });

  test("an agent elsewhere that waits or finishes says so; the pane in view doesn't", async ({ page }) => {
    await open(page);
    await press(page, "Meta+t"); // pane 2, focused; pane 1 is in the hidden tab
    await page.evaluate(() => window.__ws.setPlace(1, {
      dir: "/r/app", shown: "~/app",
      git: { root: "/r/app", repo: "app", worktree: null, branch: "main", detached: null, upstream: null,
             ahead: 0, behind: 0, changed: 0, conflicts: 0, operation: null },
    }));
    await agent(page, 1, "working");
    await agent(page, 2, "working");
    await settle(page);
    expect(await notes(page)).toEqual([]);

    await agent(page, 1, "blocked");
    await agent(page, 2, "blocked"); // the pane being looked at
    await settle(page);
    expect(await notes(page)).toEqual([{ pane: 1, title: "Claude Code is waiting for you", body: "app · main" }]);

    // With the window in the background, every pane counts, and the
    // daemon is told nothing is looked at.
    const looking = () => page.evaluate(() => window.__ws.lookingCalls.at(-1));
    await page.evaluate(() => window.__ws.setWindowFocused(false));
    await agent(page, 2, "working");
    await agent(page, 2, "done"); // finished, unseen
    await settle(page);
    expect(await looking()).toBeNull();
    expect((await notes(page)).at(-1)).toMatchObject({ pane: 2, title: "Claude Code finished" });
    // The window coming back: the focused pane is looked at again.
    await page.evaluate(() => window.__ws.setWindowFocused(true));
    await settle(page);
    expect(await looking()).toBe(2);

    // Turned off in the config.
    const n = (await notes(page)).length;
    await page.evaluate(() => window.__ws.setSettings({ agent_notifications: false }));
    await agent(page, 1, "working");
    await agent(page, 1, "blocked");
    await settle(page);
    expect(await notes(page)).toHaveLength(n);
  });
});
