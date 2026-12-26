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
  });
  expect(cfg.dataDir).toBe("/tmp/embedded-host-data");
  expect(cfg.nativeMediaSession).toBe(false);
  expect(cfg.nativeLegacyImport).toBe(false);
  expect(cfg.nativeDiagnostics).toBe(false);
  expect(cfg.nativeOpenUrl).toBe(false);
  expect(cfg.installLogging).toBe(false);
  expect(cfg.nativeIntake).toBe(false);
  expect(cfg.allowQuit).toBe(false);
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
