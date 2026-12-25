// The playlist codec across the TSX → Rust bridge: `PlaylistCodec.inspect`
// takes `.gpls` text and answers a JSON summary, never a thrown error.
//
// **Cross-mode by design, with one honest limit.** Under plain headless
// `nsh test` the module member is callable straight from a test file. Under
// `nsh test --target macos --headless` it is not: the module runs in the host
// process, and a test reaches it through the app that `open()` starts. This file
// opens no app (the shell does not surface the codec yet), so on a target it
// skips itself — the same pattern as `App.stubs.test.tsx`, and for the same
// reason. The codec's behaviour is covered exhaustively in Rust (`cargo test` in
// `ext/player-core`, golden oracle fixtures included); this proves the bridge
// and the summary shape the UI will read.
import { expect, test } from "nsh/test";
import { PlaylistCodec } from "player-core";

/** The summary TSX gets. */
interface PlaylistInspection {
  ok: boolean;
  videoCount: number;
  localCount: number;
  nonLocalCount: number;
  format: string | null;
  errorCode: string | null;
  errorMessage: string | null;
}

function inspect(text: string): PlaylistInspection {
  return JSON.parse(PlaylistCodec.inspect(text)) as PlaylistInspection;
}

/** The runner's own words for "reach this through the app" (target runs only). */
const TARGET_ONLY_ERROR = "is not available in the test file under --target";

/**
 * Whether native module members are reachable from a test file, i.e. whether
 * this is a pure headless run. Anything else is a real failure, not a skip.
 */
function moduleReachableFromTestFile(): boolean {
  try {
    PlaylistCodec.inspect("{}");
    return true;
  } catch (error) {
    expect(String(error)).toContain(TARGET_ONLY_ERROR);
    return false;
  }
}

test("a JSON playlist with a streaming entry is inspected", () => {
  if (!moduleReachableFromTestFile()) return;

  const summary = inspect(
    JSON.stringify({
      format: "gridplayer-playlist",
      version: 1,
      videos: [{ uri: "https://example.com/live.m3u8" }],
    }),
  );

  expect(summary.ok).toBe(true);
  expect(summary.format).toBe("json");
  expect(summary.videoCount).toBe(1);
  expect(summary.nonLocalCount).toBe(1);
  expect(summary.localCount).toBe(0);
  expect(summary.errorCode).toBe(null);
});

test("a legacy #GRIDPLAYER text playlist is recognized", () => {
  if (!moduleReachableFromTestFile()) return;

  const summary = inspect("#GRIDPLAYER\nhttps://example.com/live.m3u8\n");

  expect(summary.ok).toBe(true);
  expect(summary.format).toBe("legacy");
  expect(summary.videoCount).toBe(1);
});

test("an invalid playlist answers the canonical message instead of throwing", () => {
  if (!moduleReachableFromTestFile()) return;

  const summary = inspect("this is not a playlist at all");

  expect(summary.ok).toBe(false);
  expect(summary.errorCode).toBe("invalid_playlist");
  expect(summary.errorMessage).toBe("Playlist format is not valid");
  expect(summary.videoCount).toBe(0);
});

test("a newer playlist format version says so", () => {
  if (!moduleReachableFromTestFile()) return;

  const summary = inspect(JSON.stringify({ format: "gridplayer-playlist", version: 9 }));

  expect(summary.ok).toBe(false);
  expect(summary.errorCode).toBe("unsupported_version");
  expect(summary.errorMessage).toBe("Playlist format version 9 is not supported");
});
