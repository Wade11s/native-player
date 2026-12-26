// Reopen Closed Video (P3.3, issue #27): upstream
// `player/managers/closed_videos.py` ported.
//
// The expected values are upstream's own: `KEPT_CLOSES`, the no-room warning,
// and the menu titles pinned by `tests/test_closed_videos.py`
// (`"d.mp4 and 2 more"`, `"b && c.mp4"`, `"a.mp4\t01:42"`). The grid, the list
// registry and "put these back" are injected, so nothing opens a player.
//
// Upstream keeps the closes in memory per session; `toJSON`/`fromJSON` are this
// app's own addition (documented in ADR `0019`), so the shell may persist them
// with a playlist.

import { expect, test } from "nsh/test";

import {
  countTxt,
  createClosedVideosStore,
  getTimeTxt,
  KEPT_CLOSES,
  NO_ROOM_WARNING,
  timedTitle,
  type ClosedVideoCandidate,
  type ClosedVideoParams,
  type ClosedVideosStore,
  type MediaListSnapshot,
} from "./closedVideos";

/** A video's snapshot, as a closing cell would hand it over. */
function video(name: string, extra: Partial<ClosedVideoParams> = {}): ClosedVideoParams {
  return {
    id: `id-${name}`,
    uri: `/videos/${name}`,
    title: name,
    uriName: name,
    currentPosition: 0,
    listId: "",
    ...extra,
  };
}

/** A candidate for a video about to close. */
function candidate(v: ClosedVideoParams | null, videoId = v?.id ?? "cell"): ClosedVideoCandidate {
  return { video: v, videoId };
}

/** One test's surroundings, recording what the store asked for. */
interface Harness {
  store: ClosedVideosStore;
  lists: Map<string, MediaListSnapshot>;
  reopened: { videos: ClosedVideoParams[]; places: unknown[] }[];
  warnings: string[];
  changes: number;
  room: { value: number | null };
  addList(list: MediaListSnapshot): { id: string };
}

function harness(): Harness {
  const lists = new Map<string, MediaListSnapshot>();
  const reopened: { videos: ClosedVideoParams[]; places: unknown[] }[] = [];
  const warnings: string[] = [];
  const room: { value: number | null } = { value: null };
  const state = {
    lists,
    reopened,
    warnings,
    room,
    changes: 0,
    store: null as unknown as ClosedVideosStore,
    addList(list: MediaListSnapshot) {
      lists.set(list.id, list);
      return { id: list.id };
    },
  };

  state.store = createClosedVideosStore({
    lists: {
      get: (listId) => lists.get(listId),
      add: (list) => state.addList(list),
    },
    gridFreeCapacity: () => room.value,
    putBackVideos: (videos, places) => reopened.push({ videos, places }),
    gridPlaceOf: (videoId) => `place of ${videoId}`,
    onChanged: () => {
      state.changes += 1;
    },
    onWarning: (message) => warnings.push(message),
  });

  return state as Harness;
}

test("the last close comes back first, as it was, where it was", () => {
  const h = harness();
  h.store.remember([candidate(video("a.mp4", { id: "a", currentPosition: 61_000 }))]);
  h.store.remember([candidate(video("b.mp4", { id: "b" }))]);

  expect(h.store.count()).toBe(2);
  expect(h.store.isAnyClosed()).toBe(true);

  expect(h.store.reopen()).toEqual({ ok: true, count: 1 });
  expect(h.store.reopen()).toEqual({ ok: true, count: 1 });
  expect(h.reopened.map((entry) => entry.videos[0]?.title)).toEqual(["b.mp4", "a.mp4"]);
  expect(h.reopened[1]?.videos[0]?.currentPosition).toBe(61_000);
  expect(h.reopened[1]?.places).toEqual(["place of a"]);
  expect(h.store.isAnyClosed()).toBe(false);
});

