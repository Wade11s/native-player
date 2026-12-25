// The windowing preview: the off-screen host for
// `src/features/window/Window.native.test.tsx`, and the surface a person can
// open to see what the controller does.
//
// It drives the **real** window: `Window`'s `ref` is the app's main window,
// so the title, the level and the mode are requests NSH carries out, and the
// read-outs below come back from the real policy in Rust (`Windowing`) and
// from `windowState()`. Nothing here changes the macOS system appearance: the
// theme toggle is the app's own `setColorScheme`.
//
// The controls exist so a test can act without a pointer on the machine:
// title sync (one cell, two cells, a playlist, unsaved changes), Always on
// Top, the power mode matrix, the cursor policy's whole surface, and
// minimize/restore. Full screen is deliberately **not** a button here: a
// native test must not start a Space transition on the user's screen
// (`AGENTS.md` §4), so fullscreen is covered by the pure policy and the mode
// the window reports.
import {
  colorScheme,
  type JSX,
  mount,
  setColorScheme,
  signal,
  Text,
  View,
} from "nsh";
import { Window, windowState } from "nsh/desktop";
import { Windowing } from "player-core";
import { Button, Switch } from "../../ui";
import {
  type PlaylistWindowState,
  type TitleGrid,
  WindowController,
} from "./index";

// ---- the app's one controller, created when the window opens --------------

let controller: WindowController | null = null;

/** The state the preview shows, updated after every action. */
const titleText = signal("—");
const titleEnabled = signal(true);
const alwaysOnTop = signal(false);
const cells = signal(0);
const playlist = signal(false);
const modified = signal(false);
const cursorHidden = signal(false);
const hideCalls = signal(0);
const unhideCalls = signal(0);
const applyCount = signal(0);
const onMainThread = signal(false);
const playing = signal(false);
const overVideo = signal(false);
const powerMode = signal("none");
const awayText = signal("no");
const autoPaused = signal(0);

const SAVED_WINDOW_STATE: PlaylistWindowState = {
  // The windowed state: applying it changes no mode, so the off-screen host
  // never zooms or starts a Space for a check (the pure policy covers the
  // maximized and full screen plans).
  isMaximized: false,
  isFullscreen: false,
  // Qt's opaque blob: carried through, never parsed (SPEC §10.2).
  geometry: "AdnQywADAAAAAAB4AAAAeAAABLAAAAMgAAAADgAAAAB4AAAAeAAABLAAAAMg",
};

/** Reads the controller's state into the preview's signals. */
function refresh(): void {
  if (controller === null) {
    return;
  }
  titleText.set(controller.currentTitle());
  const view = controller.cursorState();
  if (view !== null) {
    cursorHidden.set(view.hidden);
    hideCalls.set(view.hideCalls);
    unhideCalls.set(view.unhideCalls);
    applyCount.set(view.applyCount);
    onMainThread.set(view.lastApplyOnMainThread);
  }
  alwaysOnTop.set(controller.isAlwaysOnTop());
  powerMode.set(Windowing.powerMode());
  awayText.set(Windowing.isAway() ? "yes" : "no");
  autoPaused.set(Windowing.autoPausedSessions().length);
}

/** The grid the title is composed from, as the shell would report it. */
function grid(): TitleGrid {
  const first = {
    id: "cell-1",
    title: "Sunset" as string | null,
    uriName: "clip-1.mp4",
  };
  const all =
    cells() === 2
      ? [first, { id: "cell-2", title: null as string | null, uriName: "clip-2.mp4" }]
      : [first];
  return {
    cells: all,
    singleMode: false,
    singleModeCellId: null,
    playlistPath: playlist() ? "/tmp/NativePlayer/preview.gpls" : null,
    isModified: modified(),
  };
}

function Row(props: { children?: JSX.Element }) {
  return <View class="flex-row flex-wrap items-center gap-2">{props.children}</View>;
}

