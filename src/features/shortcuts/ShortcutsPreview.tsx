// The Keyboard Shortcuts editor's headless test screen (P3.3, issue #27).
//
// Like `src/features/settings/SettingsPreview.tsx` this is the harness the
// pure-headless `nsh test` run drives (`KeymapEditor.test.tsx`): the real
// store, the real live binding port (`keymap.bind` over an app that exists),
// the real editor and recorder, and diagnostics the test reads.
//
// The store's settings are **in memory** (`src/features/settings/memoryPorts.ts`),
// so no `settings.json` is written; the engine is a recording stand-in, so no
// session opens. The file panels are in memory too, so Export/Import never
// opens a native panel.
//
// The **feed** buttons exist because NSH's headless engine routes
// `app.keyboard.press` to app shortcuts, menu items and focused inputs, but
// never synthesizes a hardware key event into a view's `onKeyDown` (the probe
// is in `docs/spike/p3.3-shortcuts-verification.md`). They call the recorder's
// own capture handler with the same `KeyEvent` shape the platform sends, so the
// rest of the flow — preview, Save, conflicts, persistence — is exercised for
// real. The keyboard press itself is still used to prove the app keymap is
// suspended (`space` and `mod+right` fire nothing while recording).

import { effect, mount, signal, Text, View } from "nsh";
import type { KeyEvent } from "nsh";
import { Window } from "nsh/desktop";

import { keystrokeLabel } from "../../runtime/actionKeymap";
import {
  defaultCellActionState,
  emptyActionContextState,
  type ActionContext,
} from "../../runtime/actionTypes";
import { createMemorySettingsPort } from "../settings/memoryPorts";
import { qtChordLabel } from "./canonicalMap";
import { KeymapEditor, type KeymapFileDialogs } from "./KeymapEditor";
import type { RecorderCapture } from "./KeyRecorderDialog";
import { createKeymapStore } from "./keymapStore";
import { createKeymapBindingPort } from "./shortcutBindings";

/** The engine calls the live binding made, in order. */
const calls = signal<string[]>([]);

/** Whether the editor is open. */
const editorOpen = signal(false);

/** Bumped by the store's subscription: the diagnostics below read it. */
const revision = signal(0);

/** The recorder's capture handler while a recorder is open. */
let capture: RecorderCapture | null = null;

/** What the in-memory file panel holds. */
const fileText = signal("");

/** One cell, playing, with a recording engine. */
function dispatchContext(): ActionContext {
  const state = emptyActionContextState();
  const cell = defaultCellActionState("a");
  state.activeCellId = "a";
  state.order = ["a"];
  state.cells = {
    a: {
      ...cell,
      hasVideo: true,
      pausable: true,
      seekable: true,
      playback: "playing",
      durationMs: 60_000,
      positionMs: 1_000,
    },
  };
  return {
    state: () => state,
    engine: {
      play: () => calls.set([...calls(), "play"]),
      pause: () => calls.set([...calls(), "pause"]),
      togglePause: () => calls.set([...calls(), "togglePause"]),
      seekRelative: (_id, delta) => calls.set([...calls(), `seek:${delta}`]),
      setVolumePercent: (_id, percent) => calls.set([...calls(), `volume:${percent}`]),
      setRate: (_id, rate) => calls.set([...calls(), `rate:${rate}`]),
    },
  };
}

/** The in-memory file panel (never a native panel). */
const fileDialogs: KeymapFileDialogs = {
  saveTextFile: async (_defaultName, text) => {
    fileText.set(text);
    return { ok: true, path: "/tmp/np-i27-keymap.json" };
  },
  openTextFile: async () => ({ ok: true, text: fileText(), path: "/tmp/np-i27-keymap.json" }),
};

/** The in-memory store and the live binding, created once per app. */
const memory = createMemorySettingsPort();
const handle = memory.port.create("keymap-preview");
const store = createKeymapStore({
  port: memory.port,
  handle,
  binding: createKeymapBindingPort(),
  dispatchContext,
  autoApplyBindings: true,
  labelOf: (chord) => qtChordLabel(chord, keystrokeLabel),
});

/** A full `KeyEvent`, as the platform's `onKeyDown` sends it. */
function keyEvent(
  key: string,
  code: string,
  modifiers: Partial<KeyEvent["modifiers"]> = {},
  repeat = false,
): KeyEvent {
  return {
    key,
    code,
    modifiers: {
      control: false,
      alt: false,
      shift: false,
      platform: false,
      altGraph: false,
      ...modifiers,
    },
    repeat,
    defaultPrevented: true,
    timestamp: 0,
    cancelled: false,
    isComposing: false,
  };
}

/** The recorder's own feed buttons (see the file comment). */
const FEEDS: readonly { id: string; title: string; event: KeyEvent }[] = [
  { id: "feed-p", title: "Feed p", event: keyEvent("p", "KeyP") },
  { id: "feed-mod-p", title: "Feed mod+p", event: keyEvent("p", "KeyP", { platform: true }) },
  { id: "feed-space", title: "Feed space", event: keyEvent(" ", "Space") },
  { id: "feed-escape", title: "Feed escape", event: keyEvent("Escape", "Escape") },
  { id: "feed-mod-right", title: "Feed mod+right", event: keyEvent("ArrowRight", "ArrowRight", { platform: true }) },
  { id: "feed-shift-space", title: "Feed shift+space", event: keyEvent(" ", "Space", { shift: true }) },
  { id: "feed-plus", title: "Feed shift+=", event: keyEvent("+", "Equal", { shift: true }) },
];

