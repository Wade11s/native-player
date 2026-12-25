// Headless-only stand-in test: `open`'s `modules` fakes `player-core`'s
// exports. Under `nsh test --target …` the `modules` option is rejected with
// `ERR_NSH_TEST_UNSUPPORTED`, so this test skips itself there (the cross-mode
// suite in `App.test.tsx` covers the app against the real crate). Run by the
// default `nsh test`; see `docs/DEVELOPMENT.md`.
import { type App, expect, open, test } from "nsh/test";

test("stand-ins replace player-core exports (headless)", async () => {
  let app: App | undefined;
  try {
    app = await open("./App.tsx", {
      platform: "macos",
      width: 1280,
      height: 800,
      modules: {
        "player-core": {
          // A module member's key is "<Export>.<member>": a value takes the
          // export's place, returned at once, synchronously.
          "PlayerCore.version": "0.0.0-test",
        },
      },
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") {
      // On a native target; the stubbed string is proven by this same test
      // in the default headless run.
      return;
    }
    throw error;
  }
  // The stubbed version crossed into the shell: the test is not vacuous.
  expect(app.texts()).toContain("player-core 0.0.0-test");
});
