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
// cursor shown, timers cancelled, per-window state forgotten), the `Preview`
// component registers `cleanup(...)` so a window that closes or unmounts
// **without** the app quitting forgets its per-window state too (review
// R3-M1), and the "Normalize" control is what a native test's `finally`
// presses — restore the window, come back from away, close **this preview's
// own** sessions and its render source, show the cursor, then `dispose()` the
// window's per-window state. The sessions and the source are tracked by id: a
// run in a shared process never closes another run's work (review N5), and the
// ids it opened are kept until the read-out proves they left the roster, even
// across repeated cleanup (review R3-M2).
import {
  cleanup,
  colorScheme,
  type JSX,
  gpuView,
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
  countOwnedInRoster,
  type PlaylistWindowState,
  type TitleGrid,
  WindowController,
} from "./index";
import type { WindowMode } from "nsh/desktop";

/**
 * The real per-cell video surface (`player-core`'s renderer, ADR 0001): the
 * `sourceId` is the cell's id and `visible` is the controller's own answer, so
 * the off-screen host drives exactly the prop the app's grid drives (review
 * N6). The renderer sends that value to the source on every frame, which is
 * what makes a stale prop observable in the native counters.
 */
type VideoCellView = { sourceId: string; cells: never[]; visible: boolean };
const VideoView = gpuView<VideoCellView, {}>("nativeplayer/video", {
  props: ["sourceId", "cells", "visible"],
});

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
const sessionState = signal("owned sessions 0 · playing 0 · paused 0 · all 0");
const sessionId = signal("no session");
const cellState = signal("one cell in the layout · visible");
const cleanupState = signal("cleanup: not run");
const renderState = signal("no render source");
const pauseMinimized = signal(true);
/** Whether the cursor's idle deadline is pending (review R3-M3). */
const cursorTimerArmed = signal(false);
/** Whether the policy was told a modal is open (review R3-M3). */
const modalOpen = signal(false);
/**
 * Whether `Windowing` still holds this window's per-window state (review
 * R3-M1): `no` after `dispose()`, which is what a leaked close would leave
 * `yes`.
 */
const windowInBridge = signal(false);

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
 * The render source this preview opened (its id is the cell id its `gpuView`
 * binds), as a signal so mounting the view follows opening it.
 */
const renderSource = signal<string | null>(null);
/** Whether the controller exists yet (the `ref` callback runs once it does). */
const controllerReady = signal(false);
/** Whether the layout shows that cell (the `gpuView` `visible` input). */
const cellVisibleInLayout = signal(true);
/**
 * The engine sessions **this preview** opened (review N5). Only these are
 * reported to the controller (`setWindowSessions`), counted in the read-out and
 * closed on cleanup — never `PlayerEngine.closeAll()`, which would close a
 * session another window (or another test in the same process) owns.
 */
let ownedSessions: string[] = [];
/**
 * Every session id this preview **ever** opened, in order, never cleared
 * (review R3-M2). Cleanup's proof of absence filters the engine's roster by
 * this list, so a second cleanup (the body's "Close", then `finally`'s
 * "Normalize") cannot make `owned sessions 0` a tautology about an array it
 * just emptied: `tracked` stays, and only a roster that really dropped them
 * answers `in roster 0`.
 */
let allOpenedSessionIds: string[] = [];
/**
 * Whether this preview already disposed its window's per-window state (review
 * R3-M1). The ref callback, `refresh()` and the quit listener keep running
 * after a close, so every bridge call that would re-create the forgotten
 * window is skipped once this is set (a closed window must not resurrect
 * itself just to fill a read-out).
 */
let previewDisposed = false;

