// The sync feature's pure formatting and arithmetic (P2.4, issue #19).
//
// These are ports of upstream's own helpers: `offset_txt`/`timestamp_txt`
// (`utils/time_txt.py:121-159`) and `seek_step_ms`/`seek_step_txt`
// (`utils/step_sizes.py:34-62`). The bridge is the authority in production
// (`Sync.offsetText`/`Sync.seekStepMs`, asserted in `syncBridge.test.ts`); this
// file proves the fallback the dialog uses before a bridge call and the exact
// strings a user sees.

import { expect, test } from "nsh/test";

import {
  clampOffset,
  formatSeekStep,
  MAX_OFFSET_MS,
  offsetText,
  seekStepMs,
  sharedTimeOf,
  stepMsFor,
  timeText,
  type SyncCellState,
} from "./types";

test("an offset reads signed, with milliseconds only when there are some", () => {
  const cases: [number, string][] = [
    [0, "0:00"],
    [3000, "+0:03"],
    [-3000, "-0:03"],
    [60000, "+1:00"],
    [-60000, "-1:00"],
    [100, "+0:00.100"],
    [-100, "-0:00.100"],
    [250, "+0:00.250"],
    [86_399_999, "+23:59:59.999"],
  ];
  for (const [offsetMs, text] of cases) {
    expect(offsetText(offsetMs)).toBe(text);
  }
  expect(offsetText(Number.NaN)).toBe("0:00");
});

test("the signs follow the shared-time convention", () => {
  // shared_time(t) = t - offset, and target = shared + own offset: a follower
  // at -3000 is at 7000 when the leader is at 10000.
  const follower: SyncCellState = {
    cell: "b",
    sessionId: "b",
    syncOffsetMs: -3000,
    offsetTxt: "-0:03",
    hold: null,
    isHeld: false,
    isPausedAfter: true,
    isPaused: false,
    isInitialized: true,
    durationMs: 30_000,
    positionMs: 7000,
    rate: 1,
  };
  expect(sharedTimeOf(follower)).toBe(10_000);
});

test("a moment reads 0:02, 1:02 or 1:02:03", () => {
  expect(timeText(0)).toBe("0:00");
  expect(timeText(2000)).toBe("0:02");
  expect(timeText(62_000)).toBe("01:02");
  expect(timeText(3_723_000)).toBe("01:02:03");
  // The `d` branch Rust's `get_time_txt` writes (`control.rs`, upstream
  // `utils/time_txt.py:8-30`): `Nd ` before the clock, and the clock still
  // switches on what is left of the day.
  expect(timeText(86_400_000)).toBe("1d 0:00");
  expect(timeText(86_400_000 + 5000)).toBe("1d 0:05");
  expect(timeText(86_400_000 + 90_000)).toBe("1d 01:30");
  expect(timeText(2 * 86_400_000 + 3_723_000)).toBe("2d 01:02:03");
  // The last millisecond before a day is still the day's own clock.
  expect(timeText(86_399_000)).toBe("23:59:59");
});

test("a seek step reads 250ms, 1.5s, 1m 30s or 1h", () => {
  expect(formatSeekStep(250)).toBe("250ms");
  expect(formatSeekStep(1500)).toBe("1.5s");
  expect(formatSeekStep(5000)).toBe("5s");
  expect(formatSeekStep(90_000)).toBe("1m 30s");
  expect(formatSeekStep(3_600_000)).toBe("1h");
});

test("seconds become milliseconds with Python's half-to-even rounding", () => {
  expect(seekStepMs(5)).toBe(5000);
  expect(seekStepMs(1.5)).toBe(1500);
  expect(seekStepMs(0.25)).toBe(250);
  // 0.0005 s = 0.5 ms: half to even gives 0, half-up would give 1.
  expect(seekStepMs(0.0005)).toBe(0);
  expect(seekStepMs(0.0015)).toBe(2);
  expect(seekStepMs(0.0025)).toBe(2);
  expect(stepMsFor({ ...defaultConfig(), seekSteps: { shortS: 1.5, mediumS: 15, longS: 30 } }, "short")).toBe(1500);
});

test("an offset is clamped to the upstream maximum both ways", () => {
  expect(MAX_OFFSET_MS).toBe(86_399_999);
  expect(clampOffset(99_999_999)).toBe(MAX_OFFSET_MS);
  expect(clampOffset(-99_999_999)).toBe(-MAX_OFFSET_MS);
  expect(clampOffset(1234.4)).toBe(1234);
});

function defaultConfig() {
  return {
    seekSyncMode: "disabled" as const,
    viewSync: false,
    pauseSync: false,
    rateSync: false,
    seekSteps: { shortS: 5, mediumS: 15, longS: 30 },
  };
}
