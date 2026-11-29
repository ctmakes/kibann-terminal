// The config's keybind lines, in the workspace harness (src/dev/workspace.ts).

import { expect, test } from "@playwright/test";
import { open, press, state } from "../ws";

test.describe("keybinds", () => {
  test("the config's keybind lines change keys and the sheet, live", async ({ page }) => {
    await open(page);
    await page.evaluate(() =>
      window.__ws.setSettings({ keybind: ["super+shift+d=unbind", "super+e=new_split:down", "super+k=bogus"] }),
    );
    await expect(page.locator(".notice", { hasText: 'unknown action "bogus"' })).toHaveCount(1);
    await press(page, "Meta+Shift+d");
    expect((await state(page)).panes).toHaveLength(1);
    await press(page, "Meta+e");
    expect((await state(page)).panes).toHaveLength(2);
    await press(page, "Meta+Slash");
    const row = page.locator(".shortcut-row", { hasText: "Split right / down" });
    await expect(row.locator("kbd")).toHaveText(["⌘D / ⌘E"]);
    await press(page, "Escape");
    // Back to the defaults when the lines go.
    await page.evaluate(() => window.__ws.setSettings({ keybind: [] }));
    await press(page, "Meta+Shift+d");
    expect((await state(page)).panes).toHaveLength(3);
  });
});
