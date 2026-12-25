// The snapshot feature's verification screen (P2.6, issue #21).
//
// `SnapshotToasts.test.tsx` opens this file under plain `nsh test` (pure
// headless: no window ever shows, no native module is called). The screen
// mounts the real controller over the real toast stack with **recording fake
// ports**: the capture answers a path with spaces and non-ASCII characters,
// the clipboard records the file it would put on the pasteboard, and the
// Finder records the argv it would run. Nothing here touches libmpv, the
// user's clipboard, a process or Finder.
//
// It has no production role: `App.tsx` stays the app's entry and the shell
// mounts `SnapshotToasts` + the controller as `index.ts` documents.

import { cleanup, mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { Button } from "../../ui";
import {
  SNAPSHOT_ACTIONS,
  bindSnapshotShortcuts,
  snapshotKeymapPort,
  type SnapshotActionKey,
} from "./snapshotActions";
import { createSnapshotController } from "./snapshotController";
import { SnapshotToasts } from "./SnapshotToasts";
import {
  SNAPSHOT_DEFAULTS,
  type SnapshotCapturePort,
  type SnapshotClipboardPort,
  type SnapshotFinderPort,
  type SnapshotResult,
} from "./types";

/** The path the fake capture answers: spaces and non-ASCII, as the issue
 * requires the Finder and clipboard paths to survive. */
export const PREVIEW_SHOT_PATH = "/tmp/我的 shots/clip_01-02-03.456.png";

interface Recorded {
  captures: string[];
  formats: string[];
  copied: string[];
  revealed: string[];
  opened: string[];
  failNext: boolean;
}

function recordingPorts(
  recorded: Recorded,
  bump: (change: () => void) => void,
): {
  capture: SnapshotCapturePort;
  clipboard: SnapshotClipboardPort;
  finder: SnapshotFinderPort;
} {
  const capture: SnapshotCapturePort = {
    captureToFile(cellId, settings) {
      recorded.captures.push(cellId);
      recorded.formats.push(settings.format);
      bump(() => {});

      if (recorded.failNext) {
        recorded.failNext = false;
        const failure: SnapshotResult = {
          ok: false,
          error: "permission denied writing /tmp/我的 shots",
        };
        return failure;
      }

      return {
        ok: true,
        path: PREVIEW_SHOT_PATH,
        width: 160,
        height: 120,
        format: settings.format,
      };
    },
  };

  const clipboard: SnapshotClipboardPort = {
    writePngFile(path) {
      recorded.copied.push(path);
      bump(() => {});
      return { ok: true, path };
    },
  };

  const finder: SnapshotFinderPort = {
    revealInFinder(path) {
      recorded.revealed.push(path);
      bump(() => {});
    },
    openFolder(path) {
      recorded.opened.push(path);
      bump(() => {});
    },
  };

  return { capture, clipboard, finder };
}

function Probe() {
  const recorded: Recorded = {
    captures: [],
    formats: [],
    copied: [],
    revealed: [],
    opened: [],
    failNext: false,
  };
  // Every port record bumps this, so the diagnostic lines below re-run and no
  // test has to wait for a `sync()` call the ports cannot make themselves.
  const revision = signal(0);
  const ports = recordingPorts(recorded, (change) => {
    change();
    revision.set(revision() + 1);
  });

  const controller = createSnapshotController({
    ...ports,
    settings: () => ({ ...SNAPSHOT_DEFAULTS }),
    screenshotsFolder: () => "/tmp/我的 shots",
  });

  const files = signal(0);
  const copies = signal(0);
  const keymapBound = signal(true);

  const runAction = (key: SnapshotActionKey) => {
    switch (key) {
      case "takeScreenshot":
        controller.takeToFile("cell-a");
        files.set(files() + 1);
        break;
      case "takeScreenshotAll":
        controller.takeAllToFile(["cell-a", "cell-b"]);
        files.set(files() + 2);
        break;
      case "copyFrameToClipboard":
        controller.takeToClipboard("cell-a");
        copies.set(copies() + 1);
        break;
      case "openScreenshotsFolder":
        controller.openScreenshotsFolder();
        break;
    }
  };

  const unbind = bindSnapshotShortcuts(snapshotKeymapPort(), runAction);

  cleanup(() => {
    unbind();
    controller.dispose();
  });

  return (
    <View class="flex-1 items-start gap-2 bg-background p-4">
      <Button
        variant="secondary"
        testID="snapshot-take-file"
        onPress={() => runAction("takeScreenshot")}
      >
        <Text>{SNAPSHOT_ACTIONS.takeScreenshot.title}</Text>
      </Button>
      <Button
        variant="secondary"
        testID="snapshot-take-all"
        onPress={() => runAction("takeScreenshotAll")}
      >
        <Text>{SNAPSHOT_ACTIONS.takeScreenshotAll.title}</Text>
      </Button>
      <Button
        variant="secondary"
        testID="snapshot-copy"
        onPress={() => runAction("copyFrameToClipboard")}
      >
        <Text>{SNAPSHOT_ACTIONS.copyFrameToClipboard.title}</Text>
      </Button>
      <Button
        variant="secondary"
        testID="snapshot-open-folder"
        onPress={() => runAction("openScreenshotsFolder")}
      >
        <Text>{SNAPSHOT_ACTIONS.openScreenshotsFolder.title}</Text>
      </Button>
      <Button
        variant="outline"
        testID="snapshot-fail-next"
        onPress={() => {
          recorded.failNext = true;
        }}
      >
        <Text>Fail Next Capture</Text>
      </Button>
      <Button
        variant="outline"
        testID="snapshot-unbind"
        onPress={() => {
          unbind();
          keymapBound.set(false);
        }}
      >
        <Text>Unbind Shortcuts</Text>
      </Button>

      <Text testID="snapshot-counts" class="text-xs text-muted-foreground">
        files={files()} copies={copies()} keymap={keymapBound() ? "bound" : "unbound"}
      </Text>
      <Text testID="snapshot-captures" class="text-xs text-muted-foreground">
        captures={revision() >= 0 ? recorded.captures.join(",") : ""}
      </Text>
      <Text testID="snapshot-copied" class="text-xs text-muted-foreground">
        copied={revision() >= 0 ? recorded.copied.join(",") : ""}
      </Text>
      <Text testID="snapshot-revealed" class="text-xs text-muted-foreground">
        revealed={revision() >= 0 ? recorded.revealed.join(",") : ""}
      </Text>
      <Text testID="snapshot-opened" class="text-xs text-muted-foreground">
        opened={revision() >= 0 ? recorded.opened.join(",") : ""}
      </Text>

      <SnapshotToasts controller={controller} />
    </View>
  );
}

mount(() => (
  <Window id="main">
    <Probe />
  </Window>
));
