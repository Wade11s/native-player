// Default-shortcut parity against the committed upstream oracle (P1.7, issue
// #13).
//
// The oracle (`ext/player-core/tests/fixtures/actions/upstream_actions.json`,
// 606 actions) is embedded in `player-core` and summarized by
// `ActionCommands.keymapOracle()`: each upstream action's keyboard chords,
// with mouse sequences and media keys filtered out by the Rust port of
// `utils/keymap.py`. This test checks every manifest entry that names an
// upstream action:
//
// - a non-deviating entry's `defaultKey` is exactly `toNshKeystroke(first
//   upstream keyboard chord)`;
// - a documented `KEYMAP_DEVIATIONS` entry departs from the upstream chord,
//   and that upstream chord still exists in the oracle;
// - an entry with no default key really has no upstream keyboard chord.
//
// The module is reachable from a pure headless test file only; under
// `--target` it runs in the app, so this test skips itself the same honest
// way `PlaylistCodec.test.tsx` does (the Rust side is covered by
// `cargo test` either way).
import { expect, test } from "nsh/test";
import { ActionCommands } from "player-core";
import { ACTIONS, KEYMAP_DEVIATIONS } from "../../runtime/actions";
import { toNshKeystroke } from "../../runtime/actionTypes";

interface OracleEntry {
  title: unknown;
  keyboardKeys: string[];
}

interface OracleSummary {
  upstreamCommit: string;
  actionCount: number;
  evalErrorCount: number;
  actions: Record<string, OracleEntry>;
}

const TARGET_ONLY_ERROR = "is not available in the test file under --target";

/** The oracle summary, or `null` in a target test file. */
function oracleSummary(): OracleSummary | null {
  try {
    const parsed = JSON.parse(ActionCommands.keymapOracle()) as OracleSummary & {
      ok?: boolean;
      error?: string;
    };
    if (parsed.ok !== true) throw new Error(parsed.error ?? "the oracle was refused");
    return parsed;
  } catch (error) {
    if (String(error).includes(TARGET_ONLY_ERROR)) return null;
    throw error;
  }
}

test("every manifest entry mirrors a real upstream action and shortcut", () => {
  const oracle = oracleSummary();
  if (oracle === null) return;

  expect(oracle.upstreamCommit).toBe("0d395209d6a59a98c64019ab0fbe92d147602f83");
  expect(oracle.actionCount).toBe(606);
  expect(oracle.evalErrorCount).toBe(0);
  expect(Object.keys(oracle.actions).length).toBe(606);

  let exact = 0;
  let deviations = 0;
  let upstreamless = 0;
  let noUpstreamChord = 0;

  for (const def of ACTIONS) {
    if (def.upstreamKey === undefined) {
      upstreamless += 1;
      continue;
    }

    const upstream = oracle.actions[def.upstreamKey];
    expect(upstream !== undefined).toBe(true);
    if (upstream === undefined) continue;

    // Every chord the oracle calls a keyboard key must be expressible in
    // NSH's grammar: this catches an upstream key shape the normalizer
    // silently mishandles, not only the ones the manifest uses.
    for (const chord of upstream.keyboardKeys) {
      const translated = toNshKeystroke(chord);
      expect(translated.length).toBeGreaterThan(0);
      expect(translated.includes("undefined")).toBe(false);
    }

    const deviation = KEYMAP_DEVIATIONS[def.id];

    if (deviation !== undefined) {
      expect(deviation.length).toBeGreaterThan(10);
      if (upstream.keyboardKeys.length > 0) {
        // A departing entry really departs: the translated upstream chord is
        // not what the manifest binds (About is the no-shortcut App item).
        const upstreamKey = toNshKeystroke(upstream.keyboardKeys[0]);
        if (def.defaultKey !== undefined) {
          expect(upstreamKey === def.defaultKey).toBe(false);
        }
      } else {
        // A documented addition where upstream has no chord at all.
        expect(def.defaultKey !== undefined).toBe(true);
      }
      deviations += 1;
      continue;
    }

    if (def.defaultKey === undefined) {
      // Mapped to an upstream action that has no keyboard chord, and no local invention.
      expect(upstream.keyboardKeys).toEqual([]);
      noUpstreamChord += 1;
      continue;
    }

    expect(upstream.keyboardKeys.length).toBeGreaterThan(0);
    expect(toNshKeystroke(upstream.keyboardKeys[0])).toBe(def.defaultKey);
    exact += 1;
  }

  // Exact partition of the 102-entry manifest:
  // 22 exact chord matches + 7 documented deviations + 51 upstream-named entries
  // with no keyboard chord = 80 upstream-mapped entries, plus 22 local-only entries.
  expect(exact).toBe(22);
  expect(deviations).toBe(7);
  expect(Object.keys(KEYMAP_DEVIATIONS).length).toBe(7);
  expect(noUpstreamChord).toBe(51);
  expect(upstreamless).toBe(22);
  expect(exact + deviations + noUpstreamChord + upstreamless).toBe(ACTIONS.length);
  expect(ACTIONS.length).toBe(102);
});

test("the documented deviations cover the exact upstream actions intended", () => {
  const oracle = oracleSummary();
  if (oracle === null) return;

  const expected: Record<string, string> = {
    "file.openFiles": "Add - Files",
    "file.openFolder": "Add - Folder",
    "file.openPlaylist": "Open Playlist",
    "file.settings": "Settings",
    "file.about": "About",
    "file.quit": "Quit",
    "playback.playPause": "Play / Pause",
  };

  expect(Object.keys(KEYMAP_DEVIATIONS).sort()).toEqual(Object.keys(expected).sort());

  for (const [id, upstreamName] of Object.entries(expected)) {
    const def = ACTIONS.find((action) => action.id === id);
    expect(def !== undefined).toBe(true);
    expect(def?.upstreamKey).toBe(upstreamName);
    expect(oracle.actions[upstreamName] !== undefined).toBe(true);
  }
});
