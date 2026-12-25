// The bookmarks feature's pure-headless test screen (P2.5, issue #20).
//
// The dialog, the seek bar's marks and the controller, over the **real** Rust
// `Bookmarks` module on a unique temporary data directory (never the user's),
// so a run proves the whole chain: a press writes `<dataDir>/bookmarks.json`,
// the next read comes back from Rust, and the rows on screen are the registry's.
//
// The chapters are this harness's own (the real `chapter-list` read needs a
// libmpv session and is proved by `cargo test --test bookmarks_real_session`);
// the port is the Rust one with only `readChapters` replaced, so everything else
// goes through the module.
//
// Diagnostics lines carry the state a test reads: the rows, where a jump went
// (`cell@ms/exact`), which file the manager opened, the last notice, and the
// data directory (so a test can clean up).

import { cleanup, mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { Button, Slider } from "../../ui";
import {
  bindBookmarkKeymap,
  createBookmarkController,
  createRustBookmarkFormat,
  createRustBookmarkPort,
  type BookmarkActionDef,
  type BookmarkStorePort,
  type Chapter,
  type CellFileState,
  type MarkPosition,
} from "./";
import { BookmarksDialog } from "./BookmarksDialog";
import { loopBand, markPositions } from "./markPositions";
import { SeekBarMarks } from "./SeekBarMarks";
import type { BookmarkRow, SeekMark } from "./types";

/** The files the preview's two cells play (they need not exist on disk: a
 * bookmark is a place in a name). */
const MOVIE = "/tmp/np-i20-preview/movie.mkv";
const OTHER = "/tmp/np-i20-preview/other.mkv";

const CELLS: CellFileState[] = [
  { cell: "cell-1", uri: MOVIE },
  { cell: "cell-2", uri: OTHER },
];

/** The duration every cell reports. */
const DURATION_MS = 100_000;

/** The loop's stretch, so a reachability rule has something to narrow. */
const LOOP_START_MS = 0;
const LOOP_END_MS = 80_000;

/** The chapters the harness answers for a session. */
const CHAPTERS: Chapter[] = [
  { startMs: 0, name: "Intro" },
  { startMs: 40_000, name: "Main" },
  { startMs: 80_000, name: "End" },
];

/** Where each cell is, changed by the toolbar and the slider. */
const positions = signal<Record<string, number>>({ "cell-1": 5_000, "cell-2": 0 });

/** Every jump the controller asked for: `cell@ms/exact`. */
const seeks = signal<string[]>([]);

/** Every file the manager opened and where: `uri@ms`. */
const opened = signal<string[]>([]);

/** The last thing the controller said. */
const notices = signal<string[]>([]);

/** The playlist's shared flag, as `persistShared` was told. */
const sharedWrites = signal<string[]>([]);

/** The bookmarks dialog. */
const dialogOpen = signal(false);

/** Whether the bar's ticks and the loop's band are drawn. */
const showMarks = signal(true);
const showLoopRange = signal(true);

/** The keymap the preview binds, so a test proves `player/keymap` assignment. */
const pressed = signal<string[]>([]);

/** A unique data directory per app run: the user's real one is never touched. */
const dataDir = `/tmp/np-i20-preview-${crypto.randomUUID()}`;

/** The real Rust port with only the chapter read replaced (see the header). */
const rustPort = createRustBookmarkPort();
const port: BookmarkStorePort = {
  ...rustPort,
  readChapters: () => ({
    chapters: CHAPTERS,
    index: null,
    mpvIndex: 0,
    durationMs: DURATION_MS,
  }),
};

const controller = createBookmarkController({
  port,
  format: createRustBookmarkFormat(),
  dataDir,
  cells: () => CELLS,
  playback: (cellId) => ({
    positionMs: positions()[cellId] ?? 0,
    durationMs: DURATION_MS,
    loopStartMs: LOOP_START_MS,
    loopEndMs: LOOP_END_MS,
  }),
  seek: {
    seekAbsolute: (cellId, positionMs, exact) =>
      seeks.set([...seeks(), `${cellId}@${positionMs}/${exact ? "exact" : "fast"}`]),
  },
  openFileAndSeek: (uri, timeMs) => opened.set([...opened(), `${uri}@${timeMs}`]),
  settings: { bookmarksShared: true, overlayLine: true, overlayMarks: false },
  persistShared: (shared) => sharedWrites.set([...sharedWrites(), String(shared)]),
  onSetLoopRange: (startMs, endMs) =>
    notices.set([...notices(), `loop@${startMs}-${endMs ?? "length"}`]),
  sessionFor: () => "session-1",
  notify: (message) => notices.set([...notices(), message]),
});

controller.attach();

/** The keymap the viewer assigned for this file (the shell reads
 * `player/keymap`; the preview fixes two so a press can be proved). */
const unbindKeymap = bindBookmarkKeymap(
  { hasVideo: true, hasBookmarks: true, hasChapters: true, isShared: true },
  (action: BookmarkActionDef) => {
    pressed.set([...pressed(), action.id]);
    if (action.id === "bookmarks.next") controller.nextBookmark("cell-1");
    if (action.id === "chapters.next") controller.nextChapter("cell-1");
  },
  { "bookmarks.next": ["n"], "chapters.next": ["shift+n"] },
);

cleanup(() => {
  unbindKeymap();
  controller.dispose();
});

/** The rows of the cell's file, as the dialog shows them. */
function rowsOfFile(): BookmarkRow[] {
  return controller.state().rows.filter((row) => row.fileKey.endsWith("movie.mkv"));
}

/** The bar's marks: the chapters, plus the file's bookmarks as ticks. */
function barMarks(): MarkPosition[] {
  const marks: SeekMark[] = CHAPTERS.map((chapter, index) => ({
    timeMs: chapter.startMs,
    label: chapter.name ?? `Chapter ${index + 1}`,
    kind: "CHAPTER" as const,
    endMs: null,
    color: null,
  }));

  for (const row of rowsOfFile()) {
    marks.push({
      timeMs: row.timeMs,
      label: row.label,
      kind: "BOOKMARK",
      endMs: null,
      color: row.color,
    });
  }

  return markPositions(marks, DURATION_MS);
}

/** A small toolbar button. */
function Probe(props: { id: string; label: string; onPress: () => void }) {
  return (
    <Button size="sm" testID={props.id} onPress={() => props.onPress()}>
      {props.label}
    </Button>
  );
}

/** The preview screen. */
export function BookmarksPreview() {
  const state = controller.state;

  return (
    <Window id="bookmarks-preview" title="Bookmarks preview" defaultSize={{ width: 1_000, height: 820 }}>
      <View class="flex-1 gap-3 bg-background p-4">
        <View class="flex-row flex-wrap gap-2">
          <Probe
            id="probe-open-manager"
            label="Manage bookmarks"
            onPress={() => dialogOpen.set(true)}
          />
          <Probe
            id="probe-add"
            label="Add at 10s"
            onPress={() => {
              positions.set({ ...positions(), "cell-1": 10_000 });
              controller.addBookmark("cell-1");
            }}
          />
          <Probe
            id="probe-rewind"
            label="Rewind to 5s"
            onPress={() => positions.set({ ...positions(), "cell-1": 5_000 })}
          />
          <Probe
            id="probe-add-again"
            label="Add again at 10.2s"
            onPress={() => {
              positions.set({ ...positions(), "cell-1": 10_200 });
              controller.addBookmark("cell-1");
            }}
          />
          <Probe
            id="probe-next-bookmark"
            label="Next bookmark"
            onPress={() => controller.nextBookmark("cell-1")}
          />
          <Probe
            id="probe-previous-bookmark"
            label="Previous bookmark"
            onPress={() => controller.previousBookmark("cell-1")}
          />
          <Probe
            id="probe-refresh-chapters"
            label="Read chapters"
            onPress={() => controller.refreshChapters("cell-1", "session-1")}
          />
          <Probe
            id="probe-next-chapter"
            label="Next chapter"
            onPress={() => controller.nextChapter("cell-1")}
          />
          <Probe
            id="probe-previous-chapter"
            label="Previous chapter"
            onPress={() => controller.previousChapter("cell-1")}
          />
          <Probe
            id="probe-loop-chapter"
            label="Loop chapter"
            onPress={() => controller.loopChapter("cell-1")}
          />
          <Probe
            id="probe-share"
            label="Share off"
            onPress={() => controller.requestShare(false)}
          />
          <Probe
            id="probe-toggle-marks"
            label="Toggle marks"
            onPress={() => showMarks.set(!showMarks())}
          />
          <Probe
            id="probe-toggle-band"
            label="Toggle band"
            onPress={() => showLoopRange.set(!showLoopRange())}
          />
          <Probe
            id="probe-add-closed"
            label="Seed a closed file"
            onPress={() => {
              const handle = controller.handle();
              if (handle === null) return;
              port.setBookmarks(handle, "/tmp/np-i20-preview/closed.mkv", null, [
                { timeMs: 5_000, name: "Closed", color: null },
              ]);
              controller.refresh();
            }}
          />
        </View>

        {/* The bar with the marks over it: the slider is dragged through the
            layer, which must never take the drag. */}
        <View class="relative w-full" testID="seek-track-row">
          <Slider
            value={positions()["cell-1"] ?? 0}
            min={0}
            max={DURATION_MS}
            step={100}
            accessibilityLabel="Seek"
            testID="seek-slider"
            onChange={({ value }) => {
              if (typeof value === "number") {
                positions.set({ ...positions(), "cell-1": Math.round(value) });
              }
            }}
          />
          <SeekBarMarks
            marks={barMarks()}
            band={loopBand(LOOP_START_MS, LOOP_END_MS, DURATION_MS)}
            showMarks={showMarks()}
            showLoopRange={showLoopRange()}
            showProgressLine={true}
            positionPercent={((positions()["cell-1"] ?? 0) / DURATION_MS) * 100}
            height={20}
          />
        </View>

        <Text testID="diag-position">{`position=${positions()["cell-1"] ?? 0}`}</Text>
        <Text testID="diag-seeks">{`seeks=${seeks().join("|")}`}</Text>
        <Text testID="diag-opened">{`opened=${opened().join("|")}`}</Text>
        <Text testID="diag-notices">{`notices=${notices().join("|")}`}</Text>
        <Text testID="diag-shared-writes">{`shared=${sharedWrites().join("|")}`}</Text>
        <Text testID="diag-pressed">{`pressed=${pressed().join("|")}`}</Text>
        <Text testID="diag-rows">{`rows=${JSON.stringify(
          state().rows.map((row) => `${row.fileName}:${row.timeMs}:${row.label}`),
        )}`}</Text>
        <Text testID="diag-shared">{`isShared=${state().isShared}`}</Text>
        <Text testID="diag-data-dir">{`dataDir=${dataDir}`}</Text>

        <BookmarksDialog
          open={dialogOpen()}
          onOpenChange={(open) => dialogOpen.set(open)}
          isShared={state().isShared}
          rows={state().rows}
          format={createRustBookmarkFormat()}
          warning={state().warning}
          undoLabel={state().undo === null ? null : "Bookmark removed"}
          onGoTo={(row) => controller.goTo(row)}
          onRename={(row, name) => controller.renameBookmark(row, name)}
          onDelete={(row) => controller.deleteBookmark(row)}
          onUndo={() => controller.undoDelete()}
          onShareRequest={(target) => controller.sharePrompt(target)}
          onShareApply={(target) => controller.requestShare(target)}
        />
      </View>
    </Window>
  );
}

mount(BookmarksPreview);
