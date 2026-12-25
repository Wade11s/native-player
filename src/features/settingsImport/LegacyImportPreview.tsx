// The legacy import dialogs' headless test host (P2.9, issue #24).
//
// `LegacyImportDialogs.test.tsx` opens this screen with pure headless
// `nsh test`. It mounts the real prompt and the real dialog over the real
// controller and the in-memory port (`./memoryPort.ts`), so no legacy file is
// read, no `settings.json` is written and no native panel can appear.
//
// The three controllers are the three situations the dialogs must handle:
//
// - `fresh` — no `settings.json`, one legacy candidate, a plan with settings,
//   shortcuts (a mouse sequence, an unknown action, a stored-but-unbound
//   action) and a collision;
// - `existing` — `settings.json` already exists (no first-launch prompt, and a
//   manual import reports a backup);
// - `failing` — the file cannot be parsed (error state, nothing applied);
// - `partial` — the settings write succeeded and only the one-time record
//   failed, so the error step must say "imported, but…" (review L1).
//
// Diagnostic lines publish each controller's whole state, so a test can assert
// both what is on screen and what was recorded.

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { Button } from "../../ui";
import { createLegacyImportController } from "./controller";
import { LegacyImportDialog } from "./LegacyImportDialog";
import { LegacyImportPrompt } from "./LegacyImportPrompt";
import { createMemoryLegacyImportPort } from "./memoryPort";
import type { LegacyImportPlan } from "./types";

const CANDIDATE = {
  path: "/Users/preview/Library/Application Support/GridPlayer/settings.ini",
  kind: "ini" as const,
  origin: "macOS application support",
};

/** A plan shaped exactly like `LegacyImport.analyze`'s answer. */
const PLAN: LegacyImportPlan = {
  sourcePath: CANDIDATE.path,
  sourceKind: "ini",
  sourceOrigin: CANDIDATE.origin,
  parsedEntries: 14,
  migratedEntries: 13,
  settings: {
    "playlist/grid_rows": 2,
    "playlist/overlay_show": "always",
    "playlist/unsaved_changes": "ask",
    "video_defaults/rate": 1.5,
    "video_defaults/subtitle_font": "Helvetica",
    "player/language": "zh_CN",
  },
  settingsImported: 6,
  legacyKeymap: {
    // Bound actions: both modifiers move (Ctrl → ⌘, Meta → ⌃).
    "Play / Pause": ["Ctrl+Space", "Ctrl+S", "Click"],
    "Faster": ["Ctrl+U"],
    "Slower": ["Ctrl+D"],
    // A menu-only action: the override is stored, not bound yet.
    "View Mode Fill": ["Meta+Shift+F"],
    // Dropped, and counted: an unknown action, an all-cells name and a gesture.
    "Play [ALL]": ["Ctrl+Alt+P"],
    "gesture:pan": ["Middle-Drag"],
    // Refused by the one normalizer.
    "Zoom In": ["Ctrl+Hyper+Z"],
  },
  ignored: [
    {
      category: "streaming (yt-dlp/streamlink)",
      count: 2,
      keys: ["streaming/hls_via_streamlink", "streaming/ytdlp_update"],
    },
    { category: "network and proxy", count: 1, keys: ["network/proxy_mode"] },
  ],
  ignoredCount: 3,
  unmapped: [
    { key: "last_playlist", reason: "a GridPlayer playlist path" },
    { key: "playlist/unknown_future_key", reason: "no NativePlayer setting for this GridPlayer key" },
  ],
  skippedValues: [],
  warnings: ["the GridPlayer language `fr_FR` has no bundled translation; English is used"],
};

/** Every applied patch, as JSON lines. */
const applied = signal<string[]>([]);

/** How the preview's notices read in a test. */
const notices = signal<string[]>([]);

/** Every decision the two memory ports persisted, in order. */
const decisions = signal<string[]>([]);

function makeMemory(settingsExists: boolean, plans: Record<string, LegacyImportPlan>) {
  return createMemoryLegacyImportPort({
    candidates: [CANDIDATE],
    plans,
    settingsExists,
  });
}

const freshMemory = makeMemory(false, {
  [CANDIDATE.path]: PLAN,
  "/chosen/from/panel/settings.ini": { ...PLAN, sourcePath: "/chosen/from/panel/settings.ini", sourceOrigin: "chosen file" },
});

const existingMemory = makeMemory(true, { [CANDIDATE.path]: PLAN });

const failingMemory = makeMemory(true, {});

