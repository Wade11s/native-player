// The loop and seek feature's public surface (P2.1, issue #16).
//
// The shell composes exactly three things from here:
//
// ```tsx
// const controller = createLoopController({ port: createRustLoopSeekPort(), sessionId });
// controller.attach();                       // on the session's mount
// <LoopSeekBar controller={controller} />;   // in the cell's transport
// const engine = { ...engineActionAdapter, ...createLoopSeekActionEngine({ port }) };
// ```
//
// `dispose()` on the session's unmount detaches the Rust runtime and stops its
// timer worker; `Application.on("quit")` calls `LoopSeek.detachAll()`.

export {
  createLoopSeekActionEngine,
  type LoopSeekActionDeps,
  type LoopSeekActionEngine,
} from "./actionEngineAdapter";
export { createRustLoopSeekPort, type LoopSeekModule } from "./bridge";
export { LoopSeekBar, type LoopSeekBarProps } from "./LoopSeekBar";
export {
  createLoopController,
  INITIAL_LOOP_STATE,
  type LoopController,
  type LoopControllerDeps,
} from "./loopController";
export {
  createMemoryLoopPort,
  type MemoryLoopPort,
  type RecordedSeek,
  type RecordedShift,
} from "./memoryLoopPort";
export {
  durationFor,
  formatLoopTime,
  isLoopRangeValid,
  loopRangeFractions,
  seekAimForActionId,
  seekAimForCommand,
  seekAimForCommandOrExact,
  type LoopEvent,
  type LoopSeekPort,
  type LoopState,
  type ObserveResult,
  type SeekAimName,
  type SeekPrecisionName,
  type SeekShiftResult,
  type StepOutcome,
} from "./types";
