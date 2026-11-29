// The app's page: the window, connected to the app, then its first panes.

import { Workspace } from "./chrome/workspace";
import { TauriHost, inTauri } from "./host/tauri";
import type { LayoutAction } from "./proto/generated/LayoutAction";
import { load, save } from "./ui/store";

const SEEN = "kibann.version.seen";

const el = document.getElementById("term")!;

async function start(host: TauriHost): Promise<void> {
  const now = await host.themeNow();
  const ws = new Workspace(el, host, { firstRunHint: true });
  ws.setTheme(now.theme);
  ws.setSettings(await host.settingsNow());
  await host.listen(ws);

  // The first start of a new version (an update): say so, once.
  const version = await host.version();
  const seen = load(SEEN);
  save(SEEN, version);
  if (seen && seen !== version) {
    ws.notice(`Updated to Kibann Terminal ${version}.`, 15000, {
      label: "What's New",
      run: () => ws.openSettings("updates"),
    });
  }

  const layout = await host.watchLayout();
  // Nothing open (the sessions ended: a restart, or Quit and End
  // Sessions): the saved tabs and splits come back, with fresh shells.
  const settings = await host.settingsNow();
  const restored =
    layout.tabs.length === 0 && settings.restore_layout && !(await host.devLayout())
      ? await host.restoreLayout().catch((e) => {
          console.warn("kibann: restore:", e);
          return 0;
        })
      : 0;
  if (restored > 0) ws.notice(`Reopened ${restored === 1 ? "1 pane" : `${restored} panes`} where you left off.`, 6000);
  if (layout.tabs.length === 0 && restored === 0) {
    const first = await host.act({ t: "new_tab", focus: true });
    // KIBANN_LAYOUT: splits and tabs to start with.
    let last = first.pane;
    for (const s of ((await host.devLayout()) ?? "").split(",").map((s) => s.trim())) {
      if (last === null) break;
      const a: LayoutAction | null =
        s === "right" || s === "down"
          ? { t: "split", pane: last, dir: s === "right" ? "row" : "column", focus: true }
          : s === "tab"
            ? { t: "new_tab", near: last, focus: true }
            : null;
      if (a) last = (await host.act(a)).pane;
    }
  }
}

if (inTauri()) {
  const host = new TauriHost();
  host.logCspViolations();
  await start(host);
} else {
  el.innerHTML =
    '<p class="notice">No backend here: this page runs inside the Tauri app. ' +
    'Open the <a href="/src/dev/harness.html">renderer harness</a> or the ' +
    '<a href="/src/dev/workspace.html">workspace harness</a> to try it in a browser.</p>';
}
