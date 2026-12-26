// The bookmark library manager's pure-headless test screen (P3.5, issue #29).
//
// The real dialog over P2.5's **real Rust** bookmark store on a temporary data
// directory of its own, plus the pure rules the manager adds. A press writes
// `<dataDir>/bookmarks.json` through the store, `restart` closes and re-opens
// that same directory (what the persistence criterion means), and the rows on
// screen are the store's own.
//
// The delete confirmation is the app's **real** `showAlert`, answered by
// `app.onDialog` in the test — so both branches (Cancel and confirm) are the
// real code path, and nothing here draws a native panel of its own.

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { Button, showAlert } from "../../../ui";
import {
  createRustBookmarkFormat,
  createRustBookmarkPort,
  type Bookmark,
  type BookmarkRow,
} from "../../bookmarks";
import { BookmarkLibraryDialog } from "../BookmarkLibraryDialog";
import { backupText, fileKeyOf, parseBackup, type ScopeContext } from "../libraryRows";
import { PendingSeekController } from "../pendingSeek";

/** The files the preview's store holds bookmarks for. */
const MOVIE = "/tmp/np-i29-preview/movie.mkv";
const OTHER = "/tmp/np-i29-preview/other.mkv";
const CLOSED = "/tmp/np-i29-preview/closed.mkv";
const PLUMBING = "/tmp/np-i29-preview/plumbing.mkv";

const OPEN_CELLS: ScopeContext["openCells"] = [
  { cell: "cell-1", uri: MOVIE },
  { cell: "cell-2", uri: OTHER },
];

const PLAYING = "/tmp/np-i29-preview/playing.mkv";

const port = createRustBookmarkPort();
const format = createRustBookmarkFormat();

const dataDir = `/tmp/np-i29-preview-${crypto.randomUUID()}`;
const ROOT = "/tmp/np-i29-preview";

/** Do one store operation on a handle of its own, closed straight after.
 *
 * The preview holds no handle between calls, so a run leaves none open and the
 * diagnostics' `handle-count` is a leak check that stays at zero. Every read
 * goes to `<dataDir>/bookmarks.json`, which is what makes the restart probe
 * mean what it says. */
function withStore<T>(operation: (handle: string) => T): T {
  const storeHandle = port.create(dataDir);

  try {
    return operation(storeHandle);
  } finally {
    port.destroy(storeHandle);
  }
}

/** Where each cell is playing, and what was opened where. */
const opened = signal<string[]>([]);
const seeks = signal<string[]>([]);
const notices = signal<string[]>([]);
const backup = signal("");
const importSummary = signal("");

/** The pending-seek guard, exactly the one `Open & Play Bookmark` uses. */
const pending = new PendingSeekController(fileKeyOf);

/** A bookmark's label, upstream's `Bookmark N` for one without a name. */
function labelOf(bookmark: Bookmark, index: number): string {
  return bookmark.name ?? `Bookmark ${index + 1}`;
}

/** Every row the library file holds, as the manager shows them.
 *
 * Read from the **store** (`snapshot.library`), not the session registry: that
 * is what a restart re-reads from `<dataDir>/bookmarks.json`. */
function rowsOf(): BookmarkRow[] {
  const snapshot = withStore((storeHandle) => port.snapshot(storeHandle));

  return snapshot.library.flatMap((file) =>
    file.bookmarks.map((bookmark, index) => ({
      id: `${file.fileKey}:${bookmark.timeMs}`,
      uri: file.uri,
      fileKey: file.fileKey,
      fileName: file.fileName,
      cell: null,
      timeMs: bookmark.timeMs,
      name: bookmark.name,
      label: labelOf(bookmark, index),
      color: bookmark.color,
    })),
  );
}

const rows = signal<BookmarkRow[]>([]);
const dialogOpen = signal(false);

function refresh(): void {
  rows.set(rowsOf());
}