function Section(props: { heading: string; children?: JSX.Element }) {
  return (
    <View class="gap-2 rounded-(--radius) border border-border bg-card p-4">
      <Text class="text-xs font-medium uppercase tracking-wide text-muted-foreground">
        {props.heading}
      </Text>
      {props.children}
    </View>
  );
}

function Preview() {
  return (
    <View class="flex-1 gap-3 bg-background p-5">
      <Text role="header" class="text-base font-semibold text-foreground">
        Window behaviors
      </Text>
      <Text class="text-sm text-muted-foreground">
        The off-screen host for the window tests: every control below drives
        the real window and the real policy in Rust.
      </Text>

      <Section heading="Window title">
        <Text testID="preview-title" class="text-sm text-foreground">
          {`Title: ${titleText()}`}
        </Text>
        <Row>
          <Button
            size="sm"
            accessibilityLabel="Sync title with one cell"
            onPress={() => {
              cells.set(1);
              controller?.syncTitle(grid());
              refresh();
            }}
          >
            <Text>One cell</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Sync title with two cells"
            onPress={() => {
              cells.set(2);
              controller?.syncTitle(grid());
              refresh();
            }}
          >
            <Text>Two cells</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Sync title with a playlist"
            onPress={() => {
              playlist.set(true);
              modified.set(false);
              controller?.syncTitle(grid());
              refresh();
            }}
          >
            <Text>Playlist</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Mark the playlist modified"
            onPress={() => {
              modified.set(true);
              controller?.syncTitle(grid());
              refresh();
            }}
          >
            <Text>Unsaved</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Toggle the video title"
            onPress={() => {
              const next = !titleEnabled();
              titleEnabled.set(next);
              controller?.setVideoTitleEnabled(next);
              refresh();
            }}
          >
            <Text>{titleEnabled() ? "Hide video title" : "Show video title"}</Text>
          </Button>
        </Row>
      </Section>

      <Section heading="Chrome and mode">
        <Row>
          <Button
            size="sm"
            accessibilityLabel="Toggle always on top"
            onPress={() => {
              controller?.setAlwaysOnTop(!alwaysOnTop());
              refresh();
            }}
          >
            <Text>{alwaysOnTop() ? "Always on top: on" : "Always on top: off"}</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Apply a playlist window state"
            onPress={() => {
              controller?.applyWindowState(SAVED_WINDOW_STATE);
              refresh();
            }}
          >
            <Text>Apply window state</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Minimize the window"
            onPress={() => {
              controller?.minimize();
            }}
          >
            <Text>Minimize</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Restore the window"
            onPress={() => {
              controller?.restore();
            }}
          >
            <Text>Restore</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Minimize and restore the window"
            onPress={() => {
              // The return trip runs inside the app: a minimized window's own
              // controls cannot be pressed from a test.
              controller?.minimize();
              refresh();
              setTimeout(() => {
                controller?.restore();
                refresh();
              }, 2_000);
            }}
          >
            <Text>Minimize and restore</Text>
          </Button>
        </Row>
        <Text testID="preview-mode" class="text-xs text-muted-foreground">
          {`Mode: ${windowMode()} · minimized: ${windowMinimized() ? "yes" : "no"}`}
        </Text>
      </Section>

      <Section heading="Display sleep">
        <Text testID="preview-power" class="text-sm text-foreground">
          {`Power now: ${powerMode()} · away: ${awayText()} · auto-paused: ${autoPaused()}`}
        </Text>
        <Text class="text-xs text-muted-foreground">
          {`Mode matrix — 2 playing in sight: ${Windowing.keepAwakeMode(true, 2, false)}` +
            ` · 2 playing away: ${Windowing.keepAwakeMode(true, 2, true)}` +
            ` · nothing playing: ${Windowing.keepAwakeMode(true, 0, false)}` +
            ` · setting off: ${Windowing.keepAwakeMode(false, 2, false)}`}
        </Text>
        <Row>
          <Button
            size="sm"
            accessibilityLabel="Refresh the display sleep policy"
            onPress={() => {
              Windowing.powerRefresh(true);
              refresh();
            }}
          >
            <Text>Refresh power</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Simulate the window going away"
            onPress={() => {
              controller?.setAway(true);
              refresh();
            }}
          >
            <Text>Go away</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Simulate the window coming back"
            onPress={() => {
              controller?.setAway(false);
              refresh();
            }}
          >
            <Text>Come back</Text>
          </Button>
        </Row>
      </Section>

      <Section heading="Cursor">
        <Text testID="preview-cursor" class="text-sm text-foreground">
          {`Cursor: ${cursorHidden() ? "hidden" : "visible"} · hide ${hideCalls()}` +
            ` · unhide ${unhideCalls()} · applies ${applyCount()}` +
            ` · main thread: ${onMainThread() ? "yes" : "no"}`}
        </Text>
        <Row>
          <Switch
            checked={playing()}
            accessibilityLabel="A video is playing"
            testID="preview-playing"
            onChange={({ checked }) => {
              playing.set(checked);
              controller?.setPlaying(checked);
            }}
          >
            <Text class="text-xs text-foreground">Playing</Text>
          </Switch>
          <Switch
            checked={overVideo()}
            accessibilityLabel="The pointer is over the video"
            testID="preview-over-video"
            onChange={({ checked }) => {
              overVideo.set(checked);
              controller?.setPointerOverVideo(checked);
            }}
          >
            <Text class="text-xs text-foreground">Pointer over video</Text>
          </Switch>
        </Row>
        <Row>
          <Button
            size="sm"
            accessibilityLabel="Run the cursor idle tick"
            onPress={() => {
              void controller?.idleTick().then(refresh);
            }}
          >
            <Text>Idle tick</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Note pointer activity"
            onPress={() => {
              void controller?.noteActivity().then(refresh);
            }}
          >
            <Text>Activity</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Lose the window focus"
            onPress={() => {
              controller?.onFocusChange(false);
              refresh();
            }}
          >
            <Text>Blur</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Regain the window focus"
            onPress={() => {
              controller?.onFocusChange(true);
              refresh();
            }}
          >
            <Text>Focus</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Open a modal"
            onPress={() => {
              controller?.setModalOpen(true);
              refresh();
            }}
          >
            <Text>Modal</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Close the modal"
            onPress={() => {
              controller?.setModalOpen(false);
              refresh();
            }}
          >
            <Text>No modal</Text>
          </Button>
        </Row>
      </Section>

      <Row>
        <Text testID="preview-appearance" class="text-xs text-muted-foreground">
          {`Appearance: ${colorScheme() === "dark" ? "Dark" : "Light"}`}
        </Text>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Toggle appearance"
          testID="preview-appearance-toggle"
          onPress={() => {
            setColorScheme(colorScheme() === "dark" ? "light" : "dark");
          }}
        >
          <Text>Appearance</Text>
        </Button>
      </Row>
    </View>
  );
}

/** The window's mode, read reactively off the real window state. */
function windowMode(): string {
  return windowState()?.mode ?? "unknown";
}

function windowMinimized(): boolean {
  return windowState()?.minimized ?? false;
}

mount(() => (
  <Window
    id="main"
    defaultSize={{ width: 900, height: 760 }}
    ref={(windowRef) => {
      controller = new WindowController(windowRef);
      void controller.configureCursor(true, 5_000).then(refresh);
      refresh();
    }}
    onFocusChange={(event) => {
      controller?.onFocusChange(event.focused);
      refresh();
    }}
    onModeChange={(event) => {
      controller?.onModeChange(event);
      refresh();
    }}
  >
    <View class="flex-1 bg-background">
      <Preview />
    </View>
  </Window>
));
