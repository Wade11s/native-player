import { expect, test } from "nsh/test";

import { readShellLaunchConfig } from "./shellLaunch";

test("readShellLaunchConfig defaults to full native behaviour when params are absent", () => {
  for (const input of [null, undefined, {}]) {
    const cfg = readShellLaunchConfig(input);
    expect(cfg.dataDir).toBe(null);
    expect(cfg.nativeMediaSession).toBe(true);
    expect(cfg.nativeLegacyImport).toBe(true);
    expect(cfg.nativeDiagnostics).toBe(true);
    expect(cfg.nativeOpenUrl).toBe(true);
    expect(cfg.installLogging).toBe(true);
    expect(cfg.nativeIntake).toBe(true);
    expect(cfg.allowQuit).toBe(true);
    expect(cfg.nativePlayback).toBe(true);
    expect(cfg.playbackSilent).toBe(false);
    expect(cfg.autoOpenTestClips).toBe(0);
    expect(cfg.autoOpenPlaylistPath).toBe(null);
  }
});

test("readShellLaunchConfig honours explicit false flags and a trimmed dataDir", () => {
  const cfg = readShellLaunchConfig({
    dataDir: "  /tmp/embedded-host-data  ",
    nativeMediaSession: false,
    nativeLegacyImport: false,
    nativeDiagnostics: false,
    nativeOpenUrl: false,
    installLogging: false,
    nativeIntake: false,
    allowQuit: false,
    nativePlayback: false,
    playbackSilent: true,
    autoOpenTestClips: 4,
    autoOpenPlaylistPath: "  /tmp/np-playlist.gpls  ",
  });
  expect(cfg.dataDir).toBe("/tmp/embedded-host-data");
  expect(cfg.nativeMediaSession).toBe(false);
  expect(cfg.nativeLegacyImport).toBe(false);
  expect(cfg.nativeDiagnostics).toBe(false);
  expect(cfg.nativeOpenUrl).toBe(false);
  expect(cfg.installLogging).toBe(false);
  expect(cfg.nativeIntake).toBe(false);
  expect(cfg.allowQuit).toBe(false);
  expect(cfg.nativePlayback).toBe(false);
  expect(cfg.playbackSilent).toBe(true);
  expect(cfg.autoOpenTestClips).toBe(4);
  expect(cfg.autoOpenPlaylistPath).toBe("/tmp/np-playlist.gpls");
});

test("readShellLaunchConfig rejects wrong types and blank strings safely", () => {
  const cfg = readShellLaunchConfig({
    dataDir: "   ",
    nativeMediaSession: "false",
    nativeLegacyImport: 0,
    nativeOpenUrl: null,
  });
  expect(cfg.dataDir).toBe(null);
  expect(cfg.nativeMediaSession).toBe(true);
  expect(cfg.nativeLegacyImport).toBe(true);
  expect(cfg.nativeOpenUrl).toBe(true);

  const numericDir = readShellLaunchConfig({ dataDir: 123 });
  expect(numericDir.dataDir).toBe(null);
});

test("readShellLaunchConfig clamps launch counts and refuses bad playback flags", () => {
  // A count is a non-negative whole number: a negative or fractional one falls
  // back to the default, and a wrong type never becomes a NaN count.
  expect(readShellLaunchConfig({ autoOpenTestClips: -3 }).autoOpenTestClips).toBe(0);
  expect(readShellLaunchConfig({ autoOpenTestClips: 2.9 }).autoOpenTestClips).toBe(2);
  expect(readShellLaunchConfig({ autoOpenTestClips: "4" }).autoOpenTestClips).toBe(0);
  expect(readShellLaunchConfig({ autoOpenTestClips: Number.NaN }).autoOpenTestClips).toBe(0);

  // A blank playlist path is "none", never an empty string the shell would try
  // to open.
  expect(readShellLaunchConfig({ autoOpenPlaylistPath: "   " }).autoOpenPlaylistPath).toBe(null);
  expect(readShellLaunchConfig({ autoOpenPlaylistPath: 7 }).autoOpenPlaylistPath).toBe(null);

  // The two playback flags are booleans and nothing else.
  expect(readShellLaunchConfig({ nativePlayback: "false" }).nativePlayback).toBe(true);
  expect(readShellLaunchConfig({ playbackSilent: 1 }).playbackSilent).toBe(false);
  expect(readShellLaunchConfig({ playbackSilent: true }).playbackSilent).toBe(true);
});
