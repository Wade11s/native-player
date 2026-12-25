// The engine store crosses the Rust → TSX bridge (P1.1, issue #7).
//
// Headless-only by design: it opens the probe page with `modules` stand-ins for
// `PlayerEngine`'s command functions, records every call the store dispatches,
// and asserts the exact arguments. `nsh test --target …` rejects the `modules`
// option with `ERR_NSH_TEST_UNSUPPORTED`, so the test skips itself there — the
// same documented pattern as `App.stubs.test.tsx` (a native run has no way to
// substitute a module, and the real commands would start libmpv).
//
// The accessor-returning exports (`roster`, `progress`) are deliberately NOT
// stubbed: a stand-in cannot be an accessor (`mixed.md`), so the probe gets the
// real crate's signals — empty, because no session is opened. That also proves
// the store acquires them from the real crate exactly once.
//
// **Never call the real `PlayerEngine.shutdownNonblocking()` from a test.**
// Test files in one runner chunk share one OS process
// (`nsh-testing-0.10.1 src/run.rs`), so the process-wide `OnceLock<Engine>`
// would stay latched and every later file that opens a session would get
// `ShuttingDown` for no visible reason. The quit hook is exercised through its
// stand-in here; the real behaviour is proved on an isolated `Engine` in
// `ext/player-core/tests/session_engine.rs`. `closeAll()` is safe: it is the
// real, non-latching engine call the pump test uses as its change.
import { type App, expect, type OpenOptions, open, test } from "nsh/test";

/** One recorded bridge call: the export name and its arguments. */
interface RecordedCall {
  name: string;
  args: unknown[];
}

/**
 * The stand-ins and the calls they recorded. Re-created per `open`, because a
 * fresh app instance calls the functions again in each test.
 */
function bridgeStubs() {
  const calls: RecordedCall[] = [];
  const record = (name: string, answer: unknown) => {
    return (...args: unknown[]) => {
      calls.push({ name, args });
      return answer;
    };
  };
  const modules: Modules = {
    "player-core": {
      "PlayerEngine.createSession": record("createSession", "session-1"),
      "PlayerEngine.createSessionPaused": record("createSessionPaused", "session-2"),
      "PlayerEngine.play": record("play", undefined),
      "PlayerEngine.pause": record("pause", undefined),
      "PlayerEngine.togglePause": record("togglePause", undefined),
      "PlayerEngine.stop": record("stop", undefined),
      "PlayerEngine.seekAbsolute": record("seekAbsolute", undefined),
      "PlayerEngine.seekRelative": record("seekRelative", undefined),
      "PlayerEngine.setMuted": record("setMuted", undefined),
      "PlayerEngine.setVolumePercent": record("setVolumePercent", undefined),
      "PlayerEngine.setRate": record("setRate", undefined),
      "PlayerEngine.setEndAction": record("setEndAction", undefined),
      "PlayerEngine.closeSession": record("closeSession", undefined),
      "PlayerEngine.shutdownNonblocking": record("shutdownNonblocking", undefined),
    },
  };
  return { calls, modules };
}

/** The `open` option's stand-in map, as the harness types it. */
type Modules = NonNullable<OpenOptions["modules"]>;

/** The roster revision the probe currently shows. */
function revisionOf(app: App): number {
  const prefix = "revision: ";
  const text = app.texts().find((entry) => entry.startsWith(prefix));
  if (text === undefined) throw new Error("the probe does not show a revision");
  return Number(text.slice(prefix.length));
}

