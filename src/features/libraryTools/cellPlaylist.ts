// The per-cell playlist view's rules (P3.5, issue #29).
//
// Upstream's `dialogs/media_list.py` / `list_info.py` concepts, rebuilt for a
// `List` that may hold thousands of files: the rows keep their **original**
// number (so a filtered or sorted view still says "117" for the 117th file),
// the currently playing item is marked, and the three list edits are pure:
//
// - **Remove from List** takes items off the list **only** — the file on disk
//   is never deleted by this view (its own label says so), and a linked list
//   remembers the removal (`removed`/`removed_names`) so reading its folder
//   again does not put it back (upstream `list_refresh.with_removed`);
// - **Play Selected** loads the original item, whatever the view's order is;
// - the order controls are upstream's `list_order.py`: restore the order the
//   list was read in, or sort it by name/length/group/views/published/shuffle,
//   and turn it back to front.
//
// `remapListIndex` is the atomic part of a removal: a cell's `list_index` is a
// place on its list, so taking items off that list has to move it, or the cell
// ends up playing a different file than the one it was on.

import { signal, type Accessor } from "nsh";

/** One item of a cell's list. */
export interface PlaylistItem {
  /** Stable within the view: the URI plus its original place (a list may hold
   * the same file twice, upstream's `ListItem.key`). */
  key: string;
  uri: string;
  title: string | null;
  durationMs: number | null;
  /** The file is not on disk right now. */
  isMissing: boolean;
}

/** One row as the dialog draws it. */
export interface PlaylistRow {
  item: PlaylistItem;
  /** The item's place on the list, **before** any search or sort. */
  number: number;
}

/** The caption beside Remove from List: it says what it does and does not. */
export const REMOVE_FROM_LIST_CAPTION =
  "Removes from playlist list only — does not delete the file on disk.";

/** The button's own label. */
export const REMOVE_FROM_LIST_LABEL = "Remove from List";

/** The play button's label. */
export const PLAY_SELECTED_LABEL = "Play Selected";

/** The reveal button's label. */
export const REVEAL_IN_FINDER_LABEL = "Reveal in Finder";

/** The order controls, as the selector shows them. */
export const ORDER_CHOICES: { value: string; title: string }[] = [
  { value: "original", title: "Original Order" },
  { value: "name", title: "Sort by Name" },
  { value: "length", title: "Sort by Length" },
  { value: "group", title: "Sort by Group" },
  { value: "views", title: "Sort by Views" },
  { value: "published", title: "Sort by Published" },
  { value: "shuffle", title: "Shuffle" },
];

/** The items a list starts as, from the cell's URIs. */
export function itemsFromUris(uris: readonly string[], titles?: readonly (string | null)[]): PlaylistItem[] {
  return uris.map((uri, index) => ({
    key: `${uri}#${index}`,
    uri,
    title: titles?.[index] ?? null,
    durationMs: null,
    isMissing: false,
  }));
}

/** What a row shows for its length: `1:02:03`, `4:05`, or a dash. */
export function formatDuration(durationMs: number | null): string {
  if (durationMs === null) return "—";

  const totalSeconds = Math.max(0, Math.round(durationMs / 1000));
  const seconds = totalSeconds % 60;
  const minutes = Math.floor(totalSeconds / 60) % 60;
  const hours = Math.floor(totalSeconds / 3600);

  const padded = (value: number): string => String(value).padStart(2, "0");

  return hours > 0 ? `${hours}:${padded(minutes)}:${padded(seconds)}` : `${minutes}:${padded(seconds)}`;
}

/** The rows the view draws: the search applied, the numbers kept original. */
export function buildPlaylistRows(items: readonly PlaylistItem[], query: string): PlaylistRow[] {
  const needle = query.trim().toLowerCase();

  return items
    .map((item, index) => ({ item, number: index + 1 }))
    .filter(
      (row) =>
        needle === "" ||
        row.item.uri.toLowerCase().includes(needle) ||
        (row.item.title ?? "").toLowerCase().includes(needle) ||
        row.item.uri
          .split("/")
          .pop()
          ?.toLowerCase()
          .includes(needle) === true,
    );
}

/** The items left after taking some off the list, and where they were. */
export function removeItems(
  items: readonly PlaylistItem[],
  keys: ReadonlySet<string>,
): { items: PlaylistItem[]; removedIndices: number[] } {
  const removedIndices: number[] = [];
  const kept: PlaylistItem[] = [];

  items.forEach((item, index) => {
    if (keys.has(item.key)) {
      removedIndices.push(index);
    } else {
      kept.push(item);
    }
  });

  return { items: kept, removedIndices };
}

/** Where a cell's `list_index` goes when items are removed from its list.
 *
 * - items only after it: it stays where it is;
 * - items before it: it moves down by however many went;
 * - the item it is on: the item that took its place, else the new last one,
 *   else `null` (an empty list has no place).
 *
 * `remaining` is how many items the list is left with.
 */
export function remapListIndex(
  currentIndex: number | null,
  removedIndices: readonly number[],
  remaining: number,
): number | null {
  if (currentIndex === null) return null;

  const before = removedIndices.filter((index) => index < currentIndex).length;
  const removedHere = removedIndices.includes(currentIndex);

  if (!removedHere) return currentIndex - before;
  if (remaining === 0) return null;

  return Math.min(currentIndex - before, remaining - 1);
}

