// Small shared adapters over ports the shell already owns (ADR `0028` §5–§7).
// No test-support imports live here.

import { readFile, writeFile } from "fs/promises";
import { platform } from "nsh";
import { FileDialog, type OpenFileOptions, type SaveFileOptions } from "nsh/desktop";
import { PlayerEngine } from "player-core";

import type { DecodeSessionDriver, ReloadPlanWire, ReloadRunWire, SessionSnapshotWire } from "../decoding";
import type { DecodeControllerDeps } from "../decoding";
import type { SettingsPort } from "../settings/settingsBridge";
import type { PlaylistPanelPort } from "../settings/types";
import type { KeymapFileDialogs } from "../shortcuts/KeymapEditor";
import type { UpdateControllerDeps } from "../updates";

/** Both `DecodeSettingsPort` and `UpdateSettingsPort` use this JSON-text pair. */
export type JsonTextSettingsPort = DecodeControllerDeps["settings"] & UpdateControllerDeps["settings"];

/**
 * Adapt one open `SettingsPort` handle to the JSON-text `get`/`set` contract
 * shared by decoding and update settings (`valueJson` in/out). Using the
 * `SettingsController`'s own handle keeps a single store handle per shell.
 */
export function jsonSettingsPort(port: SettingsPort, handle: string): JsonTextSettingsPort {
  return {
    get(key: string): string | null {
      try {
        const value = port.get(handle, key);
        if (value === undefined || value === null) return null;
        return JSON.stringify(value);
      } catch {
        return null;
      }
    },
    set(key: string, valueJson: string): boolean {
      let value: unknown;
      try {
        value = JSON.parse(valueJson);
      } catch {
        value = valueJson;
      }
      try {
        return port.set(handle, key, value).ok === true;
      } catch {
        return false;
      }
    },
  };
}

/** Adapt `player-core`'s `Panel` methods to the settings session's panel port. */
export function playlistPanelFromPicker(picker: {
  pickPlaylist: (directory?: string | null) => Promise<string[]>;
  savePlaylist: (defaultName: string, directory?: string | null) => Promise<string | null>;
}): PlaylistPanelPort {
  return {
    pickPlaylist: async () => {
      const paths = await picker.pickPlaylist(null);
      return paths.length > 0 ? paths[0] : null;
    },
    savePlaylist: (defaultName: string) => picker.savePlaylist(defaultName, null),
  };
}

/** The subset of `nsh/desktop`'s `FileDialog` used by the shell adapters. */
export interface FileDialogPort {
  openFile(options?: OpenFileOptions | null): Promise<string | null>;
  saveFile(options?: SaveFileOptions | null): Promise<string | null>;
}

/** The subset of `fs/promises` used by keymap export/import. */
export interface TextFileFsPort {
  readFile(path: string, encoding: "utf8"): Promise<string>;
  writeFile(path: string, data: string): Promise<void>;
}

function ensureExtension(path: string, ext: string): string {
  return path.toLowerCase().endsWith(ext.toLowerCase()) ? path : `${path}${ext}`;
}

/**
 * Native Checkup support-bundle save dialog using NSH 0.11+ `FileDialog`.
 *
 * Replaces `Panel.saveSnapshot` (which appended `.png` instead of `.zip`).
 * Returns `null` on cancel and lets dialog rejections propagate so
 * `checkupController.exportBundle()` surfaces real failures.
 */
export function createZipSaveDialog(
  fileDialog: Pick<FileDialogPort, "saveFile"> = FileDialog,
): { saveZipPath: (defaultName: string) => Promise<string | null> } {
  return {
    async saveZipPath(defaultName: string): Promise<string | null> {
      const picked = await fileDialog.saveFile({
        title: "Save Support Bundle",
        fileName: defaultName,
        filters: [{ name: "ZIP Archive", extensions: ["zip"] }],
      });
      if (picked === null || picked === "") return null;
      return ensureExtension(picked, ".zip");
    },
  };
}

/**
 * Native Keymap Export/Import dialogs using NSH 0.11+ `FileDialog` and
 * `fs/promises` (closes the gap noted in ADR `0019` §10).
 */
export function createNativeKeymapFileDialogs(deps?: {
  fileDialog?: FileDialogPort;
  fs?: TextFileFsPort;
}): KeymapFileDialogs {
  const fileDialog = deps?.fileDialog ?? FileDialog;
  const fs = deps?.fs ?? {
    readFile: (path: string, encoding: "utf8") => readFile(path, encoding),
    writeFile: (path: string, data: string) => writeFile(path, data),
  };

  return {
    async saveTextFile(defaultName: string, text: string) {
      try {
        const picked = await fileDialog.saveFile({
          title: "Export Keymap",
          fileName: defaultName,
          filters: [{ name: "JSON", extensions: ["json"] }],
        });
        if (picked === null || picked === "") return { ok: false };
        const path = ensureExtension(picked, ".json");
        await fs.writeFile(path, text);
        return { ok: true, path };
      } catch (error) {
        return { ok: false, error: String(error) };
      }
    },
    async openTextFile() {
      try {
        const picked = await fileDialog.openFile({
          title: "Import Keymap",
          filters: [{ name: "JSON", extensions: ["json"] }],
        });
        if (picked === null || picked === "") return { ok: false };
        const text = await fs.readFile(picked, "utf8");
        return { ok: true, text, path: picked };
      } catch (error) {
        return { ok: false, error: String(error) };
      }
    },
  };
}

