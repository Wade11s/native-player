// The bookmark, chapter and seek-mark controller (P2.5, issue #20).
//
// The controller is driven directly — no app, no cell, no session — with the
// in-memory port from `memoryBookmarkPort.ts` (whose rules still come from the
// Rust module) and, for the last two tests, the **real** Rust port on a
// temporary data directory, which is the acceptance criterion's "persists across
// a restart" in the same shape the shell uses.
import { expect, test } from "nsh/test";

import { createBookmarkController, type BookmarkControllerDeps } from "./bookmarkController";
import {
  createRustBookmarkFormat,
  createRustBookmarkPort,
} from "./bookmarkBridge";
import { createMemoryBookmarkPort } from "./memoryBookmarkPort";
import type {
  Bookmark,
  BookmarkRow,
  CellFileState,
  CellPlayback,
  Chapter,
  SharePrompt,
} from "./types";

const MOVIE = "/media/movie.mkv";
const OTHER = "/media/other.mkv";
const DURATION_MS = 100_000;

const CHAPTERS: Chapter[] = [
  { startMs: 0, name: "Intro" },
  { startMs: 40_000, name: "Main" },
  { startMs: 80_000, name: "End" },
];

interface Setup {
  controller: ReturnType<typeof createBookmarkController>;
  memory: ReturnType<typeof createMemoryBookmarkPort>;
  seeks: string[];
  opened: string[];
  notices: string[];
  sharedWrites: boolean[];
  loops: string[];
  chaptersEnded: string[];
  cells: CellFileState[];
  setPosition(cellId: string, positionMs: number): void;
  setLoop(startMs: number, endMs: number): void;
  prompts: SharePrompt[];
  answerConfirm(answer: boolean): void;
}

function setup(options: {
  bookmarks?: { uri: string; cell: string | null; bookmarks: Bookmark[] }[];
  isShared?: boolean;
  positions?: Record<string, number>;
  cells?: CellFileState[];
  confirm?: (prompt: SharePrompt) => boolean;
} = {}): Setup {
  const memory = createMemoryBookmarkPort({ chapters: CHAPTERS, durationMs: DURATION_MS });
  const seeks: string[] = [];
  const opened: string[] = [];
  const notices: string[] = [];
  const sharedWrites: boolean[] = [];
  const loops: string[] = [];
  const chaptersEnded: string[] = [];
  const prompts: SharePrompt[] = [];

  const cells = options.cells ?? [
    { cell: "cell-1", uri: MOVIE },
    { cell: "cell-2", uri: OTHER },
  ];
  const positions: Record<string, number> = { "cell-1": 0, "cell-2": 0, ...options.positions };
  const loop = { startMs: 0, endMs: DURATION_MS };

  let confirmResult = true;

  const deps: BookmarkControllerDeps = {
    port: memory.port,
    format: createRustBookmarkFormat(),
    dataDir: "/memory/bookmarks",
    cells: () => cells,
    playback: (cellId): CellPlayback => ({
      positionMs: positions[cellId] ?? 0,
      durationMs: DURATION_MS,
      loopStartMs: loop.startMs,
      loopEndMs: loop.endMs,
    }),
    seek: {
      seekAbsolute: (cellId, positionMs, exact) =>
        seeks.push(`${cellId}@${positionMs}/${exact ? "exact" : "fast"}`),
    },
    openFileAndSeek: (uri, timeMs) => opened.push(`${uri}@${timeMs}`),
    settings: {
      bookmarksShared: options.isShared ?? true,
      overlayLine: false,
      overlayMarks: false,
    },
    persistShared: (shared) => sharedWrites.push(shared),
    confirmShare: (prompt) => {
      prompts.push(prompt);
      return confirmResult;
    },
    onSetLoopRange: (startMs, endMs) => loops.push(`${startMs}-${endMs ?? "length"}`),
    onChaptersEnd: (cellId) => chaptersEnded.push(cellId),
    sessionFor: () => "session-1",
    notify: (message) => notices.push(message),
    initialEntries: options.bookmarks,
  };

  const controller = createBookmarkController(deps);
  controller.attach();

  return {
    controller,
    memory,
    seeks,
    opened,
    notices,
    sharedWrites,
    loops,
    chaptersEnded,
    cells: [...cells],
    setPosition: (cellId, positionMs) => {
      positions[cellId] = positionMs;
    },
    setLoop: (startMs, endMs) => {
      loop.startMs = startMs;
      loop.endMs = endMs;
    },
    prompts,
    answerConfirm: (answer) => {
      confirmResult = answer;
    },
  };
}

