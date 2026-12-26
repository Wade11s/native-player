// Pure-headless `nsh test` host for the integrated root shell.
//
// Production code NEVER imports this file: it calls `mount` with a fresh
// `createMemoryShellDeps()` per app instance so every test starts isolated.
//
// It is also the only host that opts into `showDiagnostics` (ADR 0029): the
// nine `shell-*` probe lines stay asserted here so their coverage is not
// weakened, while production `App.tsx` renders the clean single-line footer.

import { mount } from "nsh";
import { Window } from "nsh/desktop";

import { AppShell } from "./AppShell";
import { createMemoryShellDeps } from "./memoryShellDeps";

function PreviewRoot() {
  const deps = createMemoryShellDeps();
  return <AppShell deps={deps} showDiagnostics />;
}

mount(() => (
  <Window id="shell-preview" title="NativePlayer Shell preview" defaultSize={{ width: 1440, height: 960 }}>
    <PreviewRoot />
  </Window>
));
