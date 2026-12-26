// The keymap store: the one owner of the persisted overrides, the effective
// map, conflicts, and the live binding's lifecycle (P3.3, issue #27).
//
// Design, and why (ADR `0019` records the long form):
//
// - **One flat map, one settings key.** Every shortcut and gesture override
//   lives in `player/keymap` as `{ actionId | "gesture:*" : string[] }` — the
//   exact shape of upstream `models/keymap_overrides.py` (`KeymapOverrides`),
//   which `#15`'s `Kind::Keymap` validator accepts as any object of string
//   arrays (an empty array included). One writer, one reader, no second
//   source of truth.
// - **Sparse storage.** Only entries that differ from `localDefaults()` are
//   persisted (`sparseOverrides`), so a hand-edited removal of a line means
//   "back to the default", and an unmodified install writes `{}`.
// - **One live binding.** `applyLive()` binds through the injected
//   `KeymapBindingPort` (`./shortcutBindings.ts`). The recorder suspends it for
//   the whole time the dialog is open (`beginRecording`/`endRecording` with a
//   depth counter), so a recorded `space` never pauses the Active Cell.
// - **Pure.** No `nsh` import: tests drive it with the in-memory settings port
//   and a recording binding port, and the persistent round-trip is proved
//   against the real Rust store in `keymapStore.test.ts`.

import type { SettingsPort } from "../settings";
import { toNshKeystroke } from "../../runtime/actionTypes";
import type { ActionContext } from "../../runtime/actionTypes";
import {
  canonicalizeKeymapInput,
  categoryTitle,
  isKeymappedAction,
  KEYMAP_FILE_FORMAT,
  KEYMAP_FILE_VERSION,
  KEYMAP_SETTING_KEY,
  localDefaults,
  REOPEN_CLOSED_VIDEO_ID,
  shortcutCatalog,
  toCanonicalQt,
  type ShortcutCatalogEntry,
} from "./canonicalMap";
import {
  fitShortcuts,
  isMouseSequence,
  normalizeShortcuts,
  type Keymap,
  type KeymapRules,
  type SparseOverrides,
  createKeymapRules,
  GESTURES,
} from "./keymapRules";
import type { KeymapBindingPort } from "./shortcutBindings";

/** How a row is filtered by kind. */
export type KeymapRowKindFilter = "all" | "keyboard" | "gesture";

/** The search/filter the editor's controls feed. */
export interface KeymapFilter {
  /** Case-insensitive substring of the title, id, category or binding. */
  query?: string;
  /** A `SHORTCUT_CATEGORIES` value, or `"all"`. */
  category?: string;
  /** Show only rows whose bindings differ from the defaults. */
  onlyOverridden?: boolean;
  /** Which rows: every one, the shortcuts' or the gestures'. */
  kind?: KeymapRowKindFilter;
}

/** One action sharing a chord with the row. */
export interface KeymapConflict {
  /** The other action's (or gesture's) id. */
  actionId: string;
  /** Its English title. */
  title: string;
  /** Whether the chord is one of the other's defaults. */
  isDefault: boolean;
}

/** One row of the editor: static catalog data plus the live bindings. */
export interface KeymapRow {
  id: string;
  kind: ShortcutCatalogEntry["kind"];
  title: string;
  category: string;
  /** The English category label (search and the filter read it). */
  categoryTitle: string;
  upstreamKey?: string;
  /** The effective bindings, canonical Qt text. */
  bindings: string[];
  /** The same, as the labels the UI shows (`⌘⇧T`, `Ctrl+Drag`). */
  bindingLabels: string[];
  /** Its default bindings, canonical Qt text. */
  defaultBindings: string[];
  /** Whether the user changed it (the sparse overrides hold it). */
  isOverridden: boolean;
  /** Its first binding, or `null`. */
  primaryBinding: string | null;
  /** Whether the macOS menu bar also owns the shortcut (ADR `0011`). */
  menuOwned: boolean;
  /** Whether the editor may change it. */
  editable: boolean;
  /** Why not, when it may not. */
  readOnlyReason?: string;
  /** The macOS menu's own shortcut (`keystrokeLabel` text) when menu-owned. */
  menuShortcutLabel?: string;
  /** How many shortcuts it may hold. */
  maxBindings: number;
  /** The other actions holding any of its chords, de-duplicated. */
  conflicts: KeymapConflict[];
  /** The same, per chord. */
  bindingConflicts: Record<string, KeymapConflict[]>;
}