test("what happens to the snapshot after it closes cannot change it", () => {
  const h = harness();
  const closing = video("a.mp4", { id: "a", currentPosition: 61_000 });
  h.store.remember([candidate(closing)]);
  // The cell's parameters are mutated after the close, as its own player runs on.
  closing.currentPosition = 0;
  closing.title = "renamed";

  h.store.reopen();
  expect(h.reopened[0]?.videos[0]?.currentPosition).toBe(61_000);
  expect(h.reopened[0]?.videos[0]?.title).toBe("a.mp4");
});

test("videos closed together come back together", () => {
  const h = harness();
  h.store.remember([
    candidate(video("a.mp4", { id: "a" })),
    candidate(video("b.mp4", { id: "b" })),
    candidate(video("c.mp4", { id: "c" })),
  ]);
  expect(h.store.count()).toBe(1);
  expect(h.store.reopen()).toEqual({ ok: true, count: 3 });
  expect(h.reopened[0]?.videos.map((entry) => entry.title)).toEqual([
    "a.mp4",
    "b.mp4",
    "c.mp4",
  ]);
  expect(h.reopened[0]?.places.length).toBe(3);
});

test("only the last ten closes are kept", () => {
  const h = harness();
  for (let index = 0; index < KEPT_CLOSES + 3; index += 1) {
    h.store.remember([candidate(video(`${index}.mp4`, { id: `${index}` }))]);
  }
  expect(h.store.count()).toBe(KEPT_CLOSES);

  while (h.store.isAnyClosed()) h.store.reopen();
  expect(h.reopened.length).toBe(KEPT_CLOSES);
  // The three oldest were let go, so the oldest kept is the fourth.
  expect(h.reopened[h.reopened.length - 1]?.videos[0]?.title).toBe("3.mp4");
});

test("a cell waiting for its list, or with no video, is not kept", () => {
  const h = harness();
  h.store.remember([candidate(video("folder", { readAsList: true }))]);
  expect(h.store.isAnyClosed()).toBe(false);
  expect(h.changes).toBe(0);

  h.store.remember([candidate(null)]);
  expect(h.store.isAnyClosed()).toBe(false);
  expect(h.changes).toBe(0);

  // A group where only some can be kept keeps those.
  h.store.remember([
    candidate(null),
    candidate(video("a.mp4", { id: "a" })),
  ]);
  expect(h.store.count()).toBe(1);
  expect(h.changes).toBe(1);
});

test("with no room it stays closed, says so, and comes back later", () => {
  const h = harness();
  h.store.remember([
    candidate(video("a.mp4", { id: "a" })),
    candidate(video("b.mp4", { id: "b" })),
  ]);
  h.room.value = 1;

  expect(h.store.reopen()).toEqual({
    ok: false,
    reason: "noRoom",
    warning: NO_ROOM_WARNING,
  });
  expect(h.warnings).toEqual([NO_ROOM_WARNING]);
  expect(h.reopened).toEqual([]);
  // The close is still there.
  expect(h.store.count()).toBe(1);

  h.room.value = 2;
  expect(h.store.reopen()).toEqual({ ok: true, count: 2 });
  expect(h.store.count()).toBe(0);
});

test("a list a save let go of is kept again, and a kept list is reused", () => {
  const h = harness();
  h.lists.set("list-1", { id: "list-1", uris: ["a.mp4"] });
  h.store.remember([candidate(video("a.mp4", { id: "a", listId: "list-1" }))]);

  // A save forgets the lists no cell plays from.
  h.lists.clear();
  h.store.reopen();
  const restored = h.reopened[0]?.videos[0];
  expect(h.lists.get(restored?.listId ?? "")).toEqual({ id: "list-1", uris: ["a.mp4"] });

  // While the list is still there, the video keeps its own id.
  const kept = harness();
  kept.lists.set("list-2", { id: "list-2" });
  kept.store.remember([candidate(video("b.mp4", { id: "b", listId: "list-2" }))]);
  kept.store.reopen();
  expect(kept.reopened[0]?.videos[0]?.listId).toBe("list-2");
});