function seed(): void {
  withStore((storeHandle) => {
    port.setBookmarks(storeHandle, MOVIE, null, [
      { timeMs: 10_000, name: "Intro", color: "#ff0000" },
      { timeMs: 75_000, name: null, color: null },
    ]);
    port.setBookmarks(storeHandle, OTHER, null, [{ timeMs: 5_000, name: "Later", color: null }]);
    port.setBookmarks(storeHandle, CLOSED, null, [{ timeMs: 42_000, name: "Unopened", color: "#00ff00" }]);
    port.setBookmarks(storeHandle, PLUMBING, null, [
      { timeMs: 1_000, name: "Pipes", color: null },
      { timeMs: 2_000, name: "More pipes", color: null },
    ]);
  });

  refresh();
}

seed();

const context = (): ScopeContext => ({
  currentUri: MOVIE,
  openCells: OPEN_CELLS,
  playlistUris: [MOVIE, PLUMBING],
});

/** The confirmation, in the app's real alert (answered by `app.onDialog`). */
async function confirmDelete(request: {
  title: string;
  description: string;
  confirm: string;
  destructive: boolean;
  cancel: string;
}): Promise<boolean> {
  const outcome = await showAlert({
    title: request.title,
    description: request.description,
    confirm: request.confirm,
    destructive: request.destructive,
    cancel: request.cancel,
  });

  return outcome.confirmed === true;
}

/** `Open & Play Bookmark`: a seek in the cell that plays it, or a load and a
 * pending seek for one that does not. */
function goTo(row: BookmarkRow): void {
  const openCell = OPEN_CELLS.find((cell) => fileKeyOf(cell.uri) === row.fileKey);

  opened.set([...opened(), `${row.fileKey}@${row.timeMs}${openCell === undefined ? "/open" : "/seek"}`]);

  if (openCell !== undefined) {
    seeks.set([...seeks(), `${openCell.cell}@${row.timeMs}/exact`]);
    return;
  }

  const cell = "cell-1";
  pending.loadStarted(cell);
  pending.expect(cell, row.uri, row.timeMs);
}

/** The file's load event: the seek applies only if it is still the one. */
function fileLoaded(uri: string): void {
  const decision = pending.fileLoaded("cell-1", uri);

  if (decision.kind === "seek") {
    seeks.set([...seeks(), `cell-1@${decision.timeMs}/exact`]);
  } else {
    seeks.set([...seeks(), `ignored:${decision.reason}@${uri}`]);
  }
}

function bookmarksOf(uri: string): Bookmark[] {
  return withStore((storeHandle) => port.libraryFor(storeHandle, uri));
}

function removeRows(rowsToRemove: readonly BookmarkRow[]): void {
  withStore((storeHandle) => {
    for (const row of rowsToRemove) {
      const kept = bookmarksOf(row.uri).filter((bookmark) => bookmark.timeMs !== row.timeMs);

      if (kept.length === 0) {
        port.clearFile(storeHandle, row.uri, null);
      } else {
        port.setBookmarks(storeHandle, row.uri, null, kept);
      }
    }
  });

  refresh();
  notices.set([...notices(), `deleted:${rowsToRemove.length}`]);
}

/** A backup the import reads: two files, one broken bookmark, one bad colour. */
const IMPORT_TEXT = JSON.stringify([
  {
    uri: PLAYING,
    cell: null,
    bookmarks: [
      { time_ms: 3_000, name: "Imported", color: "#0000FF" },
      { time_ms: -1, name: "Broken", color: null },
    ],
  },
  { uri: MOVIE, cell: null, bookmarks: [{ time_ms: 20_000, name: "Added", color: "nonsense" }] },
]);

async function importBackup(): Promise<void> {
  const parsed = parseBackup(IMPORT_TEXT);

  if (!parsed.ok) {
    importSummary.set(`error:${parsed.error}`);
    return;
  }

  withStore((storeHandle) => {
    for (const entry of parsed.entries) {
      port.setBookmarks(
        storeHandle,
        entry.uri,
        entry.cell,
        entry.bookmarks.map((bookmark) => ({
          timeMs: bookmark.time_ms,
          name: bookmark.name,
          color: bookmark.color,
        })),
      );
    }
  });

  refresh();
  importSummary.set(
    `ok:files=${parsed.entries.length},dropped=${parsed.droppedBookmarks},rejected=${parsed.rejectedFiles}`,
  );
}

