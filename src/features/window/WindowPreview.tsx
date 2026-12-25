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
// Top, the power mode matrix, the cursor policy's whole surface, real silent
// `PlayerEngine` sessions (so minimize/pause and the display-sleep modes are
// driven by real playback, not by a flag), a real render source whose
// visibility the controller drives, and minimize/restore. Full screen is
// deliberately **not** a button here: a native test must not start a Space
// transition on the user's screen (`AGENTS.md` §4), so fullscreen is covered
// by the pure policy and the controller's unit test.
//
// Cleanup: `Application.on("quit")` shuts the controller down (power released,
// cursor shown, timers cancelled), and the "Normalize" control is what a
// native test's `finally` presses — restore the window, come back from away,
// show the cursor, close the sessions and the render source.
import {
  colorScheme,
  type JSX,
  mount,
  Scroll,
  setColorScheme,
  signal,
  Text,
  View,
} from "nsh";
import { Application, Window, windowState } from "nsh/desktop";
import { PlayerEngine, VideoGrid, Windowing } from "player-core";
import { Button, Switch } from "../../ui";
import {
  type PlaylistWindowState,
  type TitleGrid,
  WindowController,
} from "./index";

// ---- the app's one controller, created when the window opens --------------

/**
 * This preview's window id. A fresh id per run keeps its per-window state
 * (`Windowing` is process-wide and outlives one `open` in a test process)
 * from ever meeting another run's.
 */
const WINDOW_ID = `preview-${Math.random().toString(36).slice(2, 10)}`;

/** The silent options every preview session opens with (no sound, ever). */
const SILENT_OPTIONS = JSON.stringify({ ao: "null", volume: "0", muted: "yes" });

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
const appkitHidden = signal(false);
const playing = signal(false);
const overVideo = signal(false);
const powerMode = signal("none");
const awayText = signal("no");
const autoPaused = signal(0);
const sessionState = signal("sessions 0 · playing 0 · paused 0");
const sessionId = signal("no session");
const cellState = signal("one cell in the layout · visible");
const cleanupState = signal("cleanup: not run");
const renderState = signal("no render source");
const pauseMinimized = signal(true);

/** The session the pause control acts on. */
const SAVED_WINDOW_STATE: PlaylistWindowState = {
  // The windowed state: applying it changes no mode, so the off-screen host
  // never zooms or starts a Space for a check (the pure policy covers the
  // maximized and full screen plans).
  isMaximized: false,
  isFullscreen: false,
  // Qt's opaque blob: carried through, never parsed (SPEC §10.2).
  geometry: "AdnQywADAAAAAAB4AAAAeAAABLAAAAMgAAAADgAAAAB4AAAAeAAABLAAAAMg",
};

/**
 * The render source this preview opened, if any. A cell's id **is** the
 * `sourceId` its per-cell `gpuView` binds (ADR 0001), which is why the
 * controller's visibility call reaches the renderer's source directly.
 */
let renderSourceId: string | null = null;
/** Whether the layout shows that cell (the `gpuView` `visible` input). */
let cellVisibleInLayout = true;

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
    appkitHidden.set(view.appkitHidden);
  }
  alwaysOnTop.set(controller.isAlwaysOnTop());
  powerMode.set(Windowing.powerMode());
  awayText.set(Windowing.isAway(WINDOW_ID) ? "yes" : "no");
  autoPaused.set(Windowing.autoPausedSessions(WINDOW_ID).length);
  pauseMinimized.set(Windowing.isPauseMinimized(WINDOW_ID));
  refreshSessions();
}

