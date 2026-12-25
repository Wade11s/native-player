// The key-recording dialog (P3.3, issue #27).
//
// The app owns no DOM `keydown`: NSH delivers hardware keys to a **focused
// view** that declares `captureKeys` and `onKeyDown`
// (`.nsh/types/nsh/types.d.ts`, `nsh_core::KeyEvent`). This dialog is that
// view: `captureKeys="all"` on a focusable body that takes the keyboard focus
// when it opens, and `onKeyDown` hands the event to `ShortcutRecorder`
// (`./shortcutRecorder.ts`).
//
// Recording keys must not run commands, so the store suspends the whole app
// keymap while the dialog is open (`beginRecording`/`endRecording`, a depth
// counter): `Space` and the arrows reach this view instead of pausing or
// seeking the Active Cell. The editor owns that suspension, so it also holds
// when the dialog closes by Escape or the backdrop.
//
// `platform` is Command on macOS (NSH's `mod`) and `control` is the physical
// Control key, as `toNshKeystroke` reads them.

import { type JSX, type KeyEvent, signal, Text, View, type ViewRef } from "nsh";
import { Button, Dialog } from "../../ui";
import { motion } from "../../ui/motion";
import {
  type RecorderMode,
  type RecorderState,
  ShortcutRecorder,
} from "./shortcutRecorder";

/** What a captured key press does (the dialog's `onKeyDown`). */
export interface RecorderCapture {
  /** Feeds one `KeyEvent` to the recorder. */
  handle(event: KeyEvent): void;
}

export interface KeyRecorderDialogProps {
  /** Its title: the action's name. */
  title: string;
  /** `replace` for Change, `add` for an extra binding. */
  mode: RecorderMode;
  /** The chords the action already has. */
  existing: readonly string[];
  /** How many it may hold (`1` for the drop-switch hold key). */
  maxBindings: number;
  /** A chord's display label (`keystrokeLabel`, or the sequence itself). */
  labelOf: (chord: string) => string;
  /** Cancel, Escape, the backdrop or the close button. */
  onCancel: () => void;
  /** Save: the chord list to write. */
  onSave: (chords: string[]) => void;
  /**
   * The harness seam: the capture handler the focused view calls. `nsh test`'s
   * headless engine does not synthesize hardware keys into a view, so the
   * preview feeds this the same `KeyEvent` shape the platform would (see
   * `docs/spike/p3.3-shortcuts-verification.md`).
   */
  onCapture?: (capture: RecorderCapture) => void;
  /**
   * A **test harness slot** (the app passes nothing): the headless preview puts
   * its "feed a key" controls here, because NSH's headless engine routes
   * `app.keyboard.press` to app shortcuts, menus and inputs, never to a view's
   * `onKeyDown`, and a modal covers the views behind it.
   */
  harness?: JSX.Element;
  testID?: string;
}

/** The dialog the editor opens to record one chord. */
export function KeyRecorderDialog(props: KeyRecorderDialogProps): JSX.Element {
  const recorder = new ShortcutRecorder({ existing: props.existing, maxBindings: props.maxBindings });
  const state = signal<RecorderState>(recorder.state());
  const capture = signal<ViewRef | undefined>(undefined);

  const handle = (event: KeyEvent): void => {
    recorder.handle({
      key: event.key,
      code: event.code,
      modifiers: {
        control: event.modifiers.control,
        alt: event.modifiers.alt,
        shift: event.modifiers.shift,
        platform: event.modifiers.platform,
        altGraph: event.modifiers.altGraph,
      },
    });
    state.set(recorder.state());
  };

  // Registered once, so the preview can feed the very handler the platform
  // would call.
  props.onCapture?.({ handle });

  const save = (): void => {
    const result = recorder.save(props.mode);
    if (result.ok && result.chords !== undefined) props.onSave(result.chords);
  };

  const candidate = (): string | null => state().candidate;
  const preview = (): string => {
    const chord = candidate();
    return chord === null ? "Waiting for a key…" : props.labelOf(chord);
  };

  return (
    <Dialog
      open={true}
      onOpenChange={(open) => {
        if (!open) props.onCancel();
      }}
      title={props.title}
      description={props.mode === "add" ? "Add another shortcut" : "Record a new shortcut"}
      testID={props.testID ?? "keymap-record-dialog"}
      footer={
        <View class="flex-row gap-2">
          <Button testID="keymap-record-cancel" size="sm" variant="ghost" onPress={props.onCancel}>
            <Text>Cancel</Text>
          </Button>
          <Button
            testID="keymap-bind-escape"
            size="sm"
            variant="outline"
            onPress={() => {
              recorder.bindEscape();
              state.set(recorder.state());
            }}
          >
            <Text>Bind Escape</Text>
          </Button>
          <Button
            testID="keymap-record-save"
            size="sm"
            variant="primary"
            disabled={candidate() === null}
            onPress={save}
          >
            <Text>Save</Text>
          </Button>
        </View>
      }
    >
      <View class="gap-3">
        {/* The capture surface: takes the keyboard focus and every key. */}
        <View
          testID="keymap-record-capture"
          focusable={true}
          captureKeys="all"
          ref={(view) => {
            capture.set(view);
            view.focus();
          }}
          onKeyDown={handle}
          accessibilityLabel="Shortcut recorder"
          accessibilityHint="Press the keys to bind"
          class={`min-h-20 items-center justify-center gap-1 rounded-(--radius) border border-dashed border-input bg-muted px-3 py-4 transition-colors duration-[${motion.fast}ms] ease-out focus-visible:border-ring motion-reduce:transition-none`}
        >
          <Text class="text-base font-semibold text-foreground" testID="keymap-record-preview">
            {preview()}
          </Text>
          <Text class="text-center text-xs text-muted-foreground" testID="keymap-record-status">
            {state().hint}
          </Text>
        </View>

        <If when={props.existing.length > 0}>
          <View class="flex-row flex-wrap gap-1.5">
            <Each of={[...props.existing]} key={(chord) => chord}>
              {(chord) => (
                <Text class="rounded-(--radius) border border-border bg-secondary px-1.5 py-0.5 text-xs text-secondary-foreground">
                  {props.labelOf(chord())}
                </Text>
              )}
            </Each>
          </View>
        </If>

        <Text class="text-xs text-muted-foreground">
          Escape clears and arms (does not close). Two Escapes or Bind Escape sets Escape; Cancel closes.
        </Text>

        {props.harness}
      </View>
    </Dialog>
  );
}
