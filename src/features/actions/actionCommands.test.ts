// The `ActionCommands` bridge (P1.7, issue #13): the pure Rust side TSX calls.
//
// Cross-mode by design, with the same honest limit as `PlaylistCodec.test.tsx`:
// under plain headless `nsh test` the module member is callable from the test
// file; under `--target macos --headless` it runs in the host process, so this
// file skips itself. The reducers themselves are covered exhaustively by
// `cargo test`; this proves the bridge and the JSON shapes the store reads.
import { expect, test } from "nsh/test";
import { ActionCommands } from "player-core";

const TARGET_ONLY_ERROR = "is not available in the test file under --target";

/** Whether this is a pure headless run where the module is callable. */
function moduleReachable(): boolean {
  try {
    ActionCommands.isMouseSequence("Click");
    return true;
  } catch (error) {
    expect(String(error)).toContain(TARGET_ONLY_ERROR);
    return false;
  }
}

test("the active-cell reducer answers the store's wire state", () => {
  if (!moduleReachable()) return;

  const empty = {
    activeId: null,
    previousId: null,
    order: [] as string[],
    hasVideo: {} as Record<string, boolean>,
  };

  const start = JSON.parse(
    ActionCommands.activeCellReduce(
      JSON.stringify(empty),
      JSON.stringify({ type: "setCells", order: ["a", "b"], videos: ["a", "b"] }),
    ),
  ) as { ok: boolean; state: typeof empty };
  expect(start.ok).toBe(true);

  const pressed = JSON.parse(
    ActionCommands.activeCellReduce(
      JSON.stringify(start.state),
      JSON.stringify({ type: "press", id: "b" }),
    ),
  ) as { ok: boolean; state: typeof empty };
  expect(pressed.state.activeId).toBe("b");

  const closed = JSON.parse(
    ActionCommands.activeCellReduce(
      JSON.stringify(pressed.state),
      JSON.stringify({ type: "closed", id: "b" }),
    ),
  ) as { ok: boolean; state: typeof empty };
  expect(closed.state.activeId).toBe("a");
  expect(closed.state.hasVideo.b).toBe(false);

  const refused = JSON.parse(
    ActionCommands.activeCellReduce("not json", "{}"),
  ) as { ok: boolean; error?: string };
  expect(refused.ok).toBe(false);
  expect(typeof refused.error).toBe("string");
});

test("the bridge classifies mouse sequences and reports the seek steps", () => {
  if (!moduleReachable()) return;

  for (const mouse of ["Click", "Double Click", "Ctrl+Wheel-Up", "Middle-Drag", "Hold Shift"]) {
    expect(ActionCommands.isMouseSequence(mouse)).toBe(true);
  }
  for (const keyboard of ["Ctrl+Space", "Space", "mod+right", "F6"]) {
    expect(ActionCommands.isMouseSequence(keyboard)).toBe(false);
  }

  const steps = JSON.parse(ActionCommands.seekSteps()) as {
    ok: boolean;
    steps: { slot: string; seconds: number; milliseconds: number; label: string }[];
  };
  expect(steps.ok).toBe(true);
  expect(steps.steps.map((step) => step.label)).toEqual(["5s", "15s", "30s"]);
  expect(ActionCommands.seekDeltaMs("medium", -1)).toBe(-15000);
  expect(ActionCommands.seekDeltaMs("nope", 1)).toBe(0);
  expect(ActionCommands.nextRate(1, 1)).toBe(1.1);
  expect(ActionCommands.nextVolumePercent(50, 1, 150)).toBe(55);
});

test("the bridge evaluates an upstream action entry", () => {
  if (!moduleReachable()) return;

  const answer = JSON.parse(
    ActionCommands.evaluateAction(
      JSON.stringify({
        show_if: "is_active_pausable",
        toggle: ["is_active_param_set_to", "is_paused", false],
      }),
      JSON.stringify({
        flags: { is_active_pausable: true },
        params: { is_paused: false },
      }),
    ),
  ) as { ok: boolean; shown: boolean; enabled: boolean; checked: boolean | null };

  expect(answer.ok).toBe(true);
  expect(answer.shown).toBe(true);
  expect(answer.enabled).toBe(true);
  expect(answer.checked).toBe(true);
});