/** The store opened again on the same directory: what a restart sees. */
function restart(): void {
  const reopened = port.create(dataDir);
  port.destroy(reopened);
  refresh();
  notices.set([...notices(), `restarted:${port.count()}`]);
}

function Probe(props: { id: string; label: string; onPress: () => void }) {
  return (
    <Button size="sm" testID={props.id} onPress={() => props.onPress()}>
      {props.label}
    </Button>
  );
}

/** A diagnostic line's value. */
function Line(props: { name: string; value: string }) {
  return <Text class="text-xs text-muted-foreground">{`${props.name}=${props.value}`}</Text>;
}

/** The preview screen. */
export function BookmarkLibraryPreview() {
  // No handle is held between operations (see `withStore`), so there is
  // nothing to close when this screen goes and `handle-count` stays at zero.
  return (
    <Window id="bookmark-library-preview" title="Bookmark library preview" defaultSize={{ width: 1_100, height: 860 }}>
      <View class="flex-1 gap-3 bg-background p-4">
        <View class="flex-row flex-wrap gap-2">
          <Probe id="probe-open" label="Open manager" onPress={() => dialogOpen.set(true)} />
          <Probe id="probe-restart" label="Restart" onPress={() => restart()} />
          <Probe id="probe-import" label="Import backup" onPress={() => void importBackup()} />
          <Probe id="probe-load-closed" label="Load closed file" onPress={() => fileLoaded(CLOSED)} />
          <Probe
            id="probe-stale-cancel"
            label="Stale load after another file"
            onPress={() => {
              // Its own guard, so the module-level pending seek above is left
              // alone: open A's bookmark, then the viewer picks another file,
              // then A's late load event arrives.
              const guard = new PendingSeekController(fileKeyOf);
              guard.loadStarted("cell-1");
              guard.expect("cell-1", CLOSED, 42_000);
              guard.loadStarted("cell-1");
              const decision = guard.fileLoaded("cell-1", CLOSED);
              seeks.set([
                ...seeks(),
                decision.kind === "seek" ? `stale:seek@${decision.timeMs}` : `stale:${decision.reason}`,
              ]);
            }}
          />
          <Probe id="probe-export-all" label="Export all" onPress={() => backup.set(backupText(rows()))} />
        </View>

        <Line
          name="rows"
          value={JSON.stringify(rows().map((row) => `${row.fileName}:${row.timeMs}:${row.label}`))}
        />
        <Line name="opened" value={JSON.stringify(opened())} />
        <Line name="seeks" value={JSON.stringify(seeks())} />
        <Line name="notices" value={JSON.stringify(notices())} />
        <Line name="import-summary" value={importSummary()} />
        <Line name="backup" value={backup().replace(/\n/g, "⏎")} />
        <Line name="handle-count" value={String(port.count())} />

        <BookmarkLibraryDialog
          open={dialogOpen()}
          onOpenChange={(open) => dialogOpen.set(open)}
          rows={() => rows()}
          context={() => context()}
          timeLabel={(timeMs) => format.msTimeTxt(timeMs, null, true, 3)}
          onGoTo={(row) => goTo(row)}
          onRename={(row, name) => {
            withStore((storeHandle) => {
              const renamed = bookmarksOf(row.uri).map((bookmark) =>
                bookmark.timeMs === row.timeMs ? { ...bookmark, name } : bookmark,
              );
              port.setBookmarks(storeHandle, row.uri, null, renamed);
            });
            refresh();
          }}
          onDelete={(rowsToRemove) => removeRows(rowsToRemove)}
          confirmDelete={(request) => confirmDelete(request)}
          onExport={(rowsInScope) => backup.set(backupText(rowsInScope))}
          onImport={() => void importBackup()}
        />

        <Text class="text-xs text-muted-foreground">{`dataDir=${dataDir} root=${ROOT}`}</Text>
      </View>
    </Window>
  );
}

mount(BookmarkLibraryPreview);
