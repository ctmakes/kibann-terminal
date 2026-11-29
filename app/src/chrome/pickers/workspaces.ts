// Workspace files (View → Open Workspace… / Save Workspace…): a searchable
// list of the project's, the user's and the built-in workspaces, and a name
// field to save the window as one. The files themselves are read and
// written by the app's backend (`files::workspace`); see README "Workspace
// files".

import type { WorkspaceApi } from "../../host";
import type { WorkspaceEntry } from "../../proto/generated/WorkspaceEntry";
import { el } from "../../ui/dom";
import type { Overlays } from "../../ui/overlay";
import { Picker } from "../../ui/picker";
import type { PaneId } from "../layout";

const ORIGIN: Record<WorkspaceEntry["origin"], string> = {
  project: "this project",
  user: "yours",
  builtin: "built in",
  file: "file",
};

export class WorkspacePicker {
  readonly picker: Picker<WorkspaceEntry>;
  private mode: "open" | "save" = "open";
  private all: WorkspaceEntry[] = [];
  private pane: PaneId | null = null;
  /** In save mode: the name already asked to replace. */
  private replacing: string | null = null;

  constructor(
    overlays: Overlays,
    private readonly api: WorkspaceApi,
    private readonly opts: {
      /** Called after it closes, to put focus back in the terminal. */
      onClose(): void;
      notice(text: string): void;
    },
  ) {
    this.picker = overlays.add(
      new Picker<WorkspaceEntry>(overlays, {
        kind: "workspaces",
        hint: "",
        name: (l) => l.name,
        words: (l) => `${l.name} ${l.about ?? ""} ${ORIGIN[l.origin]}`,
        row: (l) => [
          el("div", "picker-text", null, el("div", "picker-name", l.name), ...(l.about ? [el("div", "picker-about", l.about)] : [])),
          el("span", "picker-tag", ORIGIN[l.origin]),
        ],
        none: () => (this.mode === "open" ? (this.all.length ? "No workspace matches." : "") : undefined),
        selectable: () => this.mode === "open",
        typed: () => (this.replacing = null),
        // Saving: a click takes the name.
        click: (l, i) => {
          if (this.mode === "open") {
            this.picker.at = i;
            void this.choose(l);
          } else {
            this.picker.input.value = l.name;
            this.picker.input.focus();
          }
        },
        pick: (l) => void (this.mode === "open" ? this.choose(l) : this.save()),
        cancel: () => this.opts.onClose(),
      }),
    );
  }

  /** Open to pick a workspace to open, or to name the window to save. */
  async open(mode: "open" | "save", pane: PaneId | null): Promise<void> {
    if (this.picker.visible) {
      if (this.mode === mode) return;
      this.picker.close();
    }
    this.mode = mode;
    this.pane = pane;
    this.replacing = null;
    this.all = [];
    this.picker.show(mode === "open" ? "Search workspaces" : "Name the workspace (saved to your workspaces)");
    this.setHint();
    try {
      this.all = await this.api.list(pane);
    } catch (e) {
      this.opts.notice(`Couldn't list the workspaces: ${e}`);
    }
    if (this.picker.visible) this.picker.setItems(this.mode === "open" ? this.all : this.all.filter((l) => l.origin === "user"));
  }

  private setHint(text?: string): void {
    this.picker.hint.textContent = text ?? (this.mode === "open" ? "↑↓ choose   ↩ open   esc cancel" : "↩ save   esc cancel");
  }

  private close(): void {
    this.picker.hide();
    this.opts.onClose();
  }

  private async choose(entry: WorkspaceEntry | undefined): Promise<void> {
    if (!entry) return;
    const pane = this.pane;
    this.close();
    try {
      await this.api.open(entry, pane);
    } catch (e) {
      this.opts.notice(`Couldn't open ${entry.name}: ${e}`);
    }
  }

  private async save(): Promise<void> {
    const name = this.picker.query;
    if (!name) return;
    if (!/^[^/\\.][^/\\]*$/.test(name)) {
      this.setHint("A name can't start with a dot or hold a slash.");
      return;
    }
    try {
      const path = await this.api.save(name, this.replacing === name);
      this.close();
      this.opts.notice(`Saved the workspace as ${name} (${path})`);
    } catch (e) {
      const msg = String(e);
      if (msg.includes("exists") && this.replacing !== name) {
        this.replacing = name;
        this.setHint(`${name} exists. ↩ again replaces it.`);
        return;
      }
      this.close();
      this.opts.notice(`Couldn't save the workspace: ${msg}`);
    }
  }
}
