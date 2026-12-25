// Reopen Closed Video: the closes kept for the menu and the shortcut (P3.3,
// issue #27).
//
// A faithful port of upstream `gridplayer/player/managers/closed_videos.py`
// (commit `0d395209…`): `KEPT_CLOSES = 10`, closes remembered as one group,
// the group put back together where it was, no room → a warning and the close
// stays, a media list a save let go of is kept again, and the same menu titles
// (`_menu_title`) with `&` doubled and a `timed_title` where a shortcut would
// go (`gridplayer/utils/time_txt.py`).
//
// Pure: the grid's free capacity, the video list registry and "put these back"
// are injected, so no test opens a player, a grid or a list. Upstream keeps
// the closes in memory per session; `toJSON`/`fromJSON` are this app's own
// addition so the shell may persist them with the playlist if it wants to,
// and they are documented as an addition in ADR `0019`.

import type { MenuItem } from "nsh/desktop";

/** How many closes Reopen Closed Video can take back. */
export const KEPT_CLOSES = 10;

/** The warning shown when the grid has no room for a close. */
export const NO_ROOM_WARNING = "No room to reopen. Make the grid bigger.";

/** A video as it was closed: the plain, serializable fields a `.gpls` keeps. */
export interface ClosedVideoParams {
  /** Its id (upstream `Video.id`), kept so a play override still matches. */
  id: string;
  /** The absolute local path (or a URL, kept but never played). */
  uri: string;
  /** The cell's title, when it was renamed. */
  title: string;
  /** The file's own name, the title's fallback. */
  uriName: string;
  /** Where it was, in milliseconds (`current_position`). */
  currentPosition: number;
  /** The media list it played from (`list_id`). */
  listId: string;
  /** A cell still waiting for its list to be read is not kept. */
  readAsList?: boolean;
  /** Everything else the entry keeps (`rate`, `volume`, …). */
  [field: string]: unknown;
}

/** A media list, as the registry hands one back. */
export interface MediaListSnapshot {
  id: string;
  [field: string]: unknown;
}

/** One video about to close, as the shell hands it over. */
export interface ClosedVideoCandidate {
  /** Its parameters, or `null` when the cell never got any. */
  video: ClosedVideoParams | null;
  /** The cell's video id (`grid_place_of` resolves where it was). */
  videoId: string;
}

/** One video as it was closed (upstream `ClosedVideo`). */
export interface ClosedVideoEntry {
  video: ClosedVideoParams;
  /** The list it played from, `null` when it had none. */
  mediaList: MediaListSnapshot | null;
  /** Where it was in the grid (upstream `GridCell | TilePlace | int | null`). */
  place: unknown;
}

/** One menu item for a close (the Recently Closed menu). */
export interface ClosedVideoMenuItem {
  /** The row's text (upstream `title`, with its `&` doubling and time). */
  title: string;
  /** Upstream's `"empty"` icon id: a close has no icon of its own. */
  icon: "empty";
  /** What choosing it does (upstream's `func` tuple, as a typed pair). */
  action: "reopen_closed_video";
  /** Which close, `0` being the last one. */
  index: number;
  /** The same pair in `MenuItem`'s `onSelect` args for the shell's menu. */
  menuItem: MenuItem;
}

/** The lists a close's media list may be re-added to. */
export interface ClosedVideoListsPort {
  get(listId: string): MediaListSnapshot | null | undefined;
  add(list: MediaListSnapshot): { id: string };
}

/** What the store needs from the shell. */
export interface ClosedVideosDeps {
  /** The media list registry (`ctx.lists`). */
  lists: ClosedVideoListsPort;
  /** The grid's free capacity in cells, `null` when unbounded. */
  gridFreeCapacity(): number | null;
  /** Put the videos back, in the close's own order and places. */
  putBackVideos(videos: ClosedVideoParams[], places: unknown[]): void;
  /** Where a cell's video was (`grid_place_of`). */
  gridPlaceOf?(videoId: string): unknown;
  /** One close was remembered, reopened or forgotten. */
  onChanged?(): void;
  /** A close could not be reopened (the grid is too small). */
  onWarning?(message: string): void;
  /** The render-time translation (identity until P3.4). */
  translate?: (source: string) => string;
}