test("the Recently Closed menu lists the closes, the last first", () => {
  const h = harness();
  h.store.remember([candidate(video("a.mp4", { id: "a", currentPosition: 102_000 }))]);
  h.store.remember([candidate(video("b & c.mp4", { id: "b" }))]);
  h.store.remember([
    candidate(video("d.mp4", { id: "d" })),
    candidate(video("e.mp4", { id: "e" })),
    candidate(video("f.mp4", { id: "f" })),
  ]);

  const items = h.store.menuGenerator();
  // Upstream `tests/test_closed_videos.py`: the multi-close count, the `&`
  // doubling, and the time after a tab.
  expect(items.map((item) => item.title)).toEqual([
    "d.mp4 and 2 more",
    "b && c.mp4",
    "a.mp4\t01:42",
  ]);
  expect(items.map((item) => item.index)).toEqual([0, 1, 2]);
  expect(items.every((item) => item.icon === "empty")).toBe(true);
  expect(items.every((item) => item.action === "reopen_closed_video")).toBe(true);

  // Choosing one comes back and leaves the others.
  h.store.reopen(items[1]?.index ?? 0);
  expect(h.reopened[0]?.videos[0]?.title).toBe("b & c.mp4");
  expect(h.store.menuGenerator().map((item) => item.title)).toEqual([
    "d.mp4 and 2 more",
    "a.mp4\t01:42",
  ]);

  // A close's own menu item reopens it too.
  const menu = h.store.menuGenerator();
  const item = menu[0]?.menuItem;
  if (item !== undefined && "onSelect" in item) item.onSelect?.();
  expect(h.reopened.length).toBe(2);
});

test("the close title branches: multi, timed, plain, and a short one", () => {
  const plain = harness();
  plain.store.remember([candidate(video("plain.mp4", { id: "p" }))]);
  expect(plain.store.menuGenerator()[0]?.title).toBe("plain.mp4");

  // 999 ms is under the threshold: no time.
  const short = harness();
  short.store.remember([candidate(video("short.mp4", { id: "s", currentPosition: 999 }))]);
  expect(short.store.menuGenerator()[0]?.title).toBe("short.mp4");

  // Exactly 1000 ms is the threshold: the time shows.
  const timed = harness();
  timed.store.remember([candidate(video("timed.mp4", { id: "t", currentPosition: 1000 }))]);
  expect(timed.store.menuGenerator()[0]?.title).toBe("timed.mp4\t0:01");

  // The title falls back to the file's own name.
  const unnamed = harness();
  unnamed.store.remember([candidate(video("", { id: "u", uriName: "fallback.mp4" }))]);
  expect(unnamed.store.menuGenerator()[0]?.title).toBe("fallback.mp4");

  // A group title's `&` is doubled too.
  const group = harness();
  group.store.remember([
    candidate(video("a & b.mp4", { id: "g1" })),
    candidate(video("c.mp4", { id: "g2" })),
  ]);
  expect(group.store.menuGenerator()[0]?.title).toBe("a && b.mp4 and 1 more");
});

test("forget clears the closes and is quiet when there is nothing", () => {
  const h = harness();
  h.store.forget();
  expect(h.changes).toBe(0);

  h.store.remember([candidate(video("a.mp4", { id: "a" }))]);
  h.store.forget();
  expect(h.store.isAnyClosed()).toBe(false);
  expect(h.changes).toBe(2);
});

test("an out-of-range or negative reopen does nothing", () => {
  const h = harness();
  expect(h.store.reopen()).toEqual({ ok: false, reason: "outOfRange" });
  expect(h.store.reopen(-1)).toEqual({ ok: false, reason: "outOfRange" });

  h.store.remember([candidate(video("a.mp4", { id: "a" }))]);
  expect(h.store.reopen(1)).toEqual({ ok: false, reason: "outOfRange" });
  expect(h.store.count()).toBe(1);
  // `reopen(0)` and `reopenLast()` are the same close.
  expect(h.store.reopenLast()).toEqual({ ok: true, count: 1 });
});

