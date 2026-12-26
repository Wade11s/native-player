// The Keyboard Shortcuts editor (P3.3, issue #27).
//
// One dialog over one `KeymapStore`: search, category filter, "Only
// overridden", the keyboard/gesture tabs, a virtualized row list, the
// recorder, the conflict panel, Reset All (confirmed), Export and Import, and
// the Mouse & Wheel owner panel.
//
// NSH rules this file follows (`AGENTS.md` §5, the nsh skill):
//
// - the component body runs **once**: every value the UI shows is read in JSX
//   from a signal (the store's subscription bumps a revision signal), and every
//   handler reads `props`/signals at call time;
// - the list is a `List` (`each` + a `children` render function whose `item`
//   and `index` are **accessors**), so cells recycle and no row keeps state;
// - semantic tokens only — no raw color, no emoji, no text glyph icons;
// - the recorder suspends the app keymap for as long as it is open, through the
//   store's depth counter, so a recorded `Space` never pauses the Active Cell;
// - **one modal at a time**: while recording, the recorder dialog is what the
//   editor renders (the list comes back when it closes). NSH presents a dialog
//   per window, so the app never stacks two.
//
// Every binding shown is canonical Qt text (`"Ctrl+Shift+O"`) rendered through
// the injected `labelOf` (production: `keystrokeLabel`, so `⌘⇧O` shows); a
// mouse sequence shows as itself (`"Ctrl+Wheel-Up"`).

import { effect, type JSX, List, signal, Text, View } from "nsh";
import { Button, Dialog, Field, Select, showAlert, Switch } from "../../ui";
import { motion } from "../../ui/motion";
import { gestureChoices, SHORTCUT_CATEGORIES } from "./canonicalMap";
import type {
  AssignmentResolution,
  KeymapConflict,
  KeymapFilter,
  KeymapRow,
  KeymapRowKindFilter,
  KeymapStore,
} from "./keymapStore";
import { KeyRecorderDialog, type RecorderCapture } from "./KeyRecorderDialog";
import type { RecorderMode } from "./shortcutRecorder";

/** What Export/Import may ask the platform for. Production supplies a native
 * panel adapter; every test supplies a fake, so no `NSSavePanel` ever opens. */
export interface KeymapFileDialogs {
  /** Writes `text` to the file the user picks. */
  saveTextFile(
    defaultName: string,
    text: string,
  ): Promise<{ ok: boolean; path?: string; error?: string }>;
  /** Reads the file the user picks. */
  openTextFile(): Promise<{ ok: boolean; text?: string; path?: string; error?: string }>;
}

/** Which reset the user confirmed. */
export type ResetKind = "shortcuts" | "gestures" | "all";

export interface KeymapEditorProps {
  /** Open (controlled): the app owns it and keeps it in sync. */
  open: boolean;
  /** The dialog asked to close. */
  onOpenChange: (event: { open: boolean }) => void;
  /** The store (`createKeymapStore`). */
  store: KeymapStore;
  /** `keymap.label` behind it, so the badges show `⌘⇧O`. */
  labelOf: (chord: string) => string;
  /** Export/Import panels; without them those two buttons are disabled. */
  fileDialogs?: KeymapFileDialogs;
  /** A reset confirmation; the default is the platform's alert. */
  confirmReset?: (kind: ResetKind) => Promise<boolean>;
  /** The harness seam the recorder reports its capture handler through. */
  onRecorderCapture?: (capture: RecorderCapture) => void;
  /** A **test harness slot** shown inside the recorder dialog (the app passes
   * nothing); see `KeyRecorderDialog`'s `harness`. */
  recorderHarness?: JSX.Element;
  /** `dialog` (the app's sheet) or `inline` (the shell's own window). */
  variant?: "dialog" | "inline";
  testID?: string;
}

/** A stable test-id fragment for an action, gesture or chord. */
export function keymapTestId(id: string): string {
  return id.replace(/[^A-Za-z0-9]+/g, "-");
}

/** The tabs: every row, the shortcuts, or the mouse gestures. */
const TABS: readonly { value: KeymapRowKindFilter; title: string; testID: string }[] = [
  { value: "all", title: "All", testID: "keymap-tab-all" },
  { value: "keyboard", title: "Shortcuts", testID: "keymap-tab-keyboard" },
  { value: "gesture", title: "Mouse & Gestures", testID: "keymap-tab-gestures" },
];