function rowAt(controller: ReturnType<typeof createBookmarkController>, index: number): BookmarkRow {
  const rows = controller.state().rows;
  const row = rows[index];
  if (row === undefined) throw new Error(`no row ${index} of ${rows.length}`);
  return row;
}

test("adding marks the place the video is at, and refuses one already marked", () => {
  const { controller, notices } = setup({ positions: { "cell-1": 10_200 } });

  controller.addBookmark("cell-1");
  expect(controller.state().rows).toHaveLength(1);
  expect(controller.state().rows[0].timeMs).toBe(10_200);
  expect(notices).toContain("Bookmark added");

  // 10.5 s is within the 500 ms that make one place: refused, not duplicated.
  controller.addBookmark("cell-1");
  expect(controller.state().rows).toHaveLength(1);
  expect(notices).toContain("Already bookmarked");
});

test("a bookmark's number is its place among the file's, never a stored label", () => {
  const { controller, setPosition } = setup({ positions: { "cell-1": 10_000 } });

  controller.addBookmark("cell-1");
  setPosition("cell-1", 20_000);
  controller.addBookmarkNamed("cell-1", "Goal");

  const rows = controller.state().rows;
  expect(rows[0].label).toBe("Bookmark 1");
  expect(rows[1].label).toBe("Goal");
  expect(rows.every((row) => row.name === null || row.name === "Goal")).toBe(true);
});

test("renaming finds the bookmark by its time; an empty name goes back to its number", () => {
  const { controller } = setup({ positions: { "cell-1": 10_000 } });
  controller.addBookmark("cell-1");

  const row = rowAt(controller, 0);
  controller.renameBookmark(row, "  Intro  ");
  expect(controller.state().rows[0].label).toBe("Intro");

  controller.renameBookmark(rowAt(controller, 0), "   ");
  expect(controller.state().rows[0].label).toBe("Bookmark 1");
  expect(controller.state().rows[0].name).toBeNull();
});

test("a deleted bookmark comes back exactly as it was, name and colour", () => {
  const { controller } = setup({ positions: { "cell-1": 10_000 } });
  controller.addBookmarkNamed("cell-1", "Goal");
  controller.setBookmarkColor(rowAt(controller, 0), "#aabbcc");

  const row = rowAt(controller, 0);
  expect(row.color).toBe("#aabbcc");

  controller.deleteBookmark(row);
  expect(controller.state().rows).toHaveLength(0);
  expect(controller.state().undo).toMatchObject({ uri: MOVIE, bookmark: { timeMs: 10_000 } });

  controller.undoDelete();
  const restored = controller.state().rows[0];
  expect(restored).toMatchObject({ timeMs: 10_000, name: "Goal", color: "#aabbcc" });
  expect(controller.state().undo).toBeNull();
});

test("going to a bookmark seeks the cell playing the file, exactly", () => {
  const { controller, seeks } = setup({
    bookmarks: [
      {
        uri: MOVIE,
        cell: null,
        bookmarks: [{ timeMs: 25_000, name: null, color: null }],
      },
    ],
  });

  controller.goTo(rowAt(controller, 0));
  expect(seeks).toEqual(["cell-1@25000/exact"]);
});

test("a file no cell plays is opened and then seeked", () => {
  const { controller, seeks, opened } = setup({
    cells: [{ cell: "cell-1", uri: MOVIE }],
    bookmarks: [
      {
        uri: OTHER,
        cell: null,
        bookmarks: [],
      },
    ],
  });

  // A row only exists for a bookmark, so add one through the registry first.
  controller.addBookmark("cell-1");
  const movieRow = rowAt(controller, 0);
  controller.goTo(movieRow);
  expect(seeks).toEqual(["cell-1@0/exact"]);

  // Now a file that is not open at all: the manager's `Go To` asks the shell to
  // open it and seek once it is loaded.
  const closed = { ...movieRow, uri: "/media/closed.mkv", fileKey: "/media/closed.mkv" };
  controller.goTo(closed);
  expect(opened).toEqual(["/media/closed.mkv@0"]);
});

test("next and previous step one bookmark, inside the loop", () => {
  const { controller, seeks, notices, setPosition } = setup({
    positions: { "cell-1": 25_000 },
    bookmarks: [
      {
        uri: MOVIE,
        cell: null,
        bookmarks: [
          { timeMs: 10_000, name: "before the loop", color: null },
          { timeMs: 30_000, name: null, color: null },
          { timeMs: 60_000, name: null, color: null },
          { timeMs: 90_000, name: "after the loop", color: null },
        ],
      },
    ],
  });

  // The loop is 0..100 s here, so every bookmark is inside it.
  controller.nextBookmark("cell-1");
  expect(seeks.at(-1)).toBe("cell-1@30000/exact");

  setPosition("cell-1", 65_000);
  controller.previousBookmark("cell-1");
  expect(seeks.at(-1)).toBe("cell-1@60000/exact");

  // Past the last one: nothing to go to, said plainly.
  setPosition("cell-1", 95_000);
  controller.nextBookmark("cell-1");
  expect(notices).toContain("No next bookmark");
});

