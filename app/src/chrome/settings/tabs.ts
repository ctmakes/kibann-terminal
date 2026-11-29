// Settings' tabs: what each shows, drawn afresh from what the modal holds
// (modal.ts). A control writes the config file; the change comes back
// through the file's watcher.

import iconUrl from "../../../src-tauri/icons/128x128@2x.png";
import type { SettingsApi } from "../../host";
import type { Keymap } from "../../keys/bindings";
import type { ConfigInfo } from "../../proto/generated/ConfigInfo";
import type { Settings } from "../../proto/generated/Settings";
import type { UpdateStatus } from "../../proto/generated/UpdateStatus";
import { el } from "../../ui/dom";
import { GEAR, SETTINGS_ICONS } from "../../ui/icons";
import { changesView } from "../changes";
import { sheetGrid } from "../shortcuts-sheet";
import { updateText } from "./text";

export type SettingsTab = "general" | "appearance" | "shortcuts" | "about" | "updates";

export const TABS: Array<{ group: string; tabs: Array<{ id: SettingsTab; label: string; icon: string }> }> = [
  {
    group: "General",
    tabs: [
      { id: "general", label: "General", icon: GEAR },
      { id: "appearance", label: "Appearance", icon: SETTINGS_ICONS.appearance },
      { id: "shortcuts", label: "Shortcuts", icon: SETTINGS_ICONS.shortcuts },
    ],
  },
  {
    group: "Help & Info",
    tabs: [
      { id: "about", label: "About", icon: SETTINGS_ICONS.about },
      { id: "updates", label: "Updates", icon: SETTINGS_ICONS.updates },
    ],
  },
];

const REPO = "https://github.com/ctmakes/kibann-terminal";

/** What a tab is drawn from, and what its controls do. */
export interface TabContext {
  /** The config file's settings, once known. */
  settings: Settings | null;
  info: ConfigInfo | null;
  update: UpdateStatus | null;
  /** The installed monospaced fonts; null where they can't be listed. */
  fonts: string[] | null | undefined;
  /** CHANGELOG.md and the running version. */
  changelog: [string, string] | null;
  keymap: Keymap;
  /** The size panes use without a `font-size` line. */
  defaultFontSize: number;
  api: SettingsApi;
  /** Write `key = values` to the config file, saying so if it fails. */
  save(key: string, values: string[]): void;
  openConfig(reveal: boolean): void;
  /** A line at the top of the tab, for something that failed. */
  flash(text: string): void;
  /** Draw the tab again. */
  render(): void;
  /** Close Settings and open the theme picker. */
  chooseTheme(): void;
}

const div = (cls?: string, text?: string) => el("div", cls, text);

/** A button: `primary` is the tab's main action, solid in the accent
 * blue; the others are outlined. */
function button(text: string, run: () => void, primary = false): HTMLButtonElement {
  const b = el("button", primary ? "settings-button settings-primary" : "settings-button", text);
  b.addEventListener("click", run);
  return b;
}

function link(text: string, run: () => void): HTMLAnchorElement {
  const a = el("a", "settings-link", text);
  a.href = "#";
  a.addEventListener("click", (e) => {
    e.preventDefault();
    run();
  });
  return a;
}

/** A titled group of rows. */
function section(title: string, ...rows: HTMLElement[]): HTMLElement {
  return el("div", "settings-section", null, div("settings-section-title", title), ...rows);
}

/** A label (and a line under it) with a control on the right. */
function row(label: string, help: string, control: HTMLElement): HTMLElement {
  const text = el("div", "settings-row-text", null, div("settings-label", label));
  if (help) text.append(div("settings-help", help));
  return el("div", "settings-row", null, text, control);
}

/** An on/off switch for a `true`/`false` config key. */
function toggle(c: TabContext, key: string, on: boolean, change: (s: Settings, on: boolean) => void): HTMLElement {
  const b = el("button", "settings-switch", null, el("span", "settings-knob"));
  b.dataset.key = key;
  b.setAttribute("role", "switch");
  b.setAttribute("aria-checked", String(on));
  b.addEventListener("click", () => {
    // Shown at once; the file's echo confirms it.
    if (c.settings) change(c.settings, !on);
    c.render();
    c.save(key, [String(!on)]);
  });
  return b;
}

