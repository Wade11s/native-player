// The pending seek for a bookmark on a file no cell plays yet (P3.5, issue #29).
//
// Upstream `Open & Play Bookmark` on a closed file loads it and seeks once mpv
// says the file is loaded. Two things can go wrong in between, and both are
// the point of this module:
//
// - the viewer loads **another** file in that cell before the first one is
//   loaded (or right after): the seek must be cancelled, not applied to the
//   wrong file — "a quick second file load cancels stale seek" (Issue #29);
// - the same file is loaded twice, or a load fails: the seek must not linger
//   and fire on the next file that happens to load.
//
// So every load **start** bumps a per-cell generation counter and drops that
// cell's pending seek; a load event only applies a pending seek when both the
// generation and the file's key still match. Nothing here has a timer, a
// signal or an async call: it is a pure map of cells to counters a test drives
// line by line.

/** One seek waiting for its file to load. */
export interface PendingSeek {
  cellId: string;
  fileKey: string;
  timeMs: number;
  generation: number;
}

/** What a load event did. */
export type SeekDecision =
  | { kind: "seek"; timeMs: number; fileKey: string }
  | { kind: "ignored"; reason: "stale_generation" | "wrong_file" | "none_pending" };

/** A file key function (`fileKeyOf` in the app; a spy in a test). */
export type FileKeyOf = (uri: string) => string;

/**
 * The per-cell pending seeks.
 *
 * A caller does, for a bookmark on a file no cell plays:
 *
 * 1. `loadStarted(cellId)` — the load is starting; it bumps the generation and
 *    cancels anything the cell was waiting to seek;
 * 2. `expect(cellId, uri, timeMs)` — remember where to seek if that file loads;
 * 3. on the load event, `fileLoaded(cellId, uri)` — which answers what to do.
 *
 * A cell whose file the viewer replaced under it never sees a stale seek: the
 * replacement's own `loadStarted` already cancelled it.
 */
export class PendingSeekController {
  private readonly generations = new Map<string, number>();
  private readonly pending = new Map<string, PendingSeek>();

  constructor(private readonly fileKeyOf: FileKeyOf) {}

  /** A load is starting in a cell: bump its generation.
   *
   * The seek waiting there is **not** dropped here: a load event that arrives
   * for the file the viewer left behind is then still attributed (the
   * generation no longer matches), which is how a stale seek is ignored rather
   * than silently forgotten. `expect` replaces it when the new file's own
   * bookmark is known. */
  loadStarted(cellId: string): number {
    const generation = (this.generations.get(cellId) ?? 0) + 1;
    this.generations.set(cellId, generation);
    return generation;
  }

  /** The generation a cell is on (`0` before its first load). */
  generationOf(cellId: string): number {
    return this.generations.get(cellId) ?? 0;
  }

  /** Remember to seek `timeMs` when `uri` finishes loading in `cellId`. */
  expect(cellId: string, uri: string, timeMs: number): PendingSeek {
    if (!this.generations.has(cellId)) this.generations.set(cellId, 0);

    const pending: PendingSeek = {
      cellId,
      fileKey: this.fileKeyOf(uri),
      timeMs,
      generation: this.generationOf(cellId),
    };

    this.pending.set(cellId, pending);
    return pending;
  }

  /** What the cell has waiting, when anything does. */
  pendingFor(cellId: string): PendingSeek | null {
    return this.pending.get(cellId) ?? null;
  }

  /** A file finished loading in a cell: seek exactly if the seek is still the
   * one that load was for, otherwise ignore it. */
  fileLoaded(cellId: string, uri: string): SeekDecision {
    const pending = this.pending.get(cellId);

    if (pending === undefined) {
      return { kind: "ignored", reason: "none_pending" };
    }

    if (pending.generation !== this.generationOf(cellId)) {
      this.pending.delete(cellId);
      return { kind: "ignored", reason: "stale_generation" };
    }

    if (pending.fileKey !== this.fileKeyOf(uri)) {
      this.pending.delete(cellId);
      return { kind: "ignored", reason: "wrong_file" };
    }

    this.pending.delete(cellId);
    return { kind: "seek", timeMs: pending.timeMs, fileKey: pending.fileKey };
  }

  /** The load failed: nothing is waiting any more. */
  loadFailed(cellId: string): void {
    this.pending.delete(cellId);
  }

  /** Whether anything is waiting in any cell (a leak check for tests). */
  isEmpty(): boolean {
    return this.pending.size === 0;
  }
}