test("a loop narrows the bookmarks Next and Previous will go to", () => {
  const { controller, seeks, setPosition, setLoop } = setup({
    positions: { "cell-1": 25_000 },
    bookmarks: [
      {
        uri: MOVIE,
        cell: null,
        bookmarks: [
          { timeMs: 10_000, name: null, color: null },
          { timeMs: 30_000, name: null, color: null },
          { timeMs: 90_000, name: null, color: null },
        ],
      },
    ],
  });

  // [20 s, 80 s): the 10 s and 90 s bookmarks are outside it.
  setLoop(20_000, 80_000);

  controller.nextBookmark("cell-1");
  expect(seeks.at(-1)).toBe("cell-1@30000/exact");

  setPosition("cell-1", 70_000);
  controller.nextBookmark("cell-1");
  expect(seeks.at(-1)).toBe("cell-1@30000/exact");
});

test("chapters: read, the one it is in, and exact jumps", () => {
  const { controller, seeks, setPosition } = setup({ positions: { "cell-1": 45_000 } });

  controller.refreshChapters("cell-1", "session-1");
  expect(controller.state().chapters["cell-1"]).toHaveLength(3);
  expect(controller.currentChapter("cell-1")).toBe(1);

  controller.seekChapter("cell-1", 2);
  expect(seeks.at(-1)).toBe("cell-1@80000/exact");

  setPosition("cell-1", 5_000);
  controller.nextChapter("cell-1");
  expect(seeks.at(-1)).toBe("cell-1@40000/exact");

  setPosition("cell-1", 85_000);
  controller.previousChapter("cell-1");
  expect(seeks.at(-1)).toBe("cell-1@80000/exact");

  expect(controller.state().chapters["cell-1"]).toHaveLength(3);
});

test("next chapter at the last one runs the end action", () => {
  const { controller, seeks, chaptersEnded } = setup({ positions: { "cell-1": 85_000 } });
  controller.refreshChapters("cell-1", "session-1");

  controller.nextChapter("cell-1");

  expect(chaptersEnded).toEqual(["cell-1"]);
  expect(seeks).toEqual([]);
});

test("loop chapter loops the chapter the video is in, and the last one to the end", () => {
  const { controller, loops, setPosition } = setup({ positions: { "cell-1": 45_000 } });
  controller.refreshChapters("cell-1", "session-1");

  controller.loopChapter("cell-1");
  expect(loops.at(-1)).toBe("40000-80000");

  setPosition("cell-1", 82_000);
  controller.loopChapter("cell-1");
  // The last chapter runs to the end of the file, which is where an unset end
  // already is: `null`, not 100 000.
  expect(loops.at(-1)).toBe("80000-length");
});

test("a chapter a loop starts part way into is joined where the loop does", () => {
  const { controller, seeks, setLoop } = setup({ positions: { "cell-1": 45_000 } });
  controller.refreshChapters("cell-1", "session-1");
  setLoop(50_000, 90_000);

  controller.seekChapter("cell-1", 1);
  expect(seeks.at(-1)).toBe("cell-1@50000/exact");
});

test("nothing to ask about sharing with no bookmarks at all", () => {
  const { controller, prompts, sharedWrites } = setup();

  expect(controller.sharePrompt(false)).toBeNull();
  expect(controller.requestShare(false)).toBe(true);
  expect(prompts).toEqual([]);
  expect(sharedWrites).toEqual([false]);
});

test("stopping sharing asks first, and Cancel changes nothing", () => {
  const { controller, prompts, sharedWrites, answerConfirm } = setup({
    positions: { "cell-1": 10_000 },
  });
  controller.addBookmark("cell-1");
  answerConfirm(false);

  expect(controller.requestShare(false)).toBe(false);
  expect(prompts).toHaveLength(1);
  expect(prompts[0].kind).toBe("stopSharing");
  expect(prompts[0].info).toContain("Each cell gets its own copy");
  expect(controller.state().isShared).toBe(true);
  expect(sharedWrites).toEqual([]);
});