function ShortcutsPreview() {
  const unsubscribe = store.subscribe(() => revision.update((count) => count + 1));
  effect(() => {
    return () => unsubscribe();
  });

  // The store reads its persisted map and binds once the app exists.
  store.load();
  effect(() => {
    return () => store.dispose();
  });

  const rowOf = (id: string): Record<string, unknown> | null => {
    const row = store.rows({}).find((entry) => entry.id === id);
    if (row === undefined) return null;
    return {
      bindings: row.bindings,
      labels: row.bindingLabels,
      isOverridden: row.isOverridden,
      conflicts: row.conflicts.map((conflict) => conflict.actionId),
      editable: row.editable,
      menuOwned: row.menuOwned,
    };
  };

  return (
    <Window id="shortcuts-preview" title="Shortcuts preview" defaultSize={{ width: 980, height: 820 }}>
      <View class="flex-1 gap-2 bg-background p-4">
        <View class="flex-row flex-wrap gap-2">
          <Text
            testID="open-editor"
            class="rounded-(--radius) border border-input px-3 py-1 text-sm text-foreground"
            onPress={() => editorOpen.set(true)}
          >
            Open keyboard shortcuts
          </Text>
          <Text
            testID="reset-calls"
            class="rounded-(--radius) border border-input px-3 py-1 text-sm text-foreground"
            onPress={() => calls.set([])}
          >
            Clear calls
          </Text>
          <Text
            testID="reset-store"
            class="rounded-(--radius) border border-input px-3 py-1 text-sm text-foreground"
            onPress={() => {
              store.resetEverything();
              capture = null;
            }}
          >
            Reset everything
          </Text>
          <Text
            testID="import-garbage"
            class="rounded-(--radius) border border-input px-3 py-1 text-sm text-foreground"
            onPress={() => fileText.set("{ not json")}
          >
            Garbage file
          </Text>
          <Text
            testID="import-p29"
            class="rounded-(--radius) border border-input px-3 py-1 text-sm text-foreground"
            onPress={() =>
              fileText.set(
                JSON.stringify({ "playback.playPause": ["mod+shift+p"], "file.openFiles": ["mod+alt+p"] }),
              )
            }
          >
            P2.9 map
          </Text>
          <Text
            testID="import-bare"
            class="rounded-(--radius) border border-input px-3 py-1 text-sm text-foreground"
            onPress={() => fileText.set(JSON.stringify({ "Play / Pause": ["Ctrl+Alt+P"] }))}
          >
            Bare upstream map
          </Text>
          <Text
            testID="import-bad-version"
            class="rounded-(--radius) border border-input px-3 py-1 text-sm text-foreground"
            onPress={() =>
              fileText.set(
                JSON.stringify({ format: "nativeplayer-keymap", version: 2, "player/keymap": {} }),
              )
            }
          >
            Bad version
          </Text>
        </View>

        {/* Diagnostics: what the store, the binding and the engine hold. */}
        <Text testID="diag-size">{`size=${revision() > -1 ? store.bindingSize() : 0}`}</Text>
        <Text testID="diag-bound">{`bound=${revision() > -1 ? store.isBound() : false}`}</Text>
        <Text testID="diag-recording">{`recording=${revision() > -1 ? store.isRecording() : false}`}</Text>
        <Text testID="diag-calls">{`calls=${calls().join(",")}`}</Text>
        <Text testID="diag-overrides">{`overrides=${revision() > -1 ? JSON.stringify(store.overrides()) : "{}"}`}</Text>
        <Text testID="diag-pause">{`pause=${revision() > -1 ? JSON.stringify(rowOf("playback.playPause")) : ""}`}</Text>
        <Text testID="diag-rate">{`rate=${revision() > -1 ? JSON.stringify(rowOf("playback.rateUp")) : ""}`}</Text>
        <Text testID="diag-gestures">{`gestures=${revision() > -1 ? JSON.stringify(store.effectiveMap()["gesture:pan"]) : ""}`}</Text>
        <Text testID="diag-mouse">{`mouse=${revision() > -1 ? JSON.stringify(store.mouseBindings()) : ""}`}</Text>

        <KeymapEditor
          open={editorOpen()}
          onOpenChange={({ open }) => editorOpen.set(open)}
          store={store}
          labelOf={(chord) => qtChordLabel(chord, keystrokeLabel)}
          fileDialogs={fileDialogs}
          onRecorderCapture={(next) => {
            capture = next;
          }}
          recorderHarness={
            <View class="flex-row flex-wrap gap-1">
              <Each of={[...FEEDS]} key={(feed) => feed.id}>
                {(feed) => (
                  <Text
                    testID={feed().id}
                    class="rounded-(--radius) border border-input px-2 py-0.5 text-xs text-foreground"
                    onPress={() => capture?.handle(feed().event)}
                  >
                    {feed().title}
                  </Text>
                )}
              </Each>
            </View>
          }
        />
      </View>
    </Window>
  );
}

mount(ShortcutsPreview);
