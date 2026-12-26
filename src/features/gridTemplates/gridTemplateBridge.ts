// The bridge to `player-core`'s `GridTemplates` module (P3.2, issue #26).
//
// The module is **stateless and JSON in, JSON out**: one request object, one
// result object. That is what makes it testable — a headless test drives the
// real compiled Rust with a session it made up, and the shell decides what to
// do with the answer — and it is why no handle, no engine and no settings store
// is involved here.
//
// Two things this port does **not** do, by design (ADR `0025`):
//
// - **it asks nobody.** A result with `pending` is a question the command
//   stopped at; the controller shows it and calls the same method again with
//   the answer. Nothing is half-applied while a dialog is up.
// - **it changes nothing outside the grid.** `closed` are cells the shell must
//   close, `settings` the playlist values it must save, `session.templates` the
//   user's templates it must store. This file only translates.
//
// Refusals arrive as `{ok:false, error}` (never an exception across the nshm
// boundary), and this port turns them into an `Error` so a controller can show
// one line instead of half a state.

import { GridTemplates } from "player-core";

import type {
  BuiltInTemplate,
  GridCommandResult,
  GridSession,
  GridStateView,
  GridTemplateShape,
  OwnTemplate,
} from "./types";

/**
 * The `player-core` `GridTemplates` members this bridge uses, as plain
 * signatures. The generated module satisfies them; a test passes a recording
 * object of its own, so the JSON translation is tested without the module.
 */
export interface GridTemplatesModule {
  builtInTemplates(): string;
  templateGeometry(requestJson: string): string;
  snapshot(requestJson: string): string;
  canResizeFixed(requestJson: string): string;
  canSetSpan(requestJson: string): string;
  applyTemplate(requestJson: string): string;
  setSpan(requestJson: string): string;
  placeCell(requestJson: string): string;
  stepCell(requestJson: string): string;
  resetSizes(requestJson: string): string;
  resizeFixed(requestJson: string): string;
  resizeFixedInternal(requestJson: string): string;
  saveTemplate(requestJson: string): string;
  deleteTemplate(requestJson: string): string;
  deleteAllTemplates(requestJson: string): string;
  newTemplateName(requestJson: string): string;
  validateTemplates(requestJson: string): string;
  templateLabel(requestJson: string): string;
}

/** What a command asks for: the session, plus whatever that command needs. */
export interface TemplateRequest {
  session: GridSession;
  name?: string | null;
  index?: number;
  template?: GridTemplateShape;
  video_id?: string;
  row?: number;
  col?: number;
  rowspan?: number;
  colspan?: number;
  step?: string;
  rows?: number;
  cols?: number;
  preallocate?: boolean;
  /** The answer to a prompt: `null` (or absent) to be asked, `true`/`false` to
   * go on or not. */
  confirm?: boolean | null;
}

/** How a span could be made, and what it is now. */
export interface SpanAnswer {
  can: boolean;
  span: [number, number] | null;
  room: { rows: number; cols: number };
}

/** The name a save would suggest. */
export interface TemplateNameAnswer {
  name: string | null;
  canSave: boolean;
}

/**
 * Everything the UI needs from the rules. The Rust module is one
 * implementation, a recording wrapper in a test is another.
 */
export interface GridTemplatePort {
  /** The six built-in presets, in upstream's order. */
  builtIns(): BuiltInTemplate[];
  /** What the session's grid is, and what can be done with it. */
  state(session: GridSession): GridStateView;
  /** A Fixed grid made a template: a built-in by name, one of the user's by
   * index, or one handed in whole. */
  applyTemplate(request: TemplateRequest): GridCommandResult;
  /** A video's cell made this span (a merge, a split, or a size). */
  setSpan(request: TemplateRequest): GridCommandResult;
  /** A video's cell moved or resized. */
  placeCell(request: TemplateRequest): GridCommandResult;
  /** A video's cell made a step bigger or smaller. */
  stepCell(request: TemplateRequest): GridCommandResult;
  /** Every video back to one cell. */
  resetSizes(session: GridSession): GridCommandResult;
  /** The Fixed grid resized, refusing rather than closing a video. */
  resizeFixed(request: TemplateRequest): GridCommandResult;
  /** The Fixed grid resized, asking before a video is closed. */
  resizeFixedInternal(request: TemplateRequest): GridCommandResult;
  /** The grid saved as a template under `name`. */
  saveTemplate(request: TemplateRequest): GridCommandResult;
  /** The template at `index` deleted. */
  deleteTemplate(request: TemplateRequest): GridCommandResult;
  /** Every template of the user's deleted. */
  deleteAllTemplates(request: TemplateRequest): GridCommandResult;
  /** Whether the Fixed grid can be this size with no video closed. */
  canResizeFixed(session: GridSession, rows: number, cols: number): boolean;
  /** Whether a video's cell could be made this span, without changing it. */
  canSetSpan(
    session: GridSession,
    videoId: string,
    rowspan: number,
    colspan: number,
  ): SpanAnswer;
  /** The name `Save as Template…` would suggest. */
  newTemplateName(session: GridSession): TemplateNameAnswer;
  /** Upstream's `model_validate` for a stored templates array. Throws on a
   * value that is not one. */
  validateTemplates(templates: unknown): OwnTemplate[];
  /** A one-line description of a template, for a menu or a row. */
  label(template: GridTemplateShape): string;
}