/** Why a reopen did nothing. */
export type ReopenFailure = "outOfRange" | "noRoom";

/** A reopen's answer. */
export interface ReopenResult {
  ok: boolean;
  reason?: ReopenFailure;
  /** The warning to show (`noRoom` only). */
  warning?: string;
  /** How many videos came back. */
  count?: number;
}

/** The closed videos a menu and the shortcut read. */
export interface ClosedVideosStore {
  /** Remembers videos about to close as **one** close. */
  remember(candidates: readonly ClosedVideoCandidate[]): void;
  /** Forgets every close (the playlist closed). */
  forget(): void;
  /** Reopens a close: `0` is the last one. */
  reopen(index?: number): ReopenResult;
  /** Reopens the last close (`reopen(0)`). */
  reopenLast(): ReopenResult;
  /** The Recently Closed menu's items, the last close first. */
  menuGenerator(): ClosedVideoMenuItem[];
  /** How many closes are kept. */
  count(): number;
  /** Whether any close is kept (`is_any_video_closed`). */
  isAnyClosed(): boolean;
  /** One close's videos, `null` when there is none at that index. */
  videosAt(index: number): ClosedVideoParams[] | null;
  /** The closes as plain JSON (this app's optional persistence). */
  toJSON(): ClosedVideoEntry[][];
  /** Restores closes written by `toJSON` (the latest `KEPT_CLOSES` kept). */
  fromJSON(data: unknown): void;
}

/** English comma grouping (`utils/qt.py` `count_txt` with the English locale). */
export function countTxt(count: number): string {
  return String(Math.trunc(count)).replace(/\B(?=(\d{3})+(?!\d))/g, ",");
}

/** `utils/time_txt.py` `get_time_txt`: `0:05`, `01:42`, `1:02:03`, `2d …`. */
export function getTimeTxt(seconds: number, maxSeconds: number | null = null): string {
  let total = Math.max(0, Math.trunc(seconds));
  let limit = maxSeconds !== null && maxSeconds > 0 && maxSeconds >= total ? Math.trunc(maxSeconds) : null;

  let days = 0;
  let count = limit ?? total;
  if (total >= 86_400) {
    days = Math.trunc(total / 86_400);
    count = total % 86_400;
  }

  const clock = formatClock(total, count);
  if (days > 0) return `${days}d ${clock}`;
  return clock;
}

/** `_fmt_time`: hours only when the count reaches one, minutes from sixty. */
function formatClock(seconds: number, count: number): string {
  const date = new Date(seconds * 1000);
  const hours = pad2(date.getUTCHours());
  const minutes = pad2(date.getUTCMinutes());
  const rest = pad2(date.getUTCSeconds());

  if (count >= 3_600) return `${hours}:${minutes}:${rest}`;
  if (count >= 60) return `${minutes}:${rest}`;
  return `0:${rest}`;
}

/** Two digits, as `%M`/`%S` print them. */
function pad2(value: number): string {
  return String(value).padStart(2, "0");
}

/**
 * `utils/time_txt.py` `timed_title`: the name with where it plays from after a
 * tab, which the menu lines up down its right edge, the `&` doubled so it
 * shows as one.
 */
export function timedTitle(name: string, startMs: number, lengthMs: number): string {
  const start = getTimeTxt(Math.trunc(startMs / 1000), Math.trunc(lengthMs / 1000));
  return `${name.replace(/&/g, "&&")}\t${start}`;
}

/** A deep copy of a plain snapshot (upstream's `model_copy(deep=True)`). */
function deepCopy<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