test("a middle close comes back and leaves the ones around it", () => {
  const h = harness();
  for (const name of ["a", "b", "c"]) {
    h.store.remember([candidate(video(`${name}.mp4`, { id: name }))]);
  }
  expect(h.store.reopen(1)).toEqual({ ok: true, count: 1 });
  expect(h.reopened[0]?.videos[0]?.title).toBe("b.mp4");
  expect(h.store.menuGenerator().map((item) => item.title)).toEqual(["c.mp4", "a.mp4"]);
  expect(h.store.videosAt(0)?.[0]?.title).toBe("c.mp4");
  expect(h.store.videosAt(9)).toBe(null);
});

test("the closes survive a toJSON/fromJSON round trip", () => {
  const h = harness();
  h.store.remember([candidate(video("a.mp4", { id: "a", currentPosition: 5000 }))]);
  h.store.remember([
    candidate(video("b.mp4", { id: "b" })),
    candidate(video("c.mp4", { id: "c" })),
  ]);

  const json = h.store.toJSON();
  expect(json.length).toBe(2);

  const restored = harness();
  restored.store.fromJSON(JSON.parse(JSON.stringify(json)));
  expect(restored.store.count()).toBe(2);
  expect(restored.store.menuGenerator().map((item) => item.title)).toEqual([
    "b.mp4 and 1 more",
    "a.mp4\t0:05",
  ]);
  expect(restored.changes).toBe(1);

  // Malformed input is ignored rather than thrown at the shell.
  const broken = harness();
  broken.store.fromJSON("nope");
  broken.store.fromJSON([{ nope: true }, [{ video: null }], [{ video: video("ok.mp4") }]]);
  expect(broken.store.count()).toBe(1);
});

test("time and count formatting match upstream's helpers", () => {
  // `utils/time_txt.py` `get_time_txt`, verified against its own shapes.
  expect(getTimeTxt(0)).toBe("0:00");
  expect(getTimeTxt(5)).toBe("0:05");
  expect(getTimeTxt(59)).toBe("0:59");
  expect(getTimeTxt(60)).toBe("01:00");
  expect(getTimeTxt(102)).toBe("01:42");
  expect(getTimeTxt(3599)).toBe("59:59");
  expect(getTimeTxt(3600)).toBe("01:00:00");
  expect(getTimeTxt(3661)).toBe("01:01:01");
  // Past a day the days are counted; the clock's width follows the remainder
  // (`divmod` in upstream's `get_time_txt`), so exactly one day reads "1d 0:00".
  expect(getTimeTxt(86_400)).toBe("1d 0:00");
  expect(getTimeTxt(90_000)).toBe("1d 01:00:00");
  // A negative time is zero, and a longer count widens the clock.
  expect(getTimeTxt(-5)).toBe("0:00");
  expect(getTimeTxt(102, 3600)).toBe("00:01:42");

  // `timed_title`: the name with `&` doubled, a tab, then where it plays from.
  expect(timedTitle("a.mp4", 102_000, 0)).toBe("a.mp4\t01:42");
  expect(timedTitle("b & c.mp4", 5000, 0)).toBe("b && c.mp4\t0:05");
  // A zero or negative start is still formatted, not rejected.
  expect(timedTitle("x", 0, 0)).toBe("x\t0:00");
  expect(timedTitle("x", -1000, 0)).toBe("x\t0:00");

  // `count_txt` in English: comma-grouped.
  expect(countTxt(1)).toBe("1");
  expect(countTxt(999)).toBe("999");
  expect(countTxt(40_000)).toBe("40,000");
  expect(countTxt(1_234_567)).toBe("1,234,567");
});
test("menu titles from hand-edited fromJSON entries fall back to uriName when title is null or missing", () => {
  const h = harness();
  const nullTitle = { ...video("movie.mp4"), title: null } as unknown as Record<string, unknown>;
  const missingTitle = { ...video("other.mp4") } as Record<string, unknown>;
  delete missingTitle.title;

  h.store.fromJSON([
    [{ video: nullTitle, mediaList: null, place: null }],
    [{ video: missingTitle, mediaList: null, place: null }],
  ]);

  const titles = h.store.menuGenerator().map((item) => item.title);
  expect(titles).toEqual(["other.mp4", "movie.mp4"]);
  for (const title of titles) {
    expect(title.includes("undefined")).toBe(false);
  }
});