function general(c: TabContext): HTMLElement[] {
  const s = c.settings;
  const mac = c.keymap.platform === "mac";
  const out: HTMLElement[] = [];
  if (s) {
    out.push(
      section(
        "Behavior",
        row(
          "Notify when an agent needs you",
          "A system notification when an agent in a pane you aren't looking at waits for you or finishes.",
          toggle(c, "agent-notifications", s.agent_notifications, (x, on) => (x.agent_notifications = on)),
        ),
        row(
          mac ? "Keep running in the menu bar" : "Keep running in the tray",
          mac
            ? "Closing the window or Cmd+Q hides it, so agents can still notify you. Quit Kibann Terminal… ends everything."
            : "Closing the window hides it to the tray icon, so agents can still notify you; its Quit ends everything. Needs a desktop with a tray (on GNOME, the AppIndicator extension); without one, closing quits.",
          toggle(c, "menu-bar-icon", s.menu_bar_icon, (x, on) => (x.menu_bar_icon = on)),
        ),
        row(
          "Preview panes in the sidebar",
          "Hovering a pane in the sidebar shows it, live, beside the sidebar.",
          toggle(c, "sidebar-preview", s.sidebar_preview, (x, on) => (x.sidebar_preview = on)),
        ),
        row(
          "Reopen tabs and splits",
          "After a restart, the tabs and splits come back with fresh shells in the same directories.",
          toggle(c, "restore-layout", s.restore_layout, (x, on) => (x.restore_layout = on)),
        ),
      ),
    );
  }
  const rows: HTMLElement[] = [
    div("settings-note", "Every setting lives in this file, in Ghostty's syntax. Edits apply when you save it."),
    div("settings-path", c.info?.path ?? ""),
    el(
      "div",
      "settings-buttons",
      null,
      button("Open in Editor", () => c.openConfig(false)),
      button(mac ? "Show in Finder" : "Show in Folder", () => c.openConfig(true)),
    ),
  ];
  const problems = c.info?.problems ?? [];
  if (problems.length) {
    const head = div(undefined, problems.length === 1 ? "1 line can't be used:" : `${problems.length} lines can't be used:`);
    rows.push(el("div", "settings-problems", null, head, ...problems.map((p) => div("settings-problem", p))));
  }
  out.push(section("Config file", ...rows));
  return out;
}

function appearance(c: TabContext): HTMLElement[] {
  const s = c.settings;
  const info = c.info;
  const theme = div("settings-theme");
  if (info) theme.textContent = info.light === info.dark ? info.light : `Light: ${info.light} · Dark: ${info.dark}`;
  const themeBox = el("div", "settings-theme-box", null, theme, button("Choose…", () => c.chooseTheme(), true));
  const out = [
    section(
      "Colors",
      row("Theme", "Colors the terminals and the window. Choosing shows each theme live on your panes.", themeBox),
    ),
  ];
  if (!s) return out;
  const families = s.font_family;
  const fallbacks = families.slice(1);
  // The first family is chosen here; fallbacks from the file stay after it.
  const setFamily = (name: string) => c.save("font-family", name ? [name, ...fallbacks] : []);
  let family: HTMLElement;
  const current = families[0] ?? "";
  if (c.fonts) {
    const sel = el("select", "settings-field settings-font");
    const opt = (value: string, text: string) => Object.assign(el("option", undefined, text), { value });
    sel.append(opt("", "JetBrains Mono (built in)"));
    if (current && !c.fonts.includes(current)) sel.append(opt(current, `${current} (not installed)`));
    for (const f of c.fonts) sel.append(opt(f, f));
    sel.value = current;
    sel.addEventListener("change", () => setFamily(sel.value));
    family = sel;
  } else {
    const input = el("input", "settings-field settings-font");
    input.placeholder = "JetBrains Mono (built in)";
    input.value = current;
    input.addEventListener("change", () => {
      if (input.value.trim() !== current) setFamily(input.value.trim());
    });
    input.addEventListener("keydown", (e) => e.key === "Enter" && input.blur());
    family = input;
  }
  const size = s.font_size ?? c.defaultFontSize;
  const setSize = (n: number | null) =>
    c.save("font-size", n === null ? [] : [String(Math.round(Math.min(72, Math.max(6, n)) * 2) / 2)]);
  const num = Object.assign(el("input", "settings-field settings-size-input"), {
    type: "number",
    min: "6",
    max: "72",
    step: "0.5",
    value: String(size),
  });
  num.addEventListener("change", () => {
    const n = Number(num.value);
    if (Number.isFinite(n) && n > 0) setSize(n);
  });
  num.addEventListener("keydown", (e) => e.key === "Enter" && num.blur());
  const sizeBox = el("div", "settings-size", null, button("−", () => setSize(size - 1)), num, button("+", () => setSize(size + 1)));
  if (s.font_size !== null) sizeBox.append(link("Default", () => setSize(null)));
  const help = fallbacks.length
    ? `Then ${fallbacks.join(", ")} (from the config file), the built-in font, and the system's.`
    : "Tried first; then the built-in font and the system's, for CJK and emoji.";
  const keys = c.keymap.platform === "mac" ? "Cmd+= and Cmd+-" : "Ctrl+= and Ctrl+-";
  out.push(
    section("Font", row("Family", help, family), row("Size", `${keys} change it for now; this is where they return.`, sizeBox)),
  );
  return out;
}

