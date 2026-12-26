// The template manager and the grid's editing bar over the real controller and
// the real Rust module — the host a headless test drives (P3.2, issue #26).
//
// Nothing here is a test double: `createRustGridTemplatePort()` is the compiled
// `player-core` module, the controller is the production one, and the dialogs
// are the production ones. What it adds is what a *window* would add — the
// open videos, the playlist's settings, the shell's own close — and the probes
// and diagnostic lines a test reads (`view=…`, `closed=…`, `templates=…`).
//
// No settings store, no engine, no libmpv, no clipboard: the session is JSON and
// the videos are ids.

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { Button } from "../../ui";
import { GridEditBar, type GridLookSettings } from "./GridEditBar";
import { GridTemplateManagerDialog } from "./GridTemplateManagerDialog";
import { createGridTemplatesController, type GridTemplatesController } from "./gridTemplateController";
import { createRustGridTemplatePort } from "./gridTemplateBridge";
import type { GridSession } from "./types";

/** A 3x3 Fixed grid with `videos` videos in its first places (row by row). */
export function previewSession(videos: number): GridSession {
  const cells = Array.from({ length: videos }, (_, index) => ({
    video_id: `v${index + 1}`,
    row: Math.floor(index / 3),
    col: index % 3,
    rowspan: 1,
    colspan: 1,
  }));

  return {
    grid_state: {
      mode: "fixed",
      rows: 3,
      cols: 3,
      preallocate: false,
      cells,
      video_order: cells.map((cell) => cell.video_id),
    },
    is_fixed: true,
    mode: "fixed",
    video_ids: cells.map((cell) => cell.video_id),
    flow_order: cells.map((cell) => cell.video_id),
    active_id: videos > 0 ? "v1" : null,
    templates: [],
  };
}

/** The shell's own bookkeeping, as the preview shows it. */
interface Shell {
  closed: string[];
  settings: { key: string; value: unknown }[];
  templates: { name: string }[];
}

/** The host: the manager dialog and the editing bar over one controller. */
export function GridTemplatesPreview() {
  const shell = signal<Shell>({ closed: [], settings: [], templates: [] });
  const look = signal<GridLookSettings>({
    preallocate: false,
    gridLineSnap: true,
    showGridLines: true,
    gridCrop: 0,
    tileCrop: 20,
  });
  const managerOpen = signal(false);
  const editOpen = signal(true);

  const make = (videos: number): GridTemplatesController =>
    createGridTemplatesController({
      port: createRustGridTemplatePort(),
      session: previewSession(videos),
      // The app's own confirmation is `showAlert`; the preview leaves it at the
      // default so a headless test answers through `app.onDialog`, exactly as a
      // user would press the system alert.
      onTemplates: (templates) => shell.set({ ...shell(), templates }),
      onPlaylistSettings: (settings) =>
        shell.set({ ...shell(), settings: [...shell().settings, ...settings] }),
      onCloseVideos: (ids) => shell.set({ ...shell(), closed: [...shell().closed, ...ids] }),
    });

  const rules = createRustGridTemplatePort();
  const controller = signal(make(8));
  const view = signal(controller().view());
  const suggestedName = signal<string | null>(null);

  /** The view, and the name a save would suggest: both come from the module. */
  const sync = (): void => {
    view.set(controller().view());
    suggestedName.set(rules.newTemplateName(controller().session()).name);
  };

  const rebuild = (videos: number): void => {
    const next = make(videos);
    controller.set(next);
    shell.set({ closed: [], settings: [], templates: [] });
    sync();
  };

  sync();

  return (
    <Window id="grid-templates-preview" title="Grid Templates" defaultSize={{ width: 1_100, height: 900 }}>
    <View class="flex-1 gap-3 bg-background p-4">
      <View class="flex-row flex-wrap gap-1.5">
        <Button size="sm" testID="probe-reset-3" onPress={() => rebuild(3)}>
          3 videos
        </Button>
        <Button size="sm" testID="probe-reset-8" onPress={() => rebuild(8)}>
          8 videos
        </Button>
        <Button size="sm" testID="probe-open-manager" onPress={() => managerOpen.set(true)}>
          Templates
        </Button>
        <Button size="sm" testID="probe-open-edit" onPress={() => editOpen.set(true)}>
          Edit
        </Button>
        <Button
          size="sm"
          testID="probe-close-manager"
          onPress={() => managerOpen.set(false)}
        >
          Close manager
        </Button>
      </View>

      <Text testID="probe-view">{`view=${JSON.stringify(view())}`}</Text>
      <Text testID="probe-shell">{`shell=${JSON.stringify(shell())}`}</Text>
      <Text testID="probe-notice">{`notice=${controller().notice() ?? ""}`}</Text>
      <Text testID="probe-error">{`error=${controller().error() ?? ""}`}</Text>

      <If when={editOpen()}>
        <GridEditBar
          controller={controller()}
          view={view()}
          activeId={controller().session().active_id}
          look={look()}
          onLookChange={(change) => look.set({ ...look(), ...change })}
          onChooseSize={() => managerOpen.set(true)}
          onChanged={sync}
        />
        <Text testID="probe-look">{`look=${JSON.stringify(look())}`}</Text>
      </If>

      <GridTemplateManagerDialog
        open={managerOpen()}
        onOpenChange={(open) => managerOpen.set(open)}
        view={view()}
        builtIns={controller().builtIns()}
        suggestedName={suggestedName()}
        error={controller().error()}
        onApplyBuiltIn={(name) => {
          void controller().applyBuiltIn(name).then(sync);
        }}
        onApplyOwn={(index) => {
          void controller().applyOwn(index).then(sync);
        }}
        onSave={(name) => {
          void controller().saveCurrent(name).then(sync);
        }}
        onRename={(index, name) => {
          void controller().renameOwn(index, name).then(sync);
        }}
        onDelete={(index) => {
          void controller().deleteOwn(index).then(sync);
        }}
        onDeleteAll={() => {
          void controller().deleteAll().then(sync);
        }}
      />
    </View>
    </Window>
  );
}

mount(GridTemplatesPreview);
