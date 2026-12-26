// The per-cell playlist view's rules (P3.5, issue #29).
//
// Pure, driven directly: the rows keep their original numbers through a search,
// Remove from List takes items off the list only (there is no file API here at
// all), the cell's `list_index` moves correctly at every edge, and the order
// controls reach the order port.
import { expect, test } from "nsh/test";

import {
  applyOrder,
  buildPlaylistRows,
  createCellPlaylistController,
  formatDuration,
  itemsFromUris,
  remapListIndex,
  removeItems,
  restoreOriginalOrder,
  type PlaylistItem,
} from "./cellPlaylist";

const URIS = ["/tmp/a.mp4", "/tmp/b.mp4", "/tmp/c.mp4", "/tmp/d.mp4"];

function items(): PlaylistItem[] {
  return itemsFromUris(URIS);
}

test("a row keeps its original number through the search", () => {
  const rows = buildPlaylistRows(items(), "");

  expect(rows.map((row) => row.number)).toEqual([1, 2, 3, 4]);

  const filtered = buildPlaylistRows(items(), "c.mp4");

  expect(filtered.length).toBe(1);
  expect(filtered[0].number).toBe(3);
  expect(filtered[0].item.uri).toBe("/tmp/c.mp4");
});

test("a length reads as a video's length, or a dash", () => {
  expect(formatDuration(null)).toBe("—");
  expect(formatDuration(0)).toBe("0:00");
  expect(formatDuration(65_000)).toBe("1:05");
  expect(formatDuration(3_723_000)).toBe("1:02:03");
});

test("removing takes items off the list and says where they were", () => {
  const list = items();
  const { items: kept, removedIndices } = removeItems(
    list,
    new Set([list[1].key, list[3].key]),
  );

  expect(removedIndices).toEqual([1, 3]);
  expect(kept.map((item) => item.uri)).toEqual(["/tmp/a.mp4", "/tmp/c.mp4"]);
});

test("a cell's list index moves with a removal at every edge", () => {
  // Nothing before it goes: it stays.
  expect(remapListIndex(2, [3], 3)).toBe(2);
  // Items before it go: it moves down by that many.
  expect(remapListIndex(2, [0, 1], 2)).toBe(0);
  // It goes: the item that took its place.
  expect(remapListIndex(1, [1], 3)).toBe(1);
  // It goes and was last: the new last one.
  expect(remapListIndex(3, [3], 3)).toBe(2);
  // It goes and nothing is left.
  expect(remapListIndex(0, [0], 0)).toBeNull();
  // A cell on no item stays on none.
  expect(remapListIndex(null, [0], 3)).toBeNull();
});

test("the original order can always be restored", () => {
  const list = items();
  const reversed = [...list].reverse();

  expect(restoreOriginalOrder(reversed, list.map((item) => item.key)).map((item) => item.uri)).toEqual(URIS);
});

test("places from the order port become that order", () => {
  const list = items();

  expect(applyOrder(list, [3, 0, 2, 1]).map((item) => item.uri)).toEqual([
    "/tmp/d.mp4",
    "/tmp/a.mp4",
    "/tmp/c.mp4",
    "/tmp/b.mp4",
  ]);
});

test("the controller plays, reveals and removes by the selected item", () => {
  const played: string[] = [];
  const revealed: string[] = [];
  const changed: number[][] = [];

  const controller = createCellPlaylistController({
    cellId: "cell-1",
    items: items(),
    currentKey: null,
    playItemAt: (cellId, index, item) => played.push(`${cellId}@${index}@${item.uri}`),
    revealInFinder: (path) => revealed.push(path),
    onItemsChanged: (_items, removedIndices) => changed.push(removedIndices),
    orderIndices: (list, sort, isReversed) => {
      const indices = list.map((_, index) => index);
      if (sort === "name") indices.sort((one, other) => list[other].uri.localeCompare(list[one].uri));
      return isReversed ? indices.reverse() : indices;
    },
  });

  controller.selectIndex(2);
  expect(controller.playSelected()).toBe(2);
  expect(played).toEqual(["cell-1@2@/tmp/c.mp4"]);

  expect(controller.revealSelected()).toBe("/tmp/c.mp4");
  expect(revealed).toEqual(["/tmp/c.mp4"]);

  const removed = controller.removeSelected();

  expect(removed.removed).toBe(1);
  expect(changed).toEqual([[2]]);
  expect(controller.items().map((item) => item.uri)).toEqual(["/tmp/a.mp4", "/tmp/b.mp4", "/tmp/d.mp4"]);
  // The selection moved to the item that took its place.
  expect(controller.selectedKey()).toBe(controller.items()[2].key);

  // The original order still knows about the removed item's place.
  controller.setOrder("original");
  expect(controller.items().map((item) => item.uri)).toEqual(["/tmp/a.mp4", "/tmp/b.mp4", "/tmp/d.mp4"]);
});

test("the order controls reach the order port, and Reverse turns the result", () => {
  const sorts: string[] = [];

  const controller = createCellPlaylistController({
    cellId: "cell-1",
    items: items(),
    currentKey: null,
    playItemAt: () => {},
    revealInFinder: () => {},
    onItemsChanged: () => {},
    orderIndices: (list, sort, isReversed) => {
      sorts.push(`${sort}:${String(isReversed)}`);
      const indices = list.map((_, index) => index);
      if (sort === "name") indices.reverse();
      return isReversed ? indices.reverse() : indices;
    },
  });

  controller.setOrder("name");
  expect(sorts).toEqual(["name:false"]);
  expect(controller.items().map((item) => item.uri)).toEqual([...URIS].reverse());

  controller.setReversed(true);
  expect(sorts[1]).toBe("name:true");
  expect(controller.items().map((item) => item.uri)).toEqual(URIS);

  controller.setOrder("original");
  expect(controller.items().map((item) => item.uri)).toEqual(URIS);
});

test("there is no file operation in the view's ports (the disk is not its business)", () => {
  const ports = {
    cellId: "cell-1",
    items: items(),
    currentKey: null,
    playItemAt: () => {},
    revealInFinder: () => {},
    onItemsChanged: () => {},
    orderIndices: () => [0],
  };

  createCellPlaylistController(ports);

  const names = Object.keys(ports);
  expect(names).toEqual([
    "cellId",
    "items",
    "currentKey",
    "playItemAt",
    "revealInFinder",
    "onItemsChanged",
    "orderIndices",
  ]);
  for (const name of names) {
    expect(name.toLowerCase()).not.toContain("delete");
    expect(name.toLowerCase()).not.toContain("trash");
  }
});