/** The platform's own reset confirmation (destructive, cancelable). */
async function confirmWithAlert(kind: ResetKind): Promise<boolean> {
  const what = kind === "gestures" ? "gesture binding" : "shortcut binding";
  const outcome = await showAlert({
    title:
      kind === "all"
        ? "Reset Everything?"
        : `Reset All ${kind === "gestures" ? "Gestures" : "Shortcuts"}?`,
    description: `Every ${what} goes back to its default. This cannot be undone.`,
    confirm: "Reset",
    destructive: true,
    cancel: "Cancel",
    closeOnEscape: true,
  });
  return outcome.confirmed === true;
}

/** The editor. */
export function KeymapEditor(props: KeymapEditorProps): JSX.Element {
  const query = signal("");
  const category = signal("all");
  const onlyOverridden = signal(false);
  const kind = signal<KeymapRowKindFilter>("all");
  // Bumped by the store's subscription: every read below re-runs with it.
  const revision = signal(0);
  const notice = signal<string | null>(null);
  const importError = signal<string | null>(null);
  const recorder = signal<{
    id: string;
    title: string;
    mode: RecorderMode;
    existing: string[];
    maxBindings: number;
  } | null>(null);
  const mouseQuery = signal("");
  const conflict = signal<{
    id: string;
    chords: string[];
    candidate: string;
    conflicts: KeymapConflict[];
  } | null>(null);

  // Subscribed once; the cleanup runs when the editor unmounts.
  const unsubscribe = props.store.subscribe(() => revision.update((count) => count + 1));
  effect(() => {
    return () => unsubscribe();
  });

  // The recorder holds the app keymap suspended for as long as it is open.
  // The two calls live in the open/close paths (not in an `effect`: bumping the
  // revision from inside one would re-enter the graph), and the effect below
  // only guarantees the suspension is released when the editor unmounts.
  const startRecording = (next: NonNullable<ReturnType<typeof recorder>>): void => {
    props.store.beginRecording();
    recorder.set(next);
  };

  const stopRecording = (): void => {
    if (recorder() === null) return;
    recorder.set(null);
    props.store.endRecording();
  };

  effect(() => {
    return () => {
      if (props.store.isRecording()) props.store.endRecording();
    };
  });

  /** The rows the filters select, re-read after every store change. */
  const rows = (): KeymapRow[] => {
    revision();
    const filter: KeymapFilter = {
      query: query(),
      category: category(),
      onlyOverridden: onlyOverridden(),
      kind: kind(),
    };
    return props.store.rows(filter);
  };

  /** One row by id, for a sentence about it. */
  const rowOf = (id: string): KeymapRow | undefined => {
    revision();
    return props.store.rows({}).find((row) => row.id === id);
  };

  const titleOf = (id: string): string => rowOf(id)?.title ?? id;

  const close = (): void => {
    stopRecording();
    conflict.set(null);
    props.onOpenChange({ open: false });
  };

  const apply = (id: string, chords: string[], resolution: AssignmentResolution): void => {
    const result = props.store.applyAssignment(id, chords, resolution);
    if (!result.ok) {
      notice.set(
        result.reason === "not-allowed"
          ? "That shortcut cannot be used for this action."
          : (result.error ?? "The shortcut could not be saved."),
      );
      return;
    }
    if (result.lostChords !== undefined && result.lostChords.length > 0) {
      const lost = result.lostChords[0];
      notice.set(
        `Upstream priority keeps ${lost?.chord ?? ""} on ${titleOf(lost?.ownerActionId ?? "")}.`,
      );
      return;
    }
    if (result.reassignedFrom !== undefined && result.reassignedFrom.length > 0) {
      notice.set(`Reassigned from ${titleOf(result.reassignedFrom[0])}.`);
      return;
    }
    notice.set(null);
  };

  const saveRecording = (id: string, chords: string[]): void => {
    const candidate = chords[chords.length - 1];
    if (candidate === undefined) return;
    const preview = props.store.recordCandidate(id, candidate);
    if (!preview.ok) {
      notice.set(
        preview.reason === "not-allowed"
          ? "That shortcut cannot be used for this action."
          : "That is not a shortcut.",
      );
      return;
    }
    if (preview.status === "conflict" && (preview.conflicts?.length ?? 0) > 0) {
      // One modal at a time: the recorder closes, the conflict panel shows.
      stopRecording();
      conflict.set({
        id,
        chords,
        candidate,
        conflicts: preview.conflicts ?? [],
      });
      return;
    }
    stopRecording();
    apply(id, chords, "auto");
  };

  const exportKeymap = async (): Promise<void> => {
    const dialogs = props.fileDialogs;
    if (dialogs === undefined) return;
    const saved = await dialogs.saveTextFile("keymap.json", props.store.exportText());
    if (saved.ok) {
      importError.set(null);
      notice.set(`Exported to ${saved.path ?? "the chosen file"}.`);
    } else if (saved.error !== undefined) {
      notice.set(saved.error);
    }
  };

  const importKeymap = async (): Promise<void> => {
    const dialogs = props.fileDialogs;
    if (dialogs === undefined) return;
    const opened = await dialogs.openTextFile();
    if (!opened.ok || opened.text === undefined) {
      if (opened.error !== undefined) importError.set(opened.error);
      return;
    }
    const result = props.store.importText(opened.text);
    if (!result.ok) {
      importError.set(result.error ?? "The file could not be read.");
      return;
    }
    importError.set(null);
    const skipped = (result.unknownKeys?.length ?? 0) + (result.dropped?.length ?? 0);
    const imported = Object.keys(result.overrides ?? {}).length;
    notice.set(
      skipped === 0
        ? `Imported ${imported} override${imported === 1 ? "" : "s"}.`
        : `Imported, skipping ${skipped} entr${skipped === 1 ? "y" : "ies"} this build cannot use.`,
    );
  };

  const reset = async (resetKind: ResetKind): Promise<void> => {
    const confirm = props.confirmReset ?? confirmWithAlert;
    if (!(await confirm(resetKind))) return;
    const result =
      resetKind === "shortcuts"
        ? props.store.resetAllShortcuts()
        : resetKind === "gestures"
          ? props.store.resetAllGestures()
          : props.store.resetEverything();
    notice.set(result.ok ? "Reset to the defaults." : (result.error ?? null));
  };

  /** The mouse-chord owner picker's items. */
  const mouseOwnerItems = (): { value: string; title: string }[] => {
    revision();
    const query = mouseQuery().trim().toLowerCase();
    return props.store
      .rows({})
      .filter((row) => row.kind !== "gesture")
      .filter((row) => query === "" || row.title.toLowerCase().includes(query))
      .map((row) => ({ value: row.id, title: row.title }));
  };

  /** The mouse chords an **action** owns (a gesture's own drags are edited on
   * its row), so the panel stays short and each chord has one place. */
  const mouseRows = (): { chord: string; ownerId: string | null; ownerTitle: string }[] => {
    revision();
    return props.store
      .mouseBindings()
      .filter((binding) => binding.ownerId !== null && !binding.ownerId.startsWith("gesture:"));
  };

  /** The editor's body: filters, list, panels, global actions. */
  const content = (): JSX.Element => (
    <View class="gap-3">
      <Field
        label="Search"
        value={query()}
        onChange={({ value }) => query.set(value)}
        help="Action, category, gesture or shortcut"
      />

      <View class="flex-row items-center gap-2">
        <Select
          items={[
            { value: "all", title: "All Categories" },
            ...SHORTCUT_CATEGORIES.map((entry) => ({ value: entry.value, title: entry.title })),
          ]}
          value={category()}
          accessibilityLabel="Category"
          testID="keymap-category-select"
          class="w-40"
          onChange={({ value }) => category.set(value ?? "all")}
        />
        <Switch
          checked={onlyOverridden()}
          accessibilityLabel="Only overridden"
          testID="keymap-only-overridden"
          onChange={({ checked }) => onlyOverridden.set(checked)}
        >
          <Text class="text-xs text-foreground">Only overridden</Text>
        </Switch>
      </View>

      <View class="flex-row gap-1">
        <Each of={[...TABS]} key={(tab) => tab.value}>
          {(tab) => (
            <Text
              testID={tab().testID}
              onPress={() => kind.set(tab().value)}
              class={`rounded-(--radius) px-2 py-1 text-xs transition-colors duration-[${motion.instant}ms] ease-out motion-reduce:transition-none ${
                kind() === tab().value
                  ? "bg-primary text-primary-foreground"
                  : "bg-secondary text-secondary-foreground hover:bg-accent"
              }`}
            >
              {tab().title}
            </Text>
          )}
        </Each>
      </View>

      <List
        each={rows()}
        keyExtractor={(row) => row.id}
        estimatedItemSize={84}
        testID="keymap-list"
        empty={<Text class="py-6 text-center text-sm text-muted-foreground">No shortcuts match.</Text>}
        class={`${kind() === "gesture" ? "h-32" : "h-56"} rounded-(--radius) border border-border`}
      >
        {(row) => (
          <View
            testID={`keymap-row-${keymapTestId(row().id)}`}
            class="gap-1.5 border-b border-border px-2 py-2"
          >
            <View class="flex-row items-center gap-2">
              <Text class="flex-1 text-sm font-medium text-foreground">{row().title}</Text>
              <If when={row().menuOwned}>
                <Text
                  testID={`keymap-menu-hint-${keymapTestId(row().id)}`}
                  class="text-xs text-muted-foreground"
                >
                  {`Menu ${row().menuShortcutLabel ?? ""}`}
                </Text>
              </If>
            </View>

            <View class="flex-row flex-wrap items-center gap-1.5">
              <If when={row().bindings.length === 0}>
                <Text class="text-xs text-muted-foreground">Unassigned</Text>
              </If>
              <Each of={row().bindings} key={(chord) => chord}>
                {(chord, index) => (
                  <Text class="rounded-(--radius) border border-border bg-secondary px-1.5 py-0.5 text-xs text-secondary-foreground">
                    {row().bindingLabels[index()] ?? chord()}
                  </Text>
                )}
              </Each>
              <If when={row().conflicts.length > 0}>
                <Text
                  testID={`keymap-conflict-${keymapTestId(row().id)}`}
                  class="text-xs text-destructive"
                >
                  {`In use by ${row().conflicts[0]?.title ?? ""}`}
                </Text>
              </If>
            </View>

            <View class="flex-row gap-1.5">
              <If when={row().kind !== "gesture"}>
                <Button
                  testID={`keymap-change-${keymapTestId(row().id)}`}
                  size="sm"
                  variant="outline"
                  disabled={!row().editable}
                  onPress={() =>
                    startRecording({
                      id: row().id,
                      title: row().title,
                      mode: "replace",
                      existing: row().bindings,
                      maxBindings: row().maxBindings,
                    })
                  }
                >
                  <Text>Change</Text>
                </Button>
              </If>
              <If when={row().kind !== "gesture"}>
                <Button
                  testID={`keymap-add-${keymapTestId(row().id)}`}
                  size="sm"
                  variant="ghost"
                  disabled={!row().editable || row().bindings.length >= row().maxBindings}
                  onPress={() =>
                    startRecording({
                      id: row().id,
                      title: row().title,
                      mode: "add",
                      existing: row().bindings,
                      maxBindings: row().maxBindings,
                    })
                  }
                >
                  <Text>Add</Text>
                </Button>
              </If>
              <If when={row().kind === "gesture" && row().editable}>
                <Select
                  items={gestureChoices(row().id).map((choice) => ({ value: choice, title: choice }))}
                  value={row().primaryBinding}
                  accessibilityLabel={`${row().title} gesture`}
                  testID={`keymap-gesture-select-${keymapTestId(row().id)}`}
                  class="w-48"
                  onChange={({ value }) => {
                    if (value === null) return;
                    apply(row().id, [value], "auto");
                  }}
                />
              </If>
              <Button
                testID={`keymap-reset-${keymapTestId(row().id)}`}
                size="sm"
                variant="ghost"
                disabled={!row().isOverridden}
                onPress={() => {
                  const result = props.store.resetAction(row().id);
                  notice.set(result.ok ? null : (result.error ?? null));
                }}
              >
                <Text>Reset</Text>
              </Button>
            </View>
          </View>
        )}
      </List>

      <If when={kind() === "gesture"}>
        <View class="gap-2 rounded-(--radius) border border-border p-2" testID="keymap-mouse-panel">
          <Text class="text-sm font-medium text-foreground">Mouse &amp; Wheel</Text>
          <Text class="text-xs text-muted-foreground">
            Each mouse chord belongs to one action. Choosing another moves it there.
          </Text>
          <Field
            label="Mouse chord action search"
            value={mouseQuery()}
            onChange={({ value }) => mouseQuery.set(value)}
            help="Narrow the action list"
          />
          <Each of={mouseRows()} key={(binding) => binding.chord}>
            {(binding) => (
              <View class="flex-row items-center gap-2">
                <Text class="w-32 text-xs text-foreground">{binding().chord}</Text>
                <Select
                  items={mouseOwnerItems()}
                  value={binding().ownerId}
                  accessibilityLabel="Mouse chord action"
                  testID={`keymap-mouse-select-${keymapTestId(binding().chord)}`}
                  onChange={({ value }) => {
                    if (value === null) return;
                    const result = props.store.assignMouseBinding(value, binding().chord, "reassign");
                    notice.set(
                      result.ok
                        ? `${binding().chord} now runs ${titleOf(value)}.`
                        : (result.error ?? null),
                    );
                  }}
                />
              </View>
            )}
          </Each>
        </View>
      </If>

      <View class="flex-row flex-wrap gap-1.5">
        <Button
          testID="keymap-reset-all-shortcuts"
          size="sm"
          variant="destructive"
          onPress={() => void reset("shortcuts")}
        >
          <Text>Reset All Shortcuts to Defaults</Text>
        </Button>
        <Button
          testID="keymap-reset-all-gestures"
          size="sm"
          variant="destructive"
          onPress={() => void reset("gestures")}
        >
          <Text>Reset All Gestures to Defaults</Text>
        </Button>
      </View>

      <View class="flex-row flex-wrap gap-1.5">
        <Button
          testID="keymap-export"
          size="sm"
          variant="outline"
          disabled={props.fileDialogs === undefined}
          onPress={() => void exportKeymap()}
        >
          <Text>Export Keymap…</Text>
        </Button>
        <Button
          testID="keymap-import"
          size="sm"
          variant="outline"
          disabled={props.fileDialogs === undefined}
          onPress={() => void importKeymap()}
        >
          <Text>Import Keymap…</Text>
        </Button>
      </View>

      <If when={notice() !== null}>
        <Text testID="keymap-notice" class="text-xs text-muted-foreground">
          {notice()}
        </Text>
      </If>
      <If when={importError() !== null}>
        <Text testID="keymap-import-error" class="text-xs text-destructive">
          {importError()}
        </Text>
      </If>
    </View>
  );

  /** The conflict panel, shown in the editor in place of a stacked dialog. */
  const conflictPanel = (): JSX.Element => (
    <View
      testID="keymap-conflict-dialog"
      class="gap-2 rounded-(--radius) border border-destructive p-2"
    >
      <Text role="header" class="text-sm font-semibold text-foreground">
        Shortcut already in use
      </Text>
      <Text testID="keymap-conflict-note" class="text-xs text-muted-foreground">
        {`${conflict()?.candidate ?? ""} is bound to ${(conflict()?.conflicts ?? [])
          .map((entry) => entry.title)
          .join(", ")}. Reassign unbinds it there and binds it here; Keep Both lets upstream's priority decide, which may leave it there.`}
      </Text>
      <View class="flex-row gap-1.5">
        <Button
          testID="keymap-conflict-cancel"
          size="sm"
          variant="ghost"
          onPress={() => conflict.set(null)}
        >
          <Text>Cancel</Text>
        </Button>
        <Button
          testID="keymap-conflict-keepboth"
          size="sm"
          variant="outline"
          onPress={() => {
            const pending = conflict();
            if (pending === null) return;
            conflict.set(null);
            apply(pending.id, pending.chords, "keepBoth");
          }}
        >
          <Text>Keep Both</Text>
        </Button>
        <Button
          testID="keymap-conflict-reassign"
          size="sm"
          variant="primary"
          onPress={() => {
            const pending = conflict();
            if (pending === null) return;
            conflict.set(null);
            apply(pending.id, pending.chords, "reassign");
          }}
        >
          <Text>Reassign</Text>
        </Button>
      </View>
    </View>
  );

  /** The editor's dialog (or its inline form). */
  const editorSurface = (): JSX.Element => {
    const body = (
      <View class="gap-3">
        {content()}
        {conflict() !== null ? conflictPanel() : null}
      </View>
    );

    if (props.variant === "inline") {
      return (
        <View testID={props.testID ?? "keymap-editor"} class="gap-3 p-4">
          {body}
        </View>
      );
    }

    return (
      <Dialog
        open={props.open}
        onOpenChange={(open) => {
          if (!open) close();
        }}
        title="Keyboard Shortcuts"
        description="Every action's keys, and the mouse gestures"
        testID={props.testID ?? "keymap-editor"}
        footer={
          <Button variant="primary" testID="keymap-done" onPress={close}>
            <Text>Done</Text>
          </Button>
        }
      >
        {body}
      </Dialog>
    );
  };

  // One modal at a time (NSH presents one dialog per window): the recorder
  // replaces the editor until it closes. The branch is a JSX ternary so the
  // swap is reactive — the component body itself runs once.
  return (
    <View class="flex-1">
      {recorder() !== null
        ? (
            <KeyRecorderDialog
              title={recorder()?.title ?? ""}
              mode={recorder()?.mode ?? "replace"}
              existing={recorder()?.existing ?? []}
              maxBindings={recorder()?.maxBindings ?? Number.POSITIVE_INFINITY}
              labelOf={props.labelOf}
              onCapture={(capture) => props.onRecorderCapture?.(capture)}
              harness={props.recorderHarness}
              onCancel={stopRecording}
              onSave={(chords) => {
                const pending = recorder();
                if (pending !== null) saveRecording(pending.id, chords);
              }}
            />
          )
        : editorSurface()}
    </View>
  );
}