/** What a candidate shortcut would do. */
export interface RecordCandidateResult {
  ok: boolean;
  /** Why not: not a shortcut at all, or not one this target accepts. */
  reason?: "not-a-shortcut" | "not-allowed";
  /** The canonical candidate. */
  candidate?: string;
  /** Clean, or already owned by another action. */
  status?: "clean" | "conflict";
  /** The actions that already hold it. */
  conflicts?: KeymapConflict[];
}

/** How a decided assignment resolves another owner's claim. */
export type AssignmentResolution = "reassign" | "keepBoth" | "auto" | "cancel";

/** The result of a store operation. */
export interface AssignmentResult {
  ok: boolean;
  /** Why it did not apply. */
  reason?: "not-a-shortcut" | "not-allowed" | "cancelled" | "write-failed";
  /** A readable sentence for a banner (`reason: "write-failed"`). */
  error?: string;
  /** The strings `fitShortcuts` would not keep for this target. */
  rejected?: string[];
  /** The persisted sparse overrides after the operation. */
  overrides?: SparseOverrides;
  /** The effective map after the operation. */
  effective?: Keymap;
  /** The actions the "reassign" resolution took a chord from. */
  reassignedFrom?: string[];
  /** Chords upstream's dedupe gave to another action anyway ("keep both"). */
  lostChords?: { chord: string; ownerActionId: string }[];
}

/** The import's answer. */
export interface KeymapImportResult {
  ok: boolean;
  error?: string;
  /** Keys the file held that nothing local matches. */
  unknownKeys?: string[];
  /** Values that could not be read, with the reason. */
  dropped?: string[];
  overrides?: SparseOverrides;
  effective?: Keymap;
}

/** A mouse chord and who owns it (the Wheel/Click quick-map panel). */
export interface MouseBindingRow {
  chord: string;
  ownerId: string | null;
  ownerTitle: string;
}

/** What the store needs from its surroundings. */
export interface KeymapStoreDeps {
  /** The settings port (the in-memory one in tests). */
  port: SettingsPort;
  /** The handle of the open store (`port.create(dataDir)`). */
  handle: string;
  /** The rules over the local action registry (defaults to the local set). */
  rules?: KeymapRules;
  /** The live binding, when this store owns one. */
  binding?: KeymapBindingPort;
  /** The dispatch context the live binding runs actions against. */
  dispatchContext?: () => ActionContext;
  /** Run the extra `Reopen Closed Video` (the shell's closed-video store). */
  reopenClosedVideo?: () => void;
  /** Whether writes and `load()` rebind the live keymap (default `false`). */
  autoApplyBindings?: boolean;
  /** The label formatter for a canonical **Qt** chord (`qtChordLabel` over
   * `keystrokeLabel` in the app). */
  labelOf?: (chord: string) => string;
  /** The catalog to list (defaults to `shortcutCatalog()`). */
  catalog?: ShortcutCatalogEntry[];
}

