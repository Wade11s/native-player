// The local `.m3u` import/export controller (P3.5, issue #29).
//
// Memory panels and files, a fake list port in the controller's own shape: no
// native panel, no real file. The Rust reader/writer itself is pinned by the
// 323 oracle cases in `cargo test` and driven through the real module by
// `previews/TransferPreview.tsx`.
import { expect, test } from "nsh/test";

import {
  createM3uController,
  createRustM3uListPort,
  defaultM3uName,
  GPLS_EXPORT_NOTE,
  HLS_NOT_A_LIST_NOTICE,
  importM3uDroppedPaths,
  isM3uPath,
  M3U_EXPORT_NOTE,
  pathDirname,
  type M3uListPort,
  type M3uParseAnswer,
} from "./m3u";

function answer(partial: Partial<M3uParseAnswer>): M3uParseAnswer {
  return {
    ok: true,
    error: null,
    name: null,
    items: [],
    networkSkipped: 0,
    notice: "",
    ...partial,
  };
}

function item(uri: string, isMissing = false) {
  return {
    uri,
    uriIsPath: true,
    isMissing,
    title: null,
    durationMs: null,
    group: null,
    aspectRatio: null,
    cropRatio: null,
    displayName: uri.split("/").pop() ?? uri,
  };
}

test("a drop keeps the .m3u paths and hands the rest back", () => {
  const { m3uPaths, otherPaths } = importM3uDroppedPaths([
    "/tmp/list.m3u",
    "/tmp/movie.mp4",
    "/tmp/list2.M3U8",
    "/tmp/folder",
  ]);

  expect(m3uPaths).toEqual(["/tmp/list.m3u", "/tmp/list2.M3U8"]);
  expect(otherPaths).toEqual(["/tmp/movie.mp4", "/tmp/folder"]);
  expect(isM3uPath("a.m3u")).toBe(true);
  expect(isM3uPath("a.m3u8")).toBe(true);
  expect(isM3uPath("a.gpls")).toBe(false);
  expect(isM3uPath("a.mp4")).toBe(false);
});

test("the default save name always ends in .m3u, and is selector-safe", () => {
  expect(defaultM3uName(null)).toBe("Playlist.m3u");
  expect(defaultM3uName("  ")).toBe("Playlist.m3u");
  expect(defaultM3uName("My List")).toBe("My List.m3u");
  expect(defaultM3uName("a/b:c")).toBe("a-b-c.m3u");
});

test("a path's folder is what a relative entry resolves against", () => {
  expect(pathDirname("/tmp/x/list.m3u")).toBe("/tmp/x");
  expect(pathDirname("/list.m3u")).toBe("/");
  expect(pathDirname("list.m3u")).toBe(".");
});

test("importing three local files and two links reports the notice", async () => {
  const state: string[] = [];
  const notices: string[] = [];

  const controller = createM3uController({
    panel: {
      openM3uPath: async () => null,
      saveM3uPath: async () => null,
    },
    files: {
      readTextFile: async () => "#EXTM3U\none.mp4\nhttps://a.example/1.mp4\ntwo.mp4\nhttps://a.example/2.mp4\nthree.mp4\n",
      writeTextFile: async () => {},
    },
    lists: {
      parse: (_text, baseDir) =>
        answer({
          name: "Mixed",
          items: [
            item(`${baseDir}/one.mp4`),
            item(`${baseDir}/two.mp4`),
            item(`${baseDir}/three.mp4`),
          ],
          networkSkipped: 2,
          notice: "2 network URLs skipped",
        }),
      exportText: () => "",
      orderIndices: () => [],
    },
    itemsFor: () => [],
    listName: () => null,
    onImport: (imported) => state.push(`${imported.items.length}:${imported.notice}`),
    notify: (message) => notices.push(message),
  });

  const imported = await controller.importFromPath("/tmp/np-i29/mixed.m3u");

  expect(imported.items.length).toBe(3);
  expect(imported.networkSkipped).toBe(2);
  expect(imported.notice).toBe("2 network URLs skipped");
  expect(imported.items.map((entry) => entry.uri)).toEqual([
    "/tmp/np-i29/one.mp4",
    "/tmp/np-i29/two.mp4",
    "/tmp/np-i29/three.mp4",
  ]);
  expect(state).toEqual(["3:2 network URLs skipped"]);
  expect(notices).toEqual(["2 network URLs skipped"]);
});

test("a missing local file is kept and counted, not stripped", async () => {
  const controller = createM3uController({
    panel: { openM3uPath: async () => null, saveM3uPath: async () => null },
    files: { readTextFile: async () => "x", writeTextFile: async () => {} },
    lists: {
      parse: () => answer({ items: [item("/tmp/here.mp4"), item("/tmp/gone.mp4", true)] }),
      exportText: () => "",
      orderIndices: () => [],
    },
    itemsFor: () => [],
    listName: () => null,
    onImport: () => {},
  });

  const imported = await controller.importFromPath("/tmp/list.m3u");

  expect(imported.items.length).toBe(2);
  expect(imported.missingCount).toBe(1);
});

