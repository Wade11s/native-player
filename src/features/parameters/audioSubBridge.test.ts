// The `AudioSubParams` bridge (P2.2, issue #17): the pure Rust side TSX calls.
//
// Cross-mode by design, with the same honest limit as `ActionCommands.test.ts`:
// under plain headless `nsh test` the module member is callable from the test
// file; under `--target macos --headless` it runs in the host process, so this
// file skips itself. The planning rules are covered exhaustively by
// `cargo test`; this proves the bridge and the JSON the controller reads.
import { expect, test } from "nsh/test";
import { AudioSubParams } from "player-core";
import { bridgeAvailable, rustParametersBridge } from "./audioSubBridge";
import { defaultParams } from "./parametersController";

test("the bridge lists upstream's presets, bands and encodings", () => {
  if (!bridgeAvailable()) return;
  const catalog = rustParametersBridge().catalog();
  expect(catalog.presets.length).toBe(18);
  expect(catalog.presets[13].key).toBe("rock");
  expect(catalog.presets[13].preamp).toBe(-7);
  expect(catalog.bandLabels.length).toBe(10);
  expect(catalog.encodings.length).toBe(41);
  expect(catalog.audioDelay.minMs).toBe(-60_000);
  expect(catalog.audioDelay.stepMs).toBe(50);
  expect(catalog.subtitleDelay.maxMs).toBe(300_000);
});

test("a delay action answers the new state and the seconds command", () => {
  if (!bridgeAvailable()) return;
  const bridge = rustParametersBridge();
  const handle = bridge.create(defaultParams());
  const report = bridge.action(handle, { type: "audioDelayStep", deltaMs: 500 });
  expect(report.ok).toBe(true);
  expect(report.state?.audioDelayMs).toBe(500);
  expect(report.commands).toEqual([
    { op: "set", name: "audio-delay", value: "0.5" },
  ]);
  bridge.destroy(handle);
});

test("an unknown handle is an answer, not a throw", () => {
  if (!bridgeAvailable()) return;
  const bridge = rustParametersBridge();
  expect(bridge.state("nope")).toBeNull();
  const report = bridge.execute("nope", []);
  expect(report.ok).toBe(false);
  expect(report.error).toBe("unknown session");
});

test("the effect validator answers Pydantic's ranges", () => {
  if (!bridgeAvailable()) return;
  const tooHigh = JSON.parse(
    AudioSubParams.validateEffects(
      JSON.stringify({ eq_preamp: 9, eq_bands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] }),
    ),
  ) as { ok: boolean; errors: { kind: string; loc: string[] }[] };
  expect(tooHigh.ok).toBe(false);
  expect(tooHigh.errors[0].kind).toBe("less_than_equal");
  expect(tooHigh.errors[0].loc).toEqual(["eq_preamp"]);

  const fine = JSON.parse(
    AudioSubParams.validateEffects(
      JSON.stringify({ eq_preamp: 8, eq_bands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] }),
    ),
  ) as { ok: boolean };
  expect(fine.ok).toBe(true);
});
