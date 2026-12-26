// Pure-headless `nsh test` host for the integrated root shell.
//
// Production code NEVER imports this file: it calls `mount` with a fresh
// `createMemoryShellDeps()` per app instance so every test starts isolated.

import { mount } from "nsh";
import { Window } from "nsh/desktop";

import { AppShell } from "./AppShell";
import { createMemoryShellDeps } from "./memoryShellDeps";

function PreviewRoot() {
  const deps = createMemoryShellDeps();
  return <AppShell deps={deps} />;
}

mount(() => (
  <Window id="shell-preview" title="NativePlayer Shell preview" defaultSize={{ width: 1440, height: 960 }}>
    <PreviewRoot />
  </Window>
));