/** Builds the closed-video store. */
export function createClosedVideosStore(deps: ClosedVideosDeps): ClosedVideosStore {
  const translate = deps.translate ?? ((source: string) => source);

  let closes: ClosedVideoEntry[][] = [];

  const changed = (): void => deps.onChanged?.();

  /** `_closed`: the video as it was, or `null` when there is nothing to keep. */
  const closedOf = (candidate: ClosedVideoCandidate): ClosedVideoEntry | null => {
    const video = candidate.video;
    // still waiting for its list to be read: nothing to open again
    if (video === null || video.readAsList === true) return null;

    const listId = video.listId;
    return {
      video: deepCopy(video),
      mediaList: listId === "" ? null : deepCopy(deps.lists.get(listId) ?? null),
      place: deps.gridPlaceOf?.(candidate.videoId) ?? null,
    };
  };

  /** `_reopened`: the video, with the list it played from kept again. */
  const reopenedOf = (closed: ClosedVideoEntry): ClosedVideoParams => {
    const video = deepCopy(closed.video);
    const listId = video.listId;

    // the list it played from, let go of by a save since: kept again
    if (closed.mediaList !== null && deps.lists.get(listId) == null) {
      video.listId = deps.lists.add(deepCopy(closed.mediaList)).id;
    }

    return video;
  };

  /** `_menu_title`: the close's first video, and how many came with it. */
  const menuTitleOf = (group: readonly ClosedVideoEntry[]): string => {
    const video = group[0]?.video;
    if (video === undefined) return "";
    let name = typeof video.title === "string" && video.title !== "" ? video.title : (video.uriName ?? "");

    if (group.length > 1) {
      name = translate("{NAME} and {COUNT} more")
        .replace("{NAME}", name)
        .replace("{COUNT}", countTxt(group.length - 1));
    } else if (video.currentPosition >= 1000) {
      return timedTitle(name, video.currentPosition, 0);
    }

    return name.replace(/&/g, "&&");
  };

  const store: ClosedVideosStore = {
    remember(candidates) {
      const group = candidates
        .map((candidate) => closedOf(candidate))
        .filter((entry): entry is ClosedVideoEntry => entry !== null);
      if (group.length === 0) return;

      closes.push(group);
      // `del self._closes[:-KEPT_CLOSES]`: keep the last ten closes.
      if (closes.length > KEPT_CLOSES) closes = closes.slice(closes.length - KEPT_CLOSES);
      changed();
    },

    forget() {
      if (closes.length === 0) return;
      closes = [];
      changed();
    },

    reopen(index = 0) {
      if (index < 0 || index >= closes.length) return { ok: false, reason: "outOfRange" };

      const at = closes.length - 1 - index;
      const group = closes[at] ?? [];

      const room = deps.gridFreeCapacity();
      if (room !== null && room < group.length) {
        const warning = translate(NO_ROOM_WARNING);
        deps.onWarning?.(warning);
        return { ok: false, reason: "noRoom", warning };
      }

      closes.splice(at, 1);
      deps.putBackVideos(
        group.map((closed) => reopenedOf(closed)),
        group.map((closed) => closed.place),
      );
      changed();
      return { ok: true, count: group.length };
    },

    reopenLast: () => store.reopen(0),

    menuGenerator() {
      const items: ClosedVideoMenuItem[] = [];
      const ordered = [...closes].reverse();
      for (const [index, group] of ordered.entries()) {
        items.push({
          title: menuTitleOf(group),
          icon: "empty",
          action: "reopen_closed_video",
          index,
          menuItem: {
            label: menuTitleOf(group),
            onSelect: () => {
              store.reopen(index);
            },
          },
        });
      }
      return items;
    },

    count: () => closes.length,
    isAnyClosed: () => closes.length > 0,

    videosAt(index) {
      const at = closes.length - 1 - index;
      const group = closes[at];
      return group === undefined ? null : group.map((closed) => deepCopy(closed.video));
    },

    toJSON: () => deepCopy(closes),

    fromJSON(data) {
      if (!Array.isArray(data)) return;
      const groups: ClosedVideoEntry[][] = [];
      for (const group of data) {
        if (!Array.isArray(group)) continue;
        const entries: ClosedVideoEntry[] = [];
        for (const entry of group) {
          if (entry === null || typeof entry !== "object") continue;
          const record = entry as Partial<ClosedVideoEntry>;
          if (record.video === null || typeof record.video !== "object") continue;
          entries.push({
            video: deepCopy(record.video as ClosedVideoParams),
            mediaList: (record.mediaList ?? null) as MediaListSnapshot | null,
            place: record.place ?? null,
          });
        }
        if (entries.length > 0) groups.push(entries);
      }
      closes = groups.slice(Math.max(0, groups.length - KEPT_CLOSES));
      changed();
    },
  };

  return store;
}
