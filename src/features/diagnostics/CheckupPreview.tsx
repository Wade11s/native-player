// The Checkup dialog's mounted headless test app (P3.6, issue #30).
//
// It matches the other features' previews: the real component over fake ports,
// plus one diagnostic line the test reads. A test opens this file, presses real
// buttons by `testID` and asserts what the screen says — no native module, no
// libmpv, no clipboard and no save panel are involved, and nothing is launched.
//
// The `state=` line is the preview's own instrument: it publishes what the
// controller did (the playlist checkbox, the copied text's length, the folders
// opened, the bundle's state), because a spy lives outside the app's tree.

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { CheckupDialog } from "./CheckupDialog";
import { createCheckupController } from "./checkupController";
import { FAKE_DISPLAYS, fakeDiagnostics, fakeScheduler } from "./fakes";

/** The preview app: the dialog, open, over fakes. */
export default function CheckupPreview() {
  const open = signal(true);
  // Signal-backed spies: the state line below reads them, so a press repaints
  // it. (A plain array would record the call but never redraw the line.)
  const copied = signal<string[]>([]);
  const folders = signal<string[]>([]);
  const revealed = signal<string[]>([]);
  const asked = signal<string[]>([]);
  const clipboard = {
    writeText: (text: string) => {
      copied.set([...copied(), text]);
    },
  };
  const finder = {
    revealInFinder: (path: string) => {
      revealed.set([...revealed(), path]);
    },
  };
  const folder = {
    openFolder: (path: string) => {
      folders.set([...folders(), path]);
    },
  };
  const saveDialog = {
    saveZipPath: async (defaultName: string) => {
      asked.set([...asked(), defaultName]);
      return "/tmp/np-preview/bundle.zip";
    },
  };
  const { module } = fakeDiagnostics();

  const controller = createCheckupController({
    diagnostics: module,
    clipboard,
    saveDialog,
    finder,
    folder,
    dataDir: "/tmp/np-preview/data",
    screenshotsDir: "/tmp/np-preview/data/screenshots",
    displays: () => FAKE_DISPLAYS,
    playlistPath: () => "/tmp/np-preview/open.gpls",
    playlistName: () => "open.gpls",
    schedule: fakeScheduler().scheduler,
    now: () => 1_800_000_000_000,
  });

  const stateText = (): string => {
    const bundle = controller.bundle();
    const bundleText =
      bundle.kind === "done"
        ? `done:${bundle.path}`
        : bundle.kind === "failed"
          ? `failed:${bundle.reason}`
          : bundle.kind;
    return [
      `playlist=${controller.includePlaylist()}`,
      `copied=${copied().length}`,
      `copyHead=${copied()[0]?.split("\n")[0] ?? ""}`,
      `folders=${folders().join(",")}`,
      `revealed=${revealed().join(",")}`,
      `bundle=${bundleText}`,
      `saving=${asked().join(",")}`,
      `summary=${controller.summary()}`,
      `progress=${controller.elapsedText()}`,
    ].join("; ");
  };

  return (
    <Window id="checkup-preview" title="Checkup preview" defaultSize={{ width: 900, height: 760 }}>
      <View class="gap-2 p-4">
        <Text testID="checkup-preview-state" class="text-xs text-muted-foreground">
          {`state= ${stateText()}`}
        </Text>
        <CheckupDialog
          open={open()}
          onOpenChange={({ open: next }) => open.set(next)}
          controller={controller}
        />
      </View>
    </Window>
  );
}

mount(CheckupPreview);