function shortcuts(c: TabContext): HTMLElement[] {
  const note = el(
    "div",
    "settings-intro",
    null,
    "Ghostty's shortcuts. To change one, add a ",
    el("code", undefined, "keybind = …"),
    " line to the config file (",
    link("open it", () => c.openConfig(false)),
    ").",
  );
  return [note, sheetGrid(c.keymap)];
}

function about(c: TabContext): HTMLElement[] {
  const version = c.changelog?.[1] ?? "";
  const img = Object.assign(el("img", "settings-icon"), { src: iconUrl, alt: "" });
  const top = el(
    "div",
    "settings-about",
    null,
    img,
    div("settings-name", "Kibann Terminal"),
    div("settings-version", version ? `Version ${version}` : ""),
    link("GitHub", () => c.api.openUrl(REPO)),
  );
  const desc = div("settings-desc", "A terminal for working alongside coding agents, built on libghostty.");
  const features = el(
    "ul",
    "settings-features",
    null,
    ...[
      "Agents open panes beside you, run commands and wait on them",
      "Every agent's state at a glance, with a notification when one needs you",
      "Each pane shows its repo, branch and changes; click for the diff",
      "Shells keep running when the window closes",
    ].map((f) => el("li", undefined, f)),
  );
  const open = (text: string, url: string) => link(text, () => c.api.openUrl(url));
  const credits = el(
    "div",
    "settings-credits",
    null,
    el("div", undefined, null, "Built with ", el("span", "settings-heart", "♥"), " by ", open("@ctmakes", "https://ctmakes.com")),
    el(
      "div",
      undefined,
      null,
      "If you like it, try ",
      open("Note67", "https://note67.com"),
      ", ",
      open("Leapcount", "https://leapcount.com"),
      " and ",
      open("ZapYap", "https://zapyap.com"),
      " too.",
    ),
    div(undefined, "MIT licensed. Built on libghostty (MIT) and Tauri; themes from iTerm2-Color-Schemes (MIT); JetBrains Mono (OFL)."),
  );
  return [top, desc, section("Features", features), credits];
}

function updates(c: TabContext): HTMLElement[] {
  const [text, version] = c.changelog ?? ["", ""];
  const u: UpdateStatus = c.update ?? { state: "idle", version: null, error: null, checked: null };
  const said = updateText(u, version);
  const left = el(
    "div",
    "settings-update-text",
    null,
    div("settings-update-name", version ? `Kibann Terminal ${version}` : "Kibann Terminal"),
    div(u.state === "error" ? "settings-update-state error" : "settings-update-state", said.text),
  );
  const card = el("div", "settings-update", null, left);
  if (u.state === "ready") {
    card.append(button("Restart to Update", () => void c.api.installUpdate().catch((e) => c.flash(`Couldn't update: ${e}`)), true));
  } else if (u.state !== "dev") {
    const b = button("Check for Updates", () => void c.api.checkUpdates().catch((e) => c.flash(`Couldn't check: ${e}`)), true);
    b.disabled = !said.canCheck;
    card.append(b);
  }
  const notes = section("What's New", changesView(text, version));
  notes.classList.add("settings-notes");
  return [card, notes];
}

/** Each tab's content. */
export const TAB_BODIES: Record<SettingsTab, (c: TabContext) => HTMLElement[]> = {
  general,
  appearance,
  shortcuts,
  about,
  updates,
};