test("an HLS playlist is refused with a clear notice", async () => {
  const notices: string[] = [];

  const controller = createM3uController({
    panel: { openM3uPath: async () => null, saveM3uPath: async () => null },
    files: { readTextFile: async () => "x", writeTextFile: async () => {} },
    lists: {
      parse: () => answer({ ok: false, error: "NotAListError" }),
      exportText: () => "",
      orderIndices: () => [],
    },
    itemsFor: () => [],
    listName: () => null,
    onImport: () => {},
    notify: (message) => notices.push(message),
  });

  const imported = await controller.importFromPath("/tmp/stream.m3u8");

  expect(imported.error).toBe(HLS_NOT_A_LIST_NOTICE);
  expect(imported.items).toEqual([]);
  expect(notices).toEqual([HLS_NOT_A_LIST_NOTICE]);
});

test("the panel's cancel imports nothing", async () => {
  const controller = createM3uController({
    panel: { openM3uPath: async () => null, saveM3uPath: async () => null },
    files: {
      readTextFile: async () => {
        throw new Error("must not be read");
      },
      writeTextFile: async () => {},
    },
    lists: { parse: () => answer({}), exportText: () => "", orderIndices: () => [] },
    itemsFor: () => [],
    listName: () => null,
    onImport: () => {},
  });

  const imported = await controller.importWithPanel();

  expect(imported.items).toEqual([]);
  expect(imported.sourcePath).toBeNull();
});

test("export asks the save panel for a .m3u name and writes what the port returns", async () => {
  const panelCalls: string[] = [];
  const written: string[] = [];

  const lists: M3uListPort = {
    parse: () => answer({}),
    orderIndices: () => [],
    exportText: (name, items, baseDir) => {
      expect(name).toBe("My List");
      expect(baseDir).toBe("/tmp/np-i29/out");
      expect(items.map((entry) => entry.uri)).toEqual([
        "/tmp/np-i29/out/a.mp4",
        "/tmp/np-i29/out/sub/b.mp4",
      ]);
      return "#EXTM3U\n#EXTINF:1,One\nsub/a.mp4\n";
    },
  };

  const controller = createM3uController({
    panel: {
      openM3uPath: async () => null,
      saveM3uPath: async (defaultName) => {
        panelCalls.push(defaultName);
        return "/tmp/np-i29/out/my-list.m3u";
      },
    },
    files: {
      readTextFile: async () => "",
      writeTextFile: async (path, text) => {
        written.push(`${path}:${text}`);
      },
    },
    lists,
    itemsFor: () => [
      { uri: "/tmp/np-i29/out/a.mp4", title: "One", durationMs: 1_000 },
      { uri: "/tmp/np-i29/out/sub/b.mp4" },
    ],
    listName: () => "My List",
    onImport: () => {},
  });

  const result = await controller.exportWithPanel("cell");

  expect(panelCalls).toEqual(["My List.m3u"]);
  expect(result.saved).toBe(true);
  expect(result.path).toBe("/tmp/np-i29/out/my-list.m3u");
  expect(written).toEqual(["/tmp/np-i29/out/my-list.m3u:#EXTM3U\n#EXTINF:1,One\nsub/a.mp4\n"]);
});

test("the two export formats say what each keeps", () => {
  expect(M3U_EXPORT_NOTE).toContain("paths & order only");
  expect(M3U_EXPORT_NOTE).toContain("not saved");
  expect(GPLS_EXPORT_NOTE).toContain("full fidelity");
  expect(GPLS_EXPORT_NOTE).toContain("bookmarks");
  expect(M3U_EXPORT_NOTE).not.toBe(GPLS_EXPORT_NOTE);
});

test("the order port asks the Rust list rules and answers their places", () => {
  let asked = "";

  const port = createRustM3uListPort({
    parseM3uLocal: () => "{}",
    exportM3u: () => "{}",
    sortListItems: (itemsJson, sort, baseDir, isReversed) => {
      asked = `${sort}|${String(baseDir)}|${String(isReversed)}|${itemsJson}`;
      return JSON.stringify({ ok: true, indices: [2, 0, 1] });
    },
  });

  const indices = port.orderIndices(
    [
      { uri: "/tmp/a.mp4", title: "A", durationMs: 1_000 },
      { uri: "/tmp/b.mp4" },
      { uri: "/tmp/c.mp4" },
    ],
    "name",
    true,
  );

  expect(indices).toEqual([2, 0, 1]);
  expect(asked.startsWith("name|null|true|")).toBe(true);
  expect(asked).toContain('"uri":"/tmp/a.mp4"');

  // "original" asks for no sort at all.
  port.orderIndices([{ uri: "/tmp/a.mp4" }], "original", false);
  expect(asked.startsWith("|null|false|")).toBe(true);
});
