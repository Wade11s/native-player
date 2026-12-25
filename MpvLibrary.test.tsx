// The libmpv diagnostics module crosses the Rust → TSX bridge (P0.2).
//
// This test must pass on machines WITHOUT libmpv (GitHub's macOS runners have
// no Homebrew mpv), so it asserts the *shape and consistency* of the status
// rather than requiring a library: a machine without one reports a structured
// `missing`/`wont_load` error, never a thrown exception.
import { expect, test } from "nsh/test";
import { MpvLibrary } from "player-core";

// `player-core`'s functions are callable from a test file in a headless run;
// under `--target` NSH runs them inside the app's module instance instead and
// rejects direct calls (this file opens no app, so there is nothing to drive).
// Skip exactly that documented limitation and let every other failure through.
function inHeadless<T>(call: () => T): T | null {
  try {
    return call();
  } catch (error) {
    if (String(error).includes("not available in the test file under --target")) {
      return null;
    }
    throw error;
  }
}

test("the libmpv module reports the required client API version", () => {
  const required = inHeadless(() => MpvLibrary.requiredClientApi());
  if (required === null) return;
  expect(required).toBe("2.2");
});

test("locate returns a structured status without loading libmpv", () => {
  const status = inHeadless(() => MpvLibrary.locate());
  if (status === null) return;
  expect(typeof status.found).toBe("boolean");
  expect(typeof status.path).toBe("string");
  expect(typeof status.errorKind).toBe("string");
  if (status.found) {
    // Located but not loaded: no client API version yet.
    expect(status.clientApiVersion).toBe(0);
    expect(status.source.length > 0).toBe(true);
  } else {
    // CI: no libmpv anywhere, with a diagnostic that names what was tried.
    expect(status.errorKind.length > 0).toBe(true);
    expect(status.error.length > 0).toBe(true);
  }
});

test("probe reports versions or a structured load problem", () => {
  const status = inHeadless(() => MpvLibrary.probe());
  if (status === null) return;
  expect(typeof status.found).toBe("boolean");
  if (status.found) {
    // The dev machine and release bundle: a real client API version and a
    // human readable mpv build string.
    expect(status.clientApiVersion > 0).toBe(true);
    expect(status.clientApi.length > 0).toBe(true);
    expect(status.version.length > 0).toBe(true);
    expect(status.error.length).toBe(0);
  } else {
    expect(status.errorKind.length > 0).toBe(true);
    expect(status.clientApiVersion).toBe(0);
  }
});