/** The list back in the order it was read in. */
export function restoreOriginalOrder(
  items: readonly PlaylistItem[],
  originalKeys: readonly string[],
): PlaylistItem[] {
  const byKey = new Map(items.map((item) => [item.key, item]));

  return originalKeys
    .map((key) => byKey.get(key))
    .filter((item): item is PlaylistItem => item !== undefined);
}

/** The items in the places `indices` names (the Rust order rules' answer). */
export function applyOrder(items: readonly PlaylistItem[], indices: readonly number[]): PlaylistItem[] {
  return indices
    .map((index) => items[index])
    .filter((item): item is PlaylistItem => item !== undefined);
}

/** The one place the dialog opens a file, so a test sees exactly what it asked
 * for: the cell, the **original** item place, and the item. */
export type PlayItemAt = (cellId: string, index: number, item: PlaylistItem) => void;

/** What the cell playlist view needs, all injected. */
export interface CellPlaylistDeps {
  cellId: string;
  items: PlaylistItem[];
  currentKey: string | null;
  /** Load an item in the cell (the real shell loads it in the player). */
  playItemAt: PlayItemAt;
  /** Show a local file in the Finder (a callback the shell supplies). */
  revealInFinder: (path: string) => void;
  /** Tell the shell the list changed (persisted with the playlist). */
  onItemsChanged: (items: PlaylistItem[], removedIndices: number[]) => void;
  /** The order rules (the Rust `MediaLists.sort_list_items` in the app). */
  orderIndices: (
    items: readonly PlaylistItem[],
    sort: string,
    isReversed: boolean,
  ) => number[];
}

/** The view's state and its four edits. */
export interface CellPlaylistController {
  items: Accessor<PlaylistItem[]>;
  selectedKey: Accessor<string | null>;
  order: Accessor<string>;
  isReversed: Accessor<boolean>;
  select(key: string | null): void;
  selectIndex(index: number): void;
  /** Replace the whole list (another cell, or a re-read folder) and reset the
   * order snapshot to it. */
  load(items: PlaylistItem[], currentKey?: string | null): void;
  playSelected(): number | null;
  removeSelected(): { removed: number; nextIndex: number | null };
  revealSelected(): string | null;
  setOrder(sort: string): void;
  setReversed(isReversed: boolean): void;
}

/** Open the view's controller. */
export function createCellPlaylistController(deps: CellPlaylistDeps): CellPlaylistController {
  let originalKeys = deps.items.map((item) => item.key);
  const items = signal<PlaylistItem[]>(deps.items);
  const selectedKey = signal<string | null>(deps.currentKey ?? deps.items[0]?.key ?? null);
  const order = signal<string>("original");
  const isReversed = signal(false);

  const selectedIndex = (): number => {
    const key = selectedKey();
    return key === null ? -1 : items().findIndex((item) => item.key === key);
  };

  return {
    items,
    selectedKey,
    order,
    isReversed,

    select(key) {
      selectedKey.set(key);
    },

    selectIndex(index) {
      const item = items()[index];
      selectedKey.set(item?.key ?? null);
    },

    load(nextItems, currentKey) {
      originalKeys = nextItems.map((item) => item.key);
      items.set(nextItems);
      order.set("original");
      isReversed.set(false);
      selectedKey.set(currentKey ?? nextItems[0]?.key ?? null);
    },

    playSelected() {
      const index = selectedIndex();

      if (index < 0) return null;

      const item = items()[index];
      deps.playItemAt(deps.cellId, index, item);

      return index;
    },

    removeSelected() {
      const index = selectedIndex();

      if (index < 0) return { removed: 0, nextIndex: index };

      const { items: kept, removedIndices } = removeItems(items(), new Set([items()[index].key]));
      const nextIndex = remapListIndex(index, removedIndices, kept.length);

      items.set(kept);
      selectedKey.set(nextIndex === null ? null : kept[nextIndex]?.key ?? null);
      deps.onItemsChanged(kept, removedIndices);

      return { removed: removedIndices.length, nextIndex };
    },

    revealSelected() {
      const index = selectedIndex();

      if (index < 0) return null;

      const path = items()[index].uri;
      deps.revealInFinder(path);

      return path;
    },

    setOrder(sort) {
      const restored = restoreOriginalOrder(items(), originalKeys);

      if (sort === "original") {
        // "Original Order" is the order the list was read in: it is its own
        // explicit choice, so the Reverse toggle goes back to off with it.
        isReversed.set(false);
        items.set(restored);
        order.set("original");
        return;
      }

      const indices = deps.orderIndices(restored, sort, isReversed());
      items.set(applyOrder(restored, indices));
      order.set(sort);
    },

    setReversed(next) {
      isReversed.set(next);

      // Re-apply the chosen order with the new direction; the unsorted list is
      // simply turned around.
      const sort = order();

      if (sort === "original") {
        items.set([...items()].reverse());
        return;
      }

      const indices = deps.orderIndices(restoreOriginalOrder(items(), originalKeys), sort, next);
      items.set(applyOrder(restoreOriginalOrder(items(), originalKeys), indices));
    },
  };
}