/** Reads the controller's state into the preview's signals. */
function refresh(): void {
  if (controller === null || previewDisposed) {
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
  cursorTimerArmed.set(controller.isCursorTimerArmed());
  modalOpen.set(controller.isModalOpen());
  alwaysOnTop.set(controller.isAlwaysOnTop());
  powerMode.set(Windowing.powerMode());
  awayText.set(Windowing.isAway(WINDOW_ID) ? "yes" : "no");
  autoPaused.set(Windowing.autoPausedSessions(WINDOW_ID).length);
  pauseMinimized.set(Windowing.isPauseMinimized(WINDOW_ID));
  windowInBridge.set(Windowing.windowIds().includes(WINDOW_ID));
  refreshSessions();
}

/** Reads the engine's roster into the preview's signals, for **its** sessions. */
function refreshSessions(): void {
  const all = PlayerEngine.snapshot();
  const owned = all.filter((session) => ownedSessions.includes(session.id));
  const playingCount = owned.filter((session) => session.playback === "playing").length;
  // A session opened paused reports `stopped` until mpv says otherwise, so
  // "paused" is "not playing" — the same thing the roster means by a cell the
  // app or the user is not playing. `all` is a diagnostic only: the assertions
  // read the owned counts, which unrelated sessions cannot disturb (N5).
  const pausedCount = owned.length - playingCount;
  // `tracked` is every id this preview opened (never cleared, review R3-M2)
  // and `in roster` is how many of those the engine still holds: the pair is
  // the assertion that a close really closed, even when a second cleanup runs.
  const tracked = allOpenedSessionIds.length;
  const remaining = countOwnedInRoster(
    allOpenedSessionIds,
    all.map((session) => session.id),
  );
  sessionState.set(
    `owned sessions ${owned.length} · playing ${playingCount} · paused ${pausedCount}` +
      ` · tracked ${tracked} · in roster ${remaining} · all ${all.length}`,
  );
  sessionId.set(owned[0]?.id ?? "no session");
}

/** Opens one real, silent session and reports it as this window's own. */
function openSession(paused: boolean): void {
  // A real, silent `PlayerEngine` session on a generated clip: `ao=null` and
  // no volume, so nothing can be heard.
  const clip = VideoGrid.testMedia()[0];
  if (clip === undefined) {
    sessionState.set("no test clips (run scripts/make_test_media.sh)");
    return;
  }
  const id = paused
    ? PlayerEngine.createSessionPaused(clip, SILENT_OPTIONS)
    : PlayerEngine.createSession(clip, SILENT_OPTIONS);
  ownedSessions = [...ownedSessions, id];
  allOpenedSessionIds = [...allOpenedSessionIds, id];
  // The window owns exactly these sessions: its `pause_minimized` reducer
  // never sees another window's (review N3).
  controller?.setWindowSessions(ownedSessions);
  controller?.refreshPower(true);
  refresh();
}

/** Closes this preview's own sessions, and only those (review N5). */
function closeOwnedSessions(): void {
  const closing = ownedSessions;
  for (const id of closing) {
    try {
      PlayerEngine.closeSession(id);
    } catch {
      // Already closed (an end-of-file action, or a previous cleanup): the
      // roster is the truth and the read-out below reports it.
    }
  }
  ownedSessions = [];
  // `allOpenedSessionIds` is **not** touched: it is the proof of absence and
  // erasing it here is exactly the tautology R3-M2 named.
  controller?.setWindowSessions([]);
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

/**
 * The cell's real surface: the opened source (its id is the cell id) and the
 * controller's own `visible` answer. Reading `cellVisible` here is what makes
 * the prop follow `setCellVisible` and the window's away state (review N6).
 */
function renderCellView(): JSX.Element {
  const id = renderSource();
  if (id === null) {
    return <View class="flex-1" />;
  }
  return (
    <VideoView
      sourceId={id}
      cells={[]}
      visible={controller?.cellVisible(id) ?? false}
      class="flex-1"
      testID="preview-cell-view"
    />
  );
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
  previewDisposed = false;
  // A window that closes or unmounts **without** the app quitting forgets its
  // per-window state here (review R3-M1): the bridge's title memory, the
  // `pause_minimized` reducer, the cells and the owned sessions go with the
  // window, so a closed window can never keep the away aggregate (or the
  // display-sleep mode) from the grave. `dispose()` is synchronous and
  // idempotent, so the quit listener that follows changes nothing.
  cleanup(() => {
    disposePreviewWindow();
  });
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

        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Re-check window in bridge"
          testID="preview-recheck-bridge"
          onPress={() => reCheckWindowInBridge()}
        >
          <Text>Re-check window in bridge</Text>
        </Button>

        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Simulate late window mode event"
          testID="preview-late-mode-event"
          onPress={() => {
            handleWindowModeChange({ mode: "normal", minimized: true });
          }}
        >
          <Text>Simulate late window mode event</Text>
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
          {`Mode: ${windowMode()} · minimized: ${windowMinimized() ? "yes" : "no"}` +
            ` · window in bridge: ${windowInBridge() ? "yes" : "no"}`}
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
              openSession(false);
            }}
          >
            <Text>Load a playing session</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Load a paused session"
            onPress={() => {
              openSession(true);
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
              // pause matters). With nothing auto-paused (the window is not
              // away) the control pauses this preview's first **playing**
              // session, which is the same "explicit pause" the shell sends.
              const roster = PlayerEngine.snapshot();
              const owned = roster.filter((session) => ownedSessions.includes(session.id));
              const id =
                Windowing.autoPausedSessions(WINDOW_ID)[0] ??
                owned.find((session) => session.playback === "playing")?.id ??
                owned[0]?.id;
              if (id === undefined) {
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
            accessibilityLabel="Close this preview's sessions"
            onPress={() => {
              // Only this preview's own sessions (review N5): a shared process
              // keeps every other window's work.
              closeOwnedSessions();
              controller?.refreshPower(true);
              refresh();
            }}
          >
            <Text>Close this preview's sessions</Text>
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
        {/* The real per-cell surface (review N6): its `visible` prop is the
            controller's answer, read through the controller's signal, so
            `setCellVisible` and the window's away state both reach the
            renderer through the prop the app's grid uses. */}
        <View
          class="h-40 overflow-hidden rounded-(--radius) border border-border bg-video-bg"
          testID="preview-stage"
        >
          <If when={controllerReady() && renderSource() !== null}>
            {() => renderCellView()}
          </If>
        </View>
        <Row>
          <Button
            size="sm"
            accessibilityLabel="Open a render source"
            onPress={() => {
              if (renderSource() !== null) {
                return;
              }
              const clip = VideoGrid.testMedia()[0];
              if (clip === undefined) {
                renderState.set("no test clips (run scripts/make_test_media.sh)");
                return;
              }
              const id = VideoGrid.openSource(clip, true);
              renderSource.set(id);
              controller?.setCellVisible(id, cellVisibleInLayout());
              refreshRender();
            }}
          >
            <Text>Open a render source</Text>
          </Button>
          <Button
            size="sm"
            accessibilityLabel="Hide the cell in the layout"
            onPress={() => {
              cellVisibleInLayout.set(false);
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
              cellVisibleInLayout.set(true);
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
            ` · appkit: ${appkitHidden() ? "hidden" : "visible"}` +
            ` · timer: ${cursorTimerArmed() ? "armed" : "off"}` +
            ` · modal: ${modalOpen() ? "yes" : "no"}`}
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
 * restored, not away, **this preview's** sessions and render source closed, the
 * cursor shown and the timers cancelled. It is idempotent, and a test calls it
 * from `finally` so a failed assertion never leaves the machine's pointer
 * hidden or the window minimized. It never closes another window's work
 * (review N5).
 */
async function normalize(): Promise<void> {
  if (previewDisposed) {
    windowInBridge.set(Windowing.windowIds().includes(WINDOW_ID));
    cleanupState.set(cleanupLine());
    return;
  }
  if (controller === null) {
    return;
  }
  controller.clearTimers();
  controller.restore();
  if (Windowing.isAway(WINDOW_ID)) {
    controller.setAway(false);
  }
  closeOwnedSessions();
  const source = renderSource();
  if (source !== null) {
    VideoGrid.closeSource(source);
    renderSource.set(null);
    cellVisibleInLayout.set(true);
  }
  await controller.setPlaying(false);
  await controller.onFocusChange(true);
  await controller.setModalOpen(false);
  await controller.setPointerOverVideo(false);
  await controller.showCursorNow();
  controller.refreshPower(true);
  refresh();
  refreshRender();
  // Last, so every state above was still applied by the live controller: the
  // window's per-window state goes away with it (review R3-M1). `dispose()`
  // recomputes the display-sleep aggregate without this window, which is why
  // the "power" part of the read-out is read after it. Idempotent, so the
  // `finally` that presses Normalize again (or a close that already disposed)
  // issues nothing new.
  disposePreviewWindow();
  cleanupState.set(cleanupLine());
}

/**
 * The cleanup read-out: the cursor and AppKit agree, the window is restored,
 * **this preview's own** sessions are gone from the engine's roster (counted
 * from every id it opened, review R3-M2), the bridge no longer holds the
 * window's per-window state (review R3-M1) and no power assertion is held.
 */
function cleanupLine(): string {
  const cursor = Windowing.cursorState();
  return (
    `cleanup: cursor ${cursor.hidden ? "hidden" : "visible"}` +
    ` · appkit ${cursor.appkitHidden ? "hidden" : "visible"}` +
    ` · minimized ${windowMinimized() ? "yes" : "no"}` +
    ` · owned sessions ${ownedSessionsCount()}` +
    ` · tracked ${allOpenedSessionIds.length}` +
    ` · in roster ${remainingInRoster()}` +
    ` · window in bridge ${Windowing.windowIds().includes(WINDOW_ID) ? "yes" : "no"}` +
    ` · power ${Windowing.powerMode()}`
  );
}

/**
 * Forgets this window's per-window state in the bridge (review R3-M1): the
 * window closed, unmounted, or the test's Normalize ended the run. Also the
 * last read-out update, so the screen says `window in bridge: no` without
 * asking the bridge for the window it just forgot.
 */
function reCheckWindowInBridge(): void {
  windowInBridge.set(Windowing.windowIds().includes(WINDOW_ID));
  cleanupState.set(cleanupLine());
}

function handleWindowModeChange(event: {
  mode: WindowMode;
  minimized: boolean;
}): void {
  if (previewDisposed || controller === null) {
    reCheckWindowInBridge();
    return;
  }
  controller.onModeChange(event);
  refresh();
}

function disposePreviewWindow(): void {
  if (previewDisposed) {
    windowInBridge.set(Windowing.windowIds().includes(WINDOW_ID));
    cleanupState.set(cleanupLine());
    return;
  }
  previewDisposed = true;
  controller?.dispose();
  windowInBridge.set(Windowing.windowIds().includes(WINDOW_ID));
  cursorTimerArmed.set(controller?.isCursorTimerArmed() ?? false);
}

/**
 * How many of this preview's sessions the engine's roster still holds. After
 * cleanup this is 0 for the ids the preview opened and closed — a real check of
 * the roster, not of an array it just emptied (reviews N5/R3-M2).
 */
function ownedSessionsCount(): number {
  return remainingInRoster();
}

/** The roster absence check itself (see [`countOwnedInRoster`]). */
function remainingInRoster(): number {
  return countOwnedInRoster(
    allOpenedSessionIds,
    PlayerEngine.snapshot().map((session) => session.id),
  );
}

/** Applies the layout's visibility to the open render source, if any. */
function applyCell(): void {
  const source = renderSource();
  if (source === null) {
    return;
  }
  controller?.setCellVisible(source, cellVisibleInLayout());
}

/** Reads the render source's state into the preview's signals. */
function refreshRender(): void {
  const source = renderSource();
  if (source === null) {
    cellState.set("no render cell");
    renderState.set("no render source");
    return;
  }
  const visible = controller?.cellVisible(source) ?? false;
  cellState.set(
    `cell in the layout: ${cellVisibleInLayout() ? "shown" : "hidden"} · visible: ${
      visible ? "yes" : "no"
    }`,
  );
  const metrics = VideoGrid.metrics().find((entry) => entry.id === source);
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
      previewDisposed = false;
      controller = new WindowController(windowRef, { windowId: WINDOW_ID });
      controllerReady.set(true);
      controller.setWindowSessions(ownedSessions);
      void controller.configureCursor(true, 5_000).then(refresh);
      refresh();
      refreshRender();
    }}
    onFocusChange={(event) => {
      if (previewDisposed || controller === null) return;
      void controller.onFocusChange(event.focused).then(refresh);
    }}
    onModeChange={(event) => {
      handleWindowModeChange(event);
    }}
  >
    <Scroll class="flex-1" contentClass="bg-background" testID="preview-scroll">
      <Preview />
    </Scroll>
  </Window>
));

// The app-quit cleanup the shell's `App.tsx` gets too: the display-sleep
// assertion is released, a hidden cursor is shown, the timers stop and this
// window's per-window state is forgotten (`shutdown` ends in `dispose`), even
// when a test never ran its own `finally`.
Application.on("quit", async () => {
  await controller?.shutdown();
});