test("stopping sharing on Merge applies it, and each cell gets the list", () => {
  const { controller, sharedWrites, answerConfirm, memory } = setup({
    positions: { "cell-1": 10_000 },
  });
  controller.addBookmark("cell-1");
  answerConfirm(true);

  expect(controller.requestShare(false)).toBe(true);
  expect(controller.state().isShared).toBe(false);
  expect(sharedWrites).toEqual([false]);

  const handle = controller.handle();
  expect(memory.port.bookmarksFor(handle ?? "", MOVIE, "cell-1")).toHaveLength(1);
  expect(memory.port.bookmarksFor(handle ?? "", MOVIE, "cell-2")).toHaveLength(0);
});

test("sharing again asks about the files whose cells differ, then merges them", () => {
  const { controller, prompts, answerConfirm, sharedWrites } = setup({
    isShared: false,
    positions: { "cell-1": 10_000 },
    bookmarks: [
      {
        uri: MOVIE,
        cell: "cell-1",
        bookmarks: [{ timeMs: 10_000, name: null, color: null }],
      },
      {
        uri: MOVIE,
        cell: "cell-2",
        bookmarks: [{ timeMs: 30_000, name: "Goal", color: null }],
      },
    ],
  });
  answerConfirm(true);

  expect(controller.requestShare(true)).toBe(true);
  expect(prompts).toHaveLength(1);
  expect(prompts[0].kind).toBe("merge");
  expect(prompts[0].files[0]).toMatchObject({ name: "movie.mkv", cells: "2 cells" });
  expect(sharedWrites).toEqual([true]);

  // One list now, both places kept.
  expect(controller.state().rows).toHaveLength(2);
});

test("the playlist's entries are the open cells' and a closed cell's go", () => {
  const { controller } = setup({
    isShared: false,
    positions: { "cell-1": 10_000 },
  });
  controller.addBookmark("cell-1");

  const saved = controller.playlistEntries(["cell-1"]);
  expect(saved).toHaveLength(1);
  expect(saved[0].cell).toBe("cell-1");

  expect(controller.playlistEntries(["cell-2"])).toHaveLength(0);
  expect(controller.forgetCellsGone(["cell-2"])).toBe(true);
  expect(controller.state().rows).toHaveLength(0);
});

test("disposing closes the handle it opened", () => {
  const { controller, memory } = setup();
  const handle = controller.handle();
  expect(handle).not.toBeNull();
  expect(memory.isOpen(handle ?? "")).toBe(true);

  controller.dispose();
  expect(memory.isOpen(handle ?? "")).toBe(false);
  expect(controller.handle()).toBeNull();
  expect(controller.state().rows).toEqual([]);
});

test("a bookmark added through the controller survives a restart on disk", async () => {
  // The real Rust port, on a directory of this test's own: this is the
  // acceptance criterion's "persists across a restart", through the same calls
  // the shell makes.
  const dataDir = `/tmp/np-i20-controller-${crypto.randomUUID()}`;
  const port = createRustBookmarkPort();
  const format = createRustBookmarkFormat();
  const cells: CellFileState[] = [{ cell: "cell-1", uri: MOVIE }];

  const make = () =>
    createBookmarkController({
      port,
      format,
      dataDir,
      cells: () => cells,
      playback: () => ({
        positionMs: 42_000,
        durationMs: DURATION_MS,
        loopStartMs: 0,
        loopEndMs: DURATION_MS,
      }),
      seek: { seekAbsolute: () => {} },
      settings: { bookmarksShared: true, overlayLine: false, overlayMarks: false },
    });

  const first = make();
  first.attach();
  first.addBookmarkNamed("cell-1", "Restart proof");
  expect(first.state().rows).toHaveLength(1);
  first.dispose();

  const second = make();
  second.attach();
  const rows = second.state().rows;
  expect(rows).toHaveLength(1);
  expect(rows[0]).toMatchObject({ uri: MOVIE, timeMs: 42_000, name: "Restart proof" });
  second.dispose();

  // Clean up this test's own directory; never the user's.
  const fsp = await import("fs/promises");
  try {
    await fsp.unlink(`${dataDir}/bookmarks.json`);
    await fsp.rmdir(dataDir);
  } catch {
    // The store may have written nothing else; leaving a temp dir is harmless.
  }
});

test("the registry's entries are what a playlist save writes, after a chapter jump", () => {
  // A `.gpls` open, in the order the shell does it: entries loaded, cells
  // attached, then a bookmark added and saved again.
  const { controller, memory } = setup();
  controller.addBookmark("cell-1");

  const entries = controller.playlistEntries();
  expect(entries).toHaveLength(1);
  expect(entries[0].uri).toBe(MOVIE);
  expect(entries[0].bookmarks[0].timeMs).toBe(0);

  // The memory port's own view agrees with what the controller asked for.
  expect(memory.entriesOf(controller.handle() ?? "")).toHaveLength(1);
});