/** Open the probe page, or report that this run cannot (`--target`). */
async function openProbe(modules: Modules): Promise<App | null> {
  try {
    return await open("./src/runtime/EngineProbe.tsx", {
      platform: "macos",
      width: 900,
      height: 700,
      modules,
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") {
      // A native target: `modules` is headless-only. The command dispatch is
      // proven by this same test in the default headless run.
      return null;
    }
    throw error;
  }
}

test("the store acquires both accessors once (headless)", async () => {
  const stubs = bridgeStubs();
  const app = await openProbe(stubs.modules);
  if (app === null) return;
  // The probe compares two `engineAccessors()` calls: the store's memo must
  // hand back the same pair.
  await app.waitFor("text:accessor stable: true");
  // The real crate's roster is empty: no session was opened by a test.
  await app.waitFor("text:sessions: 0");
  expect(app.texts()).toContain("engine probe");
});

test("a created session carries the uri and the per-file options (headless)", async () => {
  const stubs = bridgeStubs();
  const app = await openProbe(stubs.modules);
  if (app === null) return;
  await app.waitFor("text:sessions: 0");

  await app.press("id:add-session");
  await app.waitFor("text:created session-1");
  expect(stubs.calls).toEqual([
    { name: "createSession", args: ["/tmp/probe-a.mp4", '{"hwdec":"auto"}'] },
  ]);

  // A second session replaces the probe's current id, as its label shows.
  await app.press("id:add-paused");
  await app.waitFor("text:created paused session-2");
  expect(stubs.calls[1]).toEqual({
    name: "createSessionPaused",
    args: ["/tmp/probe-b.mkv", null],
  });
});

test("transport commands address the right session with typed arguments (headless)", async () => {
  const stubs = bridgeStubs();
  const app = await openProbe(stubs.modules);
  if (app === null) return;
  await app.waitFor("text:sessions: 0");
  await app.press("id:add-session");
  await app.waitFor("text:created session-1");

  await app.press("id:play");
  await app.press("id:pause");
  await app.press("id:seek-relative");
  await app.press("id:seek-absolute");
  await app.press("id:mute");
  await app.press("id:rate");
  await app.press("id:end-action");
  await app.press("id:close-session");

  // Every call names the session id the engine returned, never a TSX-invented
  // one, and the numbers stay integers where the Rust side takes milliseconds.
  expect(stubs.calls).toEqual([
    { name: "createSession", args: ["/tmp/probe-a.mp4", '{"hwdec":"auto"}'] },
    { name: "play", args: ["session-1"] },
    { name: "pause", args: ["session-1"] },
    { name: "seekRelative", args: ["session-1", 5000, false] },
    { name: "seekAbsolute", args: ["session-1", 1500, true] },
    { name: "setMuted", args: ["session-1", true] },
    { name: "setRate", args: ["session-1", 1.5] },
    { name: "setEndAction", args: ["session-1", "pause"] },
    { name: "closeSession", args: ["session-1"] },
  ]);
  // And the probe's label followed every dispatch.
  await app.waitFor("text:closed");
});

test("the store's quit hook dispatches PlayerEngine.shutdownNonblocking (headless)", async () => {
  const stubs = bridgeStubs();
  const app = await openProbe(stubs.modules);
  if (app === null) return;
  await app.waitFor("text:sessions: 0");

  await app.press("id:shutdown");
  await app.waitFor("text:shutdown requested");
  expect(stubs.calls).toEqual([{ name: "shutdownNonblocking", args: [] }]);
  // The stand-in answered, so this process's real engine was never marked
  // shutting down: a test file ordered after this one can still open sessions.
  expect(app.texts()).toContain("engine accepting");
});

test("the pump task delivers an engine change to the accessor binding (headless)", async () => {
  const stubs = bridgeStubs();
  const app = await openProbe(stubs.modules);
  if (app === null) return;
  await app.waitFor("text:engine accepting");

  // The store's pump loop: a task on the engine thread that awaits the
  // engine's cross-thread queue and writes the roster signal. Signals are not
  // `Send`, so this is the only sound path from a working thread to TSX.
  await app.press("id:start-pump");
  await app.waitFor("text:pump running");
  const before = revisionOf(app);

  // A real engine change (no session, no libmpv, no latch): `closeAll` bumps
  // the roster revision and notifies the pump queue. The binding reading
  // `roster().revision` must follow without any polling in TSX.
  await app.press("id:close-all");
  await app.waitFor(`text:revision: ${before + 1}`);
  expect(revisionOf(app)).toBe(before + 1);
  expect(app.texts()).toContain("pump running");
  // Nothing went through the quit hook, so the engine still accepts work.
  expect(app.texts()).toContain("engine accepting");
  expect(stubs.calls.some((call) => call.name === "shutdownNonblocking")).toBe(false);
});