/** Reads the engine's roster into the preview's signals. */
function refreshSessions(): void {
  const sessions = PlayerEngine.snapshot();
  const playingCount = sessions.filter((session) => session.playback === "playing").length;
  // A session opened paused reports `stopped` until mpv says otherwise, so
  // "idle" is "not playing" — the same thing the roster means by a cell the
  // app or the user is not playing.
  const idleCount = sessions.length - playingCount;
  sessionState.set(
    `sessions ${sessions.length} · playing ${playingCount} · idle ${idleCount}`,
  );
  sessionId.set(sessions[0]?.id ?? "no session");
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
      <Text role="header" class="text-xs font-medium uppercase tracking-wide text-muted-foreground">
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

      <Row>
        <Button
          size="sm"
          accessibilityLabel="Normalize the window and the app"
          onPress={() => {
            void normalize();
          }}
        >
          <Text>Normalize</Text>
        </Button>
        <Text testID="preview-cleanup" class="text-xs text-muted-foreground">
          {cleanupState()}
        </Text>
      </Row>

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
              // The return trip runs inside the app on the controller's own
              // (cancellable) timer: a minimized window's own controls cannot
              // be pressed from a test.
              controller?.scheduleRestore(2_000);
              refresh();
            }}
          >
            <Text>Minimize and restore</Text>
          </Button>
        </Row>
        <Text testID="preview-mode" class="text-xs text-muted-foreground">
          {`Mode: ${windowMode()} · minimized: ${windowMinimized() ? "yes" : "no"}`}
        </Text>
        <Text testID="preview-fullscreen-restore" class="text-xs text-muted-foreground">
          {`Fullscreen returns to: ${controller?.fullscreenRestoreMode() ?? "normal"}`}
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
              controller?.refreshPower(true);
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

      <Section heading="Playback sessions">
        <Text testID="preview-sessions" class="text-sm text-foreground">
          {sessionState()}
        </Text>
        <Text testID="preview-session-id" class="text-xs text-muted-foreground">
          {`First session: ${sessionId()}`}
        </Text>
        <Text testID="preview-pause-minimized" class="text-xs text-muted-foreground">
          {`pause_minimized: ${pauseMinimized() ? "on" : "off"}`}
        </Text>
        <Row>
          <Button
            size="sm"
            accessibilityLabel="Load a playing session"
            onPress={() => {
              // A real, silent `PlayerEngine` session on a generated clip:
              // `ao=null` and no volume, so nothing can be heard.
              const clip = VideoGrid.testMedia()[0];
              if (clip === undefined) {
                sessionState.set("no test clips (run scripts/make_test_media.sh)");
                return;
              }
              PlayerEngine.createSession(clip, SILENT_OPTIONS);
              controller?.refreshPower(true);
              refresh();
            }}
          >
            <Text>Load a playing session</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Load a paused session"
            onPress={() => {
              const clip = VideoGrid.testMedia()[0];
              if (clip === undefined) {
                sessionState.set("no test clips (run scripts/make_test_media.sh)");
                return;
              }
              PlayerEngine.createSessionPaused(clip, SILENT_OPTIONS);
              controller?.refreshPower(true);
              refresh();
            }}
          >
            <Text>Load a paused session</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Pause the auto-paused cell (manual)"
            onPress={() => {
              // An explicit user pause of the cell the app paused when the
              // window went away: the engine pauses it and the controller
              // hears about it (`noteManualPause`), so the app no longer
              // resumes it when the window comes back (a minimized window's
              // controls are all paused already, so this is the only cell whose
              // pause matters).
              const id = Windowing.autoPausedSessions(WINDOW_ID)[0] ?? sessionId();
              if (id === "no session") {
                return;
              }
              PlayerEngine.pause(id);
              controller?.noteManualPause(id);
              controller?.refreshPower(true);
              refresh();
            }}
          >
            <Text>Pause the auto-paused cell</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Toggle pause minimized"
            onPress={() => {
              controller?.setPauseMinimized(!pauseMinimized());
              refresh();
            }}
          >
            <Text>{pauseMinimized() ? "pause_minimized: on" : "pause_minimized: off"}</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Close all sessions"
            onPress={() => {
              PlayerEngine.closeAll();
              controller?.refreshPower(true);
              refresh();
            }}
          >
            <Text>Close all sessions</Text>
          </Button>
        </Row>
      </Section>

      <Section heading="Cell visibility">
        <Text testID="preview-cell" class="text-sm text-foreground">
          {cellState()}
        </Text>
        <Text testID="preview-render" class="text-xs text-muted-foreground">
          {renderState()}
        </Text>
        <Row>
          <Button
            size="sm"
            accessibilityLabel="Open a render source"
            onPress={() => {
              if (renderSourceId !== null) {
                return;
              }
              const clip = VideoGrid.testMedia()[0];
              if (clip === undefined) {
                renderState.set("no test clips (run scripts/make_test_media.sh)");
                return;
              }
              renderSourceId = VideoGrid.openSource(clip, true);
              controller?.setCellVisible(renderSourceId, cellVisibleInLayout);
              refreshRender();
            }}
          >
            <Text>Open a render source</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Hide the cell in the layout"
            onPress={() => {
              cellVisibleInLayout = false;
              applyCell();
              refreshRender();
            }}
          >
            <Text>Hide in layout</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Show the cell in the layout"
            onPress={() => {
              cellVisibleInLayout = true;
              applyCell();
              refreshRender();
            }}
          >
            <Text>Show in layout</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Refresh render state"
            onPress={() => {
              refreshRender();
            }}
          >
            <Text>Refresh render state</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Hide the window and its cells"
            onPress={() => {
              controller?.setAway(true);
              refresh();
              refreshRender();
            }}
          >
            <Text>Hide the window</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Show the window and its cells"
            onPress={() => {
              controller?.setAway(false);
              refresh();
              refreshRender();
            }}
          >
            <Text>Show the window</Text>
          </Button>
        </Row>
      </Section>

      <Section heading="Cursor">
        <Text testID="preview-cursor" class="text-sm text-foreground">
          {`Cursor: ${cursorHidden() ? "hidden" : "visible"} · hide ${hideCalls()}` +
            ` · unhide ${unhideCalls()} · applies ${applyCount()}` +
            ` · main thread: ${onMainThread() ? "yes" : "no"}` +
            ` · appkit: ${appkitHidden() ? "hidden" : "visible"}`}
        </Text>
        <Row>
          <Switch
            checked={playing()}
            accessibilityLabel="A video is playing"
            testID="preview-playing"
            onChange={({ checked }) => {
              playing.set(checked);
              void controller?.setPlaying(checked).then(refresh);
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
              void controller?.setPointerOverVideo(checked).then(refresh);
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
            accessibilityLabel="Show the cursor now"
            onPress={() => {
              void controller?.showCursorNow().then(refresh);
            }}
          >
            <Text>Show cursor</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Lose the window focus"
            onPress={() => {
              void controller?.onFocusChange(false).then(refresh);
            }}
          >
            <Text>Blur</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Regain the window focus"
            onPress={() => {
              void controller?.onFocusChange(true).then(refresh);
            }}
          >
            <Text>Focus</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Open a modal"
            onPress={() => {
              void controller?.setModalOpen(true).then(refresh);
            }}
          >
            <Text>Modal</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Close the modal"
            onPress={() => {
              void controller?.setModalOpen(false).then(refresh);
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

/**
 * Puts the app back to a neutral state after a test (or a person): window
 * restored, not away, every session closed, the render source closed, the
 * cursor shown and the timers cancelled. It is idempotent, and a test calls it
 * from `finally` so a failed assertion never leaves the machine's pointer
 * hidden or the window minimized.
 */
async function normalize(): Promise<void> {
  if (controller === null) {
    return;
  }
  controller.clearTimers();
  controller.restore();
  if (Windowing.isAway(WINDOW_ID)) {
    controller.setAway(false);
  }
  PlayerEngine.closeAll();
  if (renderSourceId !== null) {
    VideoGrid.closeSource(renderSourceId);
    renderSourceId = null;
  }
  await controller.setPlaying(false);
  await controller.onFocusChange(true);
  await controller.setModalOpen(false);
  await controller.setPointerOverVideo(false);
  await controller.showCursorNow();
  controller.refreshPower(true);
  refresh();
  refreshRender();
  const cursor = Windowing.cursorState();
  cleanupState.set(
    `cleanup: cursor ${cursor.hidden ? "hidden" : "visible"}` +
      ` · appkit ${cursor.appkitHidden ? "hidden" : "visible"}` +
      ` · minimized ${windowMinimized() ? "yes" : "no"}` +
      ` · sessions ${PlayerEngine.snapshot().length}` +
      ` · power ${Windowing.powerMode()}`,
  );
}

/** Applies the layout's visibility to the open render source, if any. */
function applyCell(): void {
  if (renderSourceId === null) {
    return;
  }
  controller?.setCellVisible(renderSourceId, cellVisibleInLayout);
}

/** Reads the render source's state into the preview's signals. */
function refreshRender(): void {
  if (renderSourceId === null) {
    cellState.set("no render cell");
    renderState.set("no render source");
    return;
  }
  const visible = controller?.cellVisible(renderSourceId) ?? false;
  cellState.set(
    `cell in the layout: ${cellVisibleInLayout ? "shown" : "hidden"} · visible: ${
      visible ? "yes" : "no"
    }`,
  );
  const metrics = VideoGrid.metrics().find((entry) => entry.id === renderSourceId);
  renderState.set(
    metrics === undefined
      ? "render source: no metrics"
      : `render source: rendered ${metrics.framesRendered} · skipped ${metrics.framesSkipped} · visible: ${
          metrics.visible ? "yes" : "no"
        }`,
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
      controller = new WindowController(windowRef, { windowId: WINDOW_ID });
      void controller.configureCursor(true, 5_000).then(refresh);
      refresh();
      refreshRender();
    }}
    onFocusChange={(event) => {
      void controller?.onFocusChange(event.focused).then(refresh);
    }}
    onModeChange={(event) => {
      controller?.onModeChange(event);
      refresh();
    }}
  >
    <Scroll class="flex-1" contentClass="bg-background" testID="preview-scroll">
      <Preview />
    </Scroll>
  </Window>
));

// The app-quit cleanup the shell's `App.tsx` gets too: the display-sleep
// assertion is released, a hidden cursor is shown and the timers stop even
// when a test never ran its own `finally`.
Application.on("quit", async () => {
  await controller?.shutdown();
});