/** The store's public surface. */
export interface KeymapStore {
  /** The persisted sparse overrides (canonical Qt). */
  overrides(): SparseOverrides;
  /** The effective map: local defaults with the overrides applied. */
  effectiveMap(): Keymap;
  /** The rows the editor lists, filtered. */
  rows(filter?: KeymapFilter): KeymapRow[];
  /** What a candidate would do on this target, without writing anything. */
  recordCandidate(actionId: string, shortcut: string): RecordCandidateResult;
  /** Applies a decided assignment (and resolves conflicts as asked). */
  applyAssignment(
    actionId: string,
    shortcuts: readonly string[],
    resolution?: AssignmentResolution,
  ): AssignmentResult;
  /** Adds (or re-points) a mouse sequence on `ownerId`. */
  assignMouseBinding(
    ownerId: string,
    mouseSequence: string,
    resolution?: AssignmentResolution,
  ): AssignmentResult;
  /** Drops `actionId`'s override, so its default applies again. */
  resetAction(actionId: string): AssignmentResult;
  /** Drops every non-gesture override (extras included). */
  resetAllShortcuts(): AssignmentResult;
  /** Drops every `gesture:*` override, restoring upstream's defaults. */
  resetAllGestures(): AssignmentResult;
  /** Drops everything (`player/keymap` becomes `{}`). */
  resetEverything(): AssignmentResult;
  /** Suspends the live binding (the recorder's first call). */
  beginRecording(): void;
  /** Resumes the live binding when the last recorder closes. */
  endRecording(): void;
  /** Whether the recorder holds the binding suspended. */
  isRecording(): boolean;
  /** How many recorders are open (idempotent nesting). */
  recordingDepth(): number;
  /** Binds the current effective map (no-op without a port/context). */
  applyLive(): void;
  /** Re-reads the persisted map (as on app start). */
  load(): void;
  /** The `Export Keymap…` text (format v1, two-space JSON, trailing newline). */
  exportText(): string;
  /** Reads `Export Keymap…` text or a bare `KeymapOverrides` object. */
  importOverrides(raw: unknown): KeymapImportResult;
  /** Parses and imports JSON text. */
  importText(text: string): KeymapImportResult;
  /** The mouse chords in effect, and their owners. */
  mouseBindings(): MouseBindingRow[];
  /** The owner of one mouse chord, `null` when unbound. */
  mouseOwner(chord: string): string | null;
  /** Whether the live binding is currently installed. */
  isBound(): boolean;
  /** How many keystrokes the live binding holds. */
  bindingSize(): number;
  /** Called after every state change; answers the unsubscribe. */
  subscribe(listener: () => void): () => void;
  /** Unbinds and forgets the listeners. */
  dispose(): void;
}

/** The label a binding row shows: `⌘⇧T` for a chord, the sequence itself for a
 * mouse gesture (there is no keystroke label for a drag). */
export function bindingLabel(chord: string, labelOf: (chord: string) => string): string {
  if (isMouseSequence(chord) || chord.startsWith("Hold ")) return chord;
  try {
    return labelOf(chord);
  } catch {
    return chord;
  }
}

/** The text a search matches a binding by: the canonical chord, its NSH
 * keystroke (so `mod+p` finds `⌘P`), and the label (so `⌘` does). */
function bindingSearchText(chord: string, label: string): string {
  const parts = [chord, label];
  if (!isMouseSequence(chord) && !chord.startsWith("Hold ")) {
    try {
      parts.push(toNshKeystroke(chord));
    } catch {
      // A chord with no NSH spelling still matches by its Qt text and label.
    }
  }
  return parts.join(" ").toLowerCase();
}