function playbackOf(raw: string): SessionSnapshotWire["playback"] {
  if (raw === "paused") return "paused";
  if (raw === "stopped") return "stopped";
  return "playing";
}

/**
 * Production `DecodeSessionDriver` over `PlayerEngine` transport commands.
 *
 * `snapshots()` reads `PlayerEngine.snapshot()` (a synchronous in-memory roster
 * read; with zero sessions it answers `[]` and never loads libmpv). Every
 * transport step `PlayerEngine` exposes runs for real; per-handle `hwdec` or
 * arbitrary `restore_property` writes are not exposed on `PlayerEngine`'s
 * public nshm surface, so those steps are reported explicitly on the cell's
 * outcome instead of being silently skipped (ADR `0028` §10).
 */
export function createEngineDecodeSessionDriver(): DecodeSessionDriver {
  const reloading = new Set<string>();

  const snapshots = (): SessionSnapshotWire[] =>
    PlayerEngine.snapshot().map((s) => ({
      id: s.id,
      position_ms: s.positionMs,
      duration_ms: s.durationMs,
      playback: playbackOf(s.playback),
      volume_percent: s.volumePercent,
      volume_max_percent: s.volumeMaxPercent,
      muted: s.muted,
      rate: s.rate,
      loop_start_ms: s.loopStartMs ?? null,
      loop_end_ms: s.loopEndMs ?? null,
      aspect_override: null,
    }));

  return {
    snapshots,
    applyReloadPlan(plan: ReloadPlanWire): ReloadRunWire {
      const results: ReloadRunWire["cells"] = [];
      const pending: ReloadRunWire["pending"] = [];

      for (const planned of plan.cells) {
        let current = snapshots().find((cell) => cell.id === planned.id);
        if (current === undefined) {
          results.push({
            id: planned.id,
            ok: false,
            position_ms: planned.position_ms,
            error: `no open session ${planned.id}`,
          });
          continue;
        }

        let failed: string | null = null;
        let remaining: ReloadRunWire["pending"][number]["steps"] | null = null;

        for (let index = 0; index < planned.steps.length; index += 1) {
          const step = planned.steps[index];
          if (step.kind !== "reload" && reloading.has(planned.id)) {
            current = snapshots().find((cell) => cell.id === planned.id);
            if (current !== undefined) {
              const summary = PlayerEngine.snapshot().find((row) => row.id === planned.id);
              if (summary !== undefined && summary.status === "ready") {
                reloading.delete(planned.id);
              } else {
                remaining = planned.steps.slice(index);
                break;
              }
            } else {
              failed = `session ${planned.id} closed during reload`;
              break;
            }
          }

          switch (step.kind) {
            case "reload":
              PlayerEngine.reload(planned.id);
              reloading.add(planned.id);
              break;
            case "restore_position":
              PlayerEngine.seekAbsolute(planned.id, Math.max(0, Math.round(step.position_ms)), true);
              break;
            case "restore_playback":
              if (step.playback === "playing") PlayerEngine.play(planned.id);
              else if (step.playback === "paused") PlayerEngine.pause(planned.id);
              else PlayerEngine.stop(planned.id);
              break;
            case "restore_volume":
              PlayerEngine.setVolumePercent(planned.id, step.percent);
              break;
            case "restore_volume_max":
              PlayerEngine.setVolumeMax(planned.id, step.percent);
              break;
            case "restore_muted":
              PlayerEngine.setMuted(planned.id, step.muted);
              break;
            case "restore_rate":
              PlayerEngine.setRate(planned.id, step.rate);
              break;
            case "restore_loop":
              if (step.start_ms === null && step.end_ms === null) {
                PlayerEngine.clearLoop(planned.id);
              } else {
                PlayerEngine.setLoopRange(planned.id, step.start_ms, step.end_ms);
              }
              break;
            case "set_decode_mode": {
              const autoHwdec = platform.os === "macos" ? "videotoolbox-copy" : "auto-copy";
              const hwdec = step.mode === "auto" ? autoHwdec : "no";
              PlayerEngine.setDecodeMode(planned.id, hwdec, "0");
              break;
            }
            case "restore_property":
              PlayerEngine.setProperty(planned.id, step.name, step.value);
              break;
          }
          if (failed !== null) break;
        }

        if (remaining !== null) {
          pending.push({ id: planned.id, steps: remaining });
        } else {
          const after = snapshots().find((cell) => cell.id === planned.id);
          if (failed !== null) {
            results.push({
              id: planned.id,
              ok: false,
              position_ms: after ? after.position_ms : planned.position_ms,
              error: failed,
            });
          } else {
            results.push({
              id: planned.id,
              ok: true,
              position_ms: after ? after.position_ms : planned.position_ms,
              error: null,
            });
          }
        }
      }
      return { cells: results, pending };
    },
  };
}