// The settings write succeeds, the one-time record does not: the only partial
// failure the store can have, and the one the error text must tell the truth
// about (review L1).
const partialMemory = createMemoryLegacyImportPort({
  candidates: [CANDIDATE],
  plans: { [CANDIDATE.path]: PLAN },
  settingsExists: true,
  applyError:
    "the settings were imported, but the one-time import record could not be saved: could not save /memory/nativeplayer/legacy-import.json: Input/output error",
  applyErrorApplied: true,
});

function deps(memory: ReturnType<typeof makeMemory>) {
  return {
    port: memory.port,
    dataDir: "/memory/nativeplayer",
    chooseFile: () => "/chosen/from/panel/settings.ini",
    applySettings: (patch: Record<string, unknown>, overrides: Record<string, string[]>) => {
      applied.set([...applied(), JSON.stringify({ patch, overrides })]);
    },
    onNotice: (kind: "info" | "error", message: string) => {
      notices.set([...notices(), `${kind}: ${message}`]);
    },
  };
}

/** Record `markOffered` calls on a memory port, so a test can read them. */
function recordDecisions(memory: ReturnType<typeof makeMemory>) {
  const original = memory.port.markOffered.bind(memory.port);
  memory.port.markOffered = (dataDir, decision, sourcePath) => {
    const marked = original(dataDir, decision, sourcePath);
    decisions.set([...decisions(), decision]);
    return marked;
  };
}

recordDecisions(freshMemory);
recordDecisions(existingMemory);

const fresh = createLegacyImportController(deps(freshMemory));
const existing = createLegacyImportController(deps(existingMemory));
const failing = createLegacyImportController(deps(failingMemory));
const partial = createLegacyImportController(deps(partialMemory));

function Diagnostics() {
  return (
    <View class="gap-1 rounded-(--radius) border border-border bg-card p-3">
      <Text class="text-xs" testID="diag-fresh">
        {`fresh=${JSON.stringify(fresh.state())}`}
      </Text>
      <Text class="text-xs" testID="diag-existing">
        {`existing=${JSON.stringify(existing.state())}`}
      </Text>
      <Text class="text-xs" testID="diag-failing">
        {`failing=${JSON.stringify(failing.state())}`}
      </Text>
      <Text class="text-xs" testID="diag-partial">
        {`partial=${JSON.stringify(partial.state())}`}
      </Text>
      <Text class="text-xs" testID="diag-applied">
        {`applied=${JSON.stringify(applied())}`}
      </Text>
      <Text class="text-xs" testID="diag-notices">
        {`notices=${JSON.stringify(notices())}`}
      </Text>
      <Text class="text-xs" testID="diag-decisions">
        {`decisions=${JSON.stringify(decisions())}`}
      </Text>
    </View>
  );
}

function Preview() {
  return (
    <Window id="legacy-import-preview" title="Legacy import preview" defaultSize={{ width: 980, height: 760 }}>
      <View class="flex-1 gap-3 bg-background p-6">
        <View class="flex-row flex-wrap gap-2">
          <Button variant="secondary" size="sm" onPress={() => fresh.start()} testID="preview-start">
            <Text>First launch: start</Text>
          </Button>
          <Button variant="secondary" size="sm" onPress={() => fresh.start()} testID="preview-start-again">
            <Text>Start again</Text>
          </Button>
          <Button variant="secondary" size="sm" onPress={() => existing.start()} testID="preview-start-existing">
            <Text>Start with existing settings</Text>
          </Button>
          <Button variant="secondary" size="sm" onPress={() => fresh.openManual()} testID="preview-manual">
            <Text>Manual import</Text>
          </Button>
          <Button variant="secondary" size="sm" onPress={() => existing.openManual()} testID="preview-manual-existing">
            <Text>Manual import with existing settings</Text>
          </Button>
          <Button variant="secondary" size="sm" onPress={() => failing.openManual()} testID="preview-manual-fail">
            <Text>Manual import that fails</Text>
          </Button>
          <Button variant="secondary" size="sm" onPress={() => partial.openManual()} testID="preview-manual-partial">
            <Text>Manual import whose flag write fails</Text>
          </Button>
          <Button variant="secondary" size="sm" onPress={() => fresh.chooseFile()} testID="preview-choose">
            <Text>Choose file</Text>
          </Button>
        </View>

        <Diagnostics />

        <LegacyImportPrompt controller={fresh} canChooseFile={true} />
        <LegacyImportPrompt controller={existing} canChooseFile={false} />
        <LegacyImportDialog controller={fresh} canChooseFile={true} />
        <LegacyImportDialog controller={existing} canChooseFile={true} />
        <LegacyImportDialog controller={failing} canChooseFile={true} />
        <LegacyImportDialog controller={partial} canChooseFile={true} />
      </View>
    </Window>
  );
}

mount(Preview);
