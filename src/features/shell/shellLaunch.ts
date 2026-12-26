// Launch-parameter overrides read from `host.params` (`import { host } from "nsh"`).
//
// `host.params` is NSH 0.10.1's documented channel for an embedding host or
// headless launcher (`OpenOptions.host.params`) to pass launch arguments to an
// app on BOTH pure headless and native `--target` runs (`nsh/host` is not a TSX
// module specifier; `host` is exported from `"nsh"`).
//
// These overrides are a documented embedding-host contract (see ADR `0028`
// §4): an embedding host can disable OS-global side effects it owns itself
// (media keys into Control Center, process-wide logger level, native panels,
// browser hand-offs, legacy settings scans, quitting the process) or supply an
// explicit `dataDir`. Production launches pass no `host.params`, so every
// default is the full native behaviour.

import type { HostParams } from "nsh";

/** Optional per-field launch overrides supplied through `host.params`. */
export interface ShellLaunchOverrides {
  dataDir?: string;
  nativeMediaSession?: boolean;
  nativeLegacyImport?: boolean;
  nativeDiagnostics?: boolean;
  nativeOpenUrl?: boolean;
  installLogging?: boolean;
  nativeIntake?: boolean;
  allowQuit?: boolean;
}

/** Fully resolved launch flags consumed by `createProductionShellDeps`. */
export interface ResolvedShellLaunchConfig {
  dataDir: string | null;
  nativeMediaSession: boolean;
  nativeLegacyImport: boolean;
  nativeDiagnostics: boolean;
  nativeOpenUrl: boolean;
  installLogging: boolean;
  nativeIntake: boolean;
  allowQuit: boolean;
}

function optBool(value: unknown, fallback: boolean): boolean {
  return typeof value === "boolean" ? value : fallback;
}

function optString(value: unknown): string | null {
  if (typeof value !== "string") return null;
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
}

/** Parse `host.params` defensively: unknown types fall back to native defaults. */
export function readShellLaunchConfig(
  params: HostParams | object | null | undefined,
): ResolvedShellLaunchConfig {
  const p: Record<string, unknown> = params ? { ...(params as Record<string, unknown>) } : {};
  return {
    dataDir: optString(p.dataDir),
    nativeMediaSession: optBool(p.nativeMediaSession, true),
    nativeLegacyImport: optBool(p.nativeLegacyImport, true),
    nativeDiagnostics: optBool(p.nativeDiagnostics, true),
    nativeOpenUrl: optBool(p.nativeOpenUrl, true),
    installLogging: optBool(p.installLogging, true),
    nativeIntake: optBool(p.nativeIntake, true),
    allowQuit: optBool(p.allowQuit, true),
  };
}
