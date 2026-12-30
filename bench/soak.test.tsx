// A three-minute real-video soak: four local 1080p30 clips decoded by libmpv's
// software renderer into four `gpuView` surfaces, checked to still be playing
// (frames rendered, `time-pos` advanced, no errors) at the end.
//
// Runs only with `NATIVEPLAYER_SOAK=1`: the default `nsh test` (CI) must never
// decode video or touch the GPU. Run it on the dev Mac with:
//
//   NATIVEPLAYER_SOAK=1 nsh test bench/soak.test.tsx --target macos --headless
//
// The gate is the app's own `soak:on` marker (`player-core`'s `BenchPlan`
// reads the environment): a `--target` test file cannot read the environment
// itself, and without the marker this test opens nothing but the empty grid and
// returns. It is a `*.test.tsx` so it can own a test timeout longer than the
// 30 s an entry run's implicit test gets.
import { expect, open, test } from "nsh/test";

/** The measured run inside the app is 15 s; the rest is the soak. */
const SOAK_MS = 175_000;

test(
  "four cells keep playing for three minutes",
  async () => {
    const app = await open("./RenderBenchApp.tsx", { width: 1280, height: 800 });
    try {
      const marker = app.texts().find((text) => text.startsWith("soak:"));
      if (marker !== "soak:on") {
        // Not asked for (a plain `nsh test`): nothing is loaded, nothing plays.
        expect(marker).toBe("soak:off");
        return;
      }
      // The benchmark screen opens four sources; its own 15 s window is the
      // warm-up for the soak.
      await app.press("id:run-per-cell-4");
      await app.wait(SOAK_MS);

      // Still responsive after three minutes, and every stream advanced.
      await app.press("id:report");
      await app.waitFor("text:/SOAK/", { timeout: 15_000 });
      const line = app.texts().find((text) => text.startsWith("SOAK"));
      expect(typeof line).toBe("string");
      const report = JSON.parse(String(line).slice("SOAK ".length)) as {
        count: number;
        elapsedMs: number;
        streams: { id: string; frames: number; fps: number; timePosMs: number; error: string }[];
        errors: string[];
      };

      expect(report.count).toBe(4);
      expect(report.elapsedMs > SOAK_MS).toBe(true);
      expect(report.errors).toEqual([]);
      for (const stream of report.streams) {
        // ~30 fps for three minutes: a stalled stream cannot reach this
        // (4 000 frames is 22.8 fps averaged over 175 s).
        expect(stream.frames > 4_000).toBe(true);
        // `loop-file=inf` restarts the 30 s clip, so `time-pos` is inside the
        // clip and the loop kept it playing rather than ending the file.
        expect(stream.timePosMs > 0).toBe(true);
        expect(stream.timePosMs < 31_000).toBe(true);
        expect(stream.error).toBe("");
      }
      await app.screenshot(".nsh/bench/soak-4cells-3min.png");
    } finally {
      app.dispose();
    }
  },
  240_000,
);