/** Builds the store over an already-open settings handle. */
export function createKeymapStore(deps: KeymapStoreDeps): KeymapStore {
  const rules = deps.rules ?? createKeymapRules({
    sharesKeys: () => false,
    defaultKeymap: localDefaults,
    hasAction: () => true,
  });
  const defaults = localDefaults();
  const catalog = deps.catalog ?? shortcutCatalog();
  const labelOf = deps.labelOf ?? ((chord: string) => chord);
  const listeners = new Set<() => void>();

  let overrides: SparseOverrides = {};
  let effective: Keymap = rules.mergeKeymap(defaults, overrides);
  let depth = 0;

  const notify = (): void => {
    for (const listener of [...listeners]) listener();
  };

  const setOverrides = (next: SparseOverrides): void => {
    overrides = next;
    effective = rules.mergeKeymap(defaults, next);
    notify();
  };

  const persist = (next: SparseOverrides): AssignmentResult => {
    const mutation = deps.port.set(deps.handle, KEYMAP_SETTING_KEY, next);
    if (!mutation.ok) {
      return {
        ok: false,
        reason: "write-failed",
        error: mutation.error ?? "the settings file refused the keymap",
      };
    }
    setOverrides(next);
    if (deps.autoApplyBindings === true) applyLive();
    return { ok: true, overrides: next, effective };
  };

  const applyLive = (): void => {
    if (deps.binding === undefined) return;
    const ctx = deps.dispatchContext?.();
    if (ctx === undefined) return;
    deps.binding.bind(ctx, effective);
  };

  const entryOf = (id: string): ShortcutCatalogEntry | undefined =>
    catalog.find((entry) => entry.id === id);

  const titleOf = (id: string): string => entryOf(id)?.title ?? id;

  /** The actions other than `id` holding `shortcut`, in the same
   * `(shares_keys, chord)` bucket `dedupeKeymap` would compare. */
  const ownersOf = (map: Keymap, shortcut: string, id: string): string[] => {
    const shared = rules.sharesKeys(id);
    const owners: string[] = [];
    for (const [otherId, chords] of Object.entries(map)) {
      if (otherId === id) continue;
      if (rules.sharesKeys(otherId) !== shared) continue;
      if (!chords.includes(shortcut)) continue;
      owners.push(otherId);
    }
    return owners;
  };

  const conflictsOf = (map: Keymap, shortcut: string, id: string): KeymapConflict[] =>
    ownersOf(map, shortcut, id).map((otherId) => ({
      actionId: otherId,
      title: titleOf(otherId),
      isDefault: (defaults[otherId] ?? []).includes(shortcut),
    }));

  const mouseBindingsOf = (map: Keymap): MouseBindingRow[] => {
    const rows: MouseBindingRow[] = [];
    for (const [ownerId, chords] of Object.entries(map)) {
      for (const chord of chords) {
        if (!isMouseSequence(chord)) continue;
        rows.push({ chord, ownerId, ownerTitle: titleOf(ownerId) });
      }
    }
    return rows.sort((left, right) => left.chord.localeCompare(right.chord));
  };

  const store: KeymapStore = {
    overrides: () => ({ ...overrides }),
    effectiveMap: () => ({ ...effective }),

    rows(filter: KeymapFilter = {}) {
      const query = (filter.query ?? "").trim().toLowerCase();
      const category = filter.category ?? "all";
      const kind = filter.kind ?? "all";
      const duplicates = rules.findDuplicateShortcuts(effective);

      const rows: KeymapRow[] = [];
      for (const entry of catalog) {
        if (kind === "gesture" && entry.kind !== "gesture") continue;
        if (kind === "keyboard" && entry.kind === "gesture") continue;
        if (category !== "all" && entry.category !== category) continue;

        const bindings = effective[entry.id] ?? [];
        const isOverridden = Object.prototype.hasOwnProperty.call(overrides, entry.id);
        if (filter.onlyOverridden === true && !isOverridden) continue;

        const labels = bindings.map((chord) => bindingLabel(chord, labelOf));
        const bindingConflicts: Record<string, KeymapConflict[]> = {};
        const conflicts: KeymapConflict[] = [];
        for (const chord of bindings) {
          if ((duplicates[chord] ?? []).length <= 1) continue;
          const found = conflictsOf(effective, chord, entry.id);
          if (found.length === 0) continue;
          bindingConflicts[chord] = found;
          for (const conflict of found) {
            if (!conflicts.some((seen) => seen.actionId === conflict.actionId)) {
              conflicts.push(conflict);
            }
          }
        }

        const searchText = [
          entry.title,
          entry.upstreamKey ?? "",
          entry.category,
          categoryTitle(entry.category),
          entry.id,
          ...bindings.map((chord, index) => bindingSearchText(chord, labels[index] ?? chord)),
        ]
          .join(" ")
          .toLowerCase();
        if (query !== "" && !searchText.includes(query)) continue;

        rows.push({
          id: entry.id,
          kind: entry.kind,
          title: entry.title,
          category: entry.category,
          categoryTitle: categoryTitle(entry.category),
          upstreamKey: entry.upstreamKey,
          bindings,
          bindingLabels: labels,
          defaultBindings: [...entry.defaultBindings],
          isOverridden,
          primaryBinding: bindings[0] ?? null,
          menuOwned: entry.menuOwned,
          editable: entry.editable,
          readOnlyReason: entry.readOnlyReason,
          menuShortcutLabel:
            entry.menuShortcut === undefined ? undefined : bindingLabel(entry.menuShortcut, labelOf),
          maxBindings: entry.maxBindings,
          conflicts,
          bindingConflicts,
        });
      }

      return rows;
    },

    recordCandidate(actionId, shortcut) {
      const candidate = toCanonicalQt(shortcut);
      if (candidate === null) return { ok: false, reason: "not-a-shortcut" };

      const fitted = fitShortcuts(actionId, [candidate]);
      if (fitted.length === 0) return { ok: false, reason: "not-allowed", candidate };

      const conflicts = conflictsOf(effective, candidate, actionId);
      return {
        ok: true,
        candidate,
        status: conflicts.length === 0 ? "clean" : "conflict",
        conflicts,
      };
    },

    applyAssignment(actionId, shortcuts, resolution = "auto") {
      if (resolution === "cancel") return { ok: false, reason: "cancelled" };

      const normalized = normalizeShortcuts(
        shortcuts
          .map((shortcut) => toCanonicalQt(shortcut))
          .filter((shortcut): shortcut is string => shortcut !== null),
      );
      const fitted = fitShortcuts(actionId, normalized);
      // Exactly the list asked for: a `FIXED` gesture returns its own keys (so
      // anything else is refused), and a hold keeps at most one.
      if (fitted.length !== normalized.length || fitted.some((chord, index) => chord !== normalized[index])) {
        return {
          ok: false,
          reason: "not-allowed",
          rejected: normalized.filter((shortcut) => !fitted.includes(shortcut)),
        };
      }

      const next: Keymap = {};
      for (const [id, chords] of Object.entries(effective)) next[id] = [...chords];
      next[actionId] = fitted;

      const reassignedFrom: string[] = [];
      if (resolution === "reassign") {
        for (const chord of fitted) {
          for (const ownerId of ownersOf(effective, chord, actionId)) {
            next[ownerId] = (next[ownerId] ?? []).filter((held) => held !== chord);
            if (!reassignedFrom.includes(ownerId)) reassignedFrom.push(ownerId);
          }
        }
      }

      const stored = rules.sparseOverrides(next, defaults).toJSON();
      const result = persist(stored);
      if (!result.ok) return result;

      // Honest reporting: upstream's dedupe may still have given a chord to
      // another action (its `(shares_keys, chord)` bucket rule), and the UI
      // says so rather than claiming both are bound.
      const lostChords: { chord: string; ownerActionId: string }[] = [];
      for (const chord of fitted) {
        if ((effective[actionId] ?? []).includes(chord)) continue;
        const owner = Object.keys(effective).find(
          (otherId) => otherId !== actionId && (effective[otherId] ?? []).includes(chord),
        );
        if (owner !== undefined) lostChords.push({ chord, ownerActionId: owner });
      }

      return {
        ...result,
        reassignedFrom: reassignedFrom.length > 0 ? reassignedFrom : undefined,
        lostChords: lostChords.length > 0 ? lostChords : undefined,
      };
    },

    assignMouseBinding(ownerId, mouseSequence, resolution = "auto") {
      const candidate = toCanonicalQt(mouseSequence);
      if (candidate === null || !isMouseSequence(candidate)) {
        return { ok: false, reason: "not-a-shortcut" };
      }
      const current = effective[ownerId] ?? [];
      const next = current.includes(candidate) ? current : [...current, candidate];
      return store.applyAssignment(ownerId, next, resolution);
    },

    resetAction(actionId) {
      if (!Object.prototype.hasOwnProperty.call(overrides, actionId)) {
        return { ok: true, overrides, effective };
      }
      const next: SparseOverrides = { ...overrides };
      delete next[actionId];
      return persist(next);
    },

    resetAllShortcuts() {
      const next: SparseOverrides = {};
      for (const [id, chords] of Object.entries(overrides)) {
        if (Object.prototype.hasOwnProperty.call(GESTURES, id)) next[id] = chords;
      }
      return persist(next);
    },

    resetAllGestures() {
      const next: SparseOverrides = {};
      for (const [id, chords] of Object.entries(overrides)) {
        if (!Object.prototype.hasOwnProperty.call(GESTURES, id)) next[id] = chords;
      }
      return persist(next);
    },

    resetEverything: () => persist({}),

    beginRecording() {
      depth += 1;
      if (depth === 1) {
        deps.binding?.unbind();
        notify();
      }
    },

    endRecording() {
      if (depth === 0) return;
      depth -= 1;
      if (depth === 0) {
        applyLive();
        notify();
      }
    },

    isRecording: () => depth > 0,
    recordingDepth: () => depth,

    applyLive,

    load() {
      const stored = deps.port.keymapOverrides(deps.handle);
      const canonical = canonicalizeKeymapInput(stored);
      if (!canonical.ok) {
        // A file this build cannot read is left alone (it is still what the
        // store holds); the editor starts from the defaults.
        setOverrides({});
        return;
      }
      const merged = rules.mergeKeymap(defaults, canonical.overrides);
      setOverrides(rules.sparseOverrides(merged, defaults).toJSON());
      if (deps.autoApplyBindings === true) applyLive();
    },

    exportText() {
      const document = {
        format: KEYMAP_FILE_FORMAT,
        version: KEYMAP_FILE_VERSION,
        [KEYMAP_SETTING_KEY]: overrides,
      };
      return `${JSON.stringify(document, null, 2)}\n`;
    },

    importOverrides(raw) {
      const payload = keymapPayloadOf(raw);
      if (!payload.ok) {
        return { ok: false, error: payload.error };
      }
      const canonical = canonicalizeKeymapInput(payload.value);
      if (!canonical.ok) {
        return { ok: false, error: canonical.error };
      }

      const merged = rules.mergeKeymap(defaults, canonical.overrides);
      const stored = rules.sparseOverrides(merged, defaults).toJSON();
      const result = persist(stored);
      if (!result.ok) {
        return { ok: false, error: result.error ?? "the settings file refused the keymap" };
      }
      return {
        ok: true,
        unknownKeys: canonical.unknownKeys,
        dropped: canonical.dropped,
        overrides: stored,
        effective,
      };
    },

    importText(text) {
      let parsed: unknown;
      try {
        parsed = JSON.parse(text);
      } catch (error) {
        return { ok: false, error: `not JSON: ${String(error)}` };
      }
      return store.importOverrides(parsed);
    },

    mouseBindings: () => mouseBindingsOf(effective),

    mouseOwner(chord) {
      const normalized = toCanonicalQt(chord);
      if (normalized === null) return null;
      for (const [id, chords] of Object.entries(effective)) {
        if (chords.includes(normalized)) return id;
      }
      return null;
    },

    isBound: () => deps.binding?.isBound() ?? false,
    bindingSize: () => deps.binding?.size() ?? 0,

    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },

    dispose() {
      deps.binding?.unbind();
      listeners.clear();
      depth = 0;
    },
  };

  return store;
}

/** The overrides object inside a file, or the bare map itself. */
function keymapPayloadOf(raw: unknown): { ok: true; value: unknown } | { ok: false; error: string } {
  if (raw === null || typeof raw !== "object" || Array.isArray(raw)) {
    return { ok: false, error: "a keymap file must be a JSON object" };
  }
  const record = raw as Record<string, unknown>;

  if (!("format" in record)) {
    // A bare upstream `KeymapOverrides`: `{ "Play / Pause": ["Ctrl+P"] }`.
    return { ok: true, value: record };
  }

  if (record.format !== KEYMAP_FILE_FORMAT) {
    return {
      ok: false,
      error: `unknown keymap format ${JSON.stringify(record.format)}`,
    };
  }
  if (record.version !== KEYMAP_FILE_VERSION) {
    return {
      ok: false,
      error: `unsupported keymap version ${JSON.stringify(record.version)}`,
    };
  }

  const payload = record[KEYMAP_SETTING_KEY];
  if (payload === undefined) {
    return { ok: false, error: `the file has no "${KEYMAP_SETTING_KEY}" object` };
  }
  return { ok: true, value: payload };
}

/** Whether `defaultKey` is bound by `bindActionKeymap` (re-exported for tests). */
export { isKeymappedAction };