/** Parse one answer, or throw the refusal's own words. */
function parseAnswer<T extends { ok: boolean; error?: string }>(text: string, what: string): T {
  let answer: T;
  try {
    answer = JSON.parse(text) as T;
  } catch (error) {
    throw new Error(`${what}: the answer is not JSON (${String(error)})`);
  }
  if (answer.ok !== true) {
    throw new Error(`${what}: ${answer.error ?? "the module refused it"}`);
  }
  return answer;
}

function parseState(text: string, what: string): GridStateView {
  const answer = parseAnswer<{ ok: boolean; error?: string; state: GridStateView }>(text, what);
  return answer.state;
}

function parseResult(text: string, what: string): GridCommandResult {
  return parseAnswer<GridCommandResult>(text, what);
}

/** The production port: the compiled Rust module, called one command at a time. */
export function createRustGridTemplatePort(
  module: GridTemplatesModule = GridTemplates,
): GridTemplatePort {
  return {
    builtIns() {
      const answer = parseAnswer<{ ok: boolean; error?: string; templates: BuiltInTemplate[] }>(
        module.builtInTemplates(),
        "GridTemplates.builtInTemplates",
      );
      return answer.templates;
    },

    state(session) {
      return parseState(module.snapshot(JSON.stringify({ session })), "GridTemplates.snapshot");
    },

    applyTemplate(request) {
      return parseResult(module.applyTemplate(JSON.stringify(request)), "GridTemplates.applyTemplate");
    },

    setSpan(request) {
      return parseResult(module.setSpan(JSON.stringify(request)), "GridTemplates.setSpan");
    },

    placeCell(request) {
      return parseResult(module.placeCell(JSON.stringify(request)), "GridTemplates.placeCell");
    },

    stepCell(request) {
      return parseResult(module.stepCell(JSON.stringify(request)), "GridTemplates.stepCell");
    },

    resetSizes(session) {
      return parseResult(module.resetSizes(JSON.stringify({ session })), "GridTemplates.resetSizes");
    },

    resizeFixed(request) {
      return parseResult(module.resizeFixed(JSON.stringify(request)), "GridTemplates.resizeFixed");
    },

    resizeFixedInternal(request) {
      return parseResult(
        module.resizeFixedInternal(JSON.stringify(request)),
        "GridTemplates.resizeFixedInternal",
      );
    },

    saveTemplate(request) {
      return parseResult(module.saveTemplate(JSON.stringify(request)), "GridTemplates.saveTemplate");
    },

    deleteTemplate(request) {
      return parseResult(
        module.deleteTemplate(JSON.stringify(request)),
        "GridTemplates.deleteTemplate",
      );
    },

    deleteAllTemplates(request) {
      return parseResult(
        module.deleteAllTemplates(JSON.stringify(request)),
        "GridTemplates.deleteAllTemplates",
      );
    },

    canResizeFixed(session, rows, cols) {
      const answer = parseAnswer<{ ok: boolean; error?: string; can: boolean }>(
        module.canResizeFixed(JSON.stringify({ session, rows, cols })),
        "GridTemplates.canResizeFixed",
      );
      return answer.can;
    },

    canSetSpan(session, videoId, rowspan, colspan) {
      const answer = parseAnswer<{ ok: boolean; error?: string } & SpanAnswer>(
        module.canSetSpan(JSON.stringify({ session, video_id: videoId, rowspan, colspan })),
        "GridTemplates.canSetSpan",
      );
      return { can: answer.can, span: answer.span, room: answer.room };
    },

    newTemplateName(session) {
      const answer = parseAnswer<{ ok: boolean; error?: string; name: string | null; canSave: boolean }>(
        module.newTemplateName(JSON.stringify({ session })),
        "GridTemplates.newTemplateName",
      );
      return { name: answer.name, canSave: answer.canSave };
    },

    validateTemplates(templates) {
      const answer = (() => {
        const text = module.validateTemplates(JSON.stringify({ templates }));
        try {
          return JSON.parse(text) as { ok: boolean; error?: string; templates?: OwnTemplate[] };
        } catch (error) {
          throw new Error(`GridTemplates.validateTemplates: ${String(error)}`);
        }
      })();
      if (answer.ok !== true) {
        throw new Error(`GridTemplates.validateTemplates: ${answer.error ?? "refused"}`);
      }
      return answer.templates ?? [];
    },

    label(template) {
      const answer = parseAnswer<{ ok: boolean; error?: string; label: string }>(
        module.templateLabel(JSON.stringify({ template })),
        "GridTemplates.templateLabel",
      );
      return answer.label;
    },
  };
}

/** The error text of a refused command, for one line in the UI. */
export function refusalText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
