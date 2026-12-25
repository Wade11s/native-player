// The cursor timing host: a controller over a recording stand-in window with
// the real `Windowing` module, and read-outs the manual-clock test looks at.
//
// It exists because the auto-hide timer is the controller's, not a signal's:
// `windowCursorTiming.test.tsx` opens this screen with a **manual clock**, moves
// the clock past the timeout, then presses "Read state" to see what the timer
// did. Nothing here opens a real window, decodes a video or touches the
// pointer: a pure headless run keeps the AppKit calls refused, so the policy's
// answers (hidden, counters) are what is asserted.
import { type JSX, mount, signal, Text, View } from "nsh";
import { Button, Switch } from "../../ui";
import { type WindowHandle, WindowController } from "./index";

/** This host's window id (see the preview's note: per-window state is keyed). */
const WINDOW_ID = `cursor-host-${Math.random().toString(36).slice(2, 10)}`;
/** The idle timeout every test drives (ms). */
const TIMEOUT_MS = 5_000;

/**
 * The controller's window: a stand-in with no real window behind it, so this
 * host runs in a pure headless process (no `Window`, no AppKit).
 */
const standInWindow: WindowHandle = {
  id: WINDOW_ID,
  set() {},
  state: () => null,
  setMode() {},
  minimize() {},
  restore() {},
};

const controller = new WindowController(standInWindow, { windowId: WINDOW_ID });

const cursorText = signal("cursor —");
const playing = signal(false);
const overVideo = signal(false);
const keptOverlay = signal(false);
const focused = signal(true);
const modalOpen = signal(false);

/** Reads the controller's state into the read-out. */
function read(): void {
  const view = controller.cursorState();
  if (view === null) {
    cursorText.set("cursor: no answer yet");
    return;
  }
  cursorText.set(
    `cursor: ${view.hidden ? "hidden" : "visible"}` +
      ` · hide ${view.hideCalls} · unhide ${view.unhideCalls}` +
      ` · armed ${controller.cursorTimerArmed() ? "yes" : "no"}` +
      ` · enabled ${view.enabled ? "yes" : "no"}`,
  );
}

function Row(props: { children?: JSX.Element }) {
  return <View class="flex-row flex-wrap items-center gap-2">{props.children}</View>;
}

function Host() {
  return (
    <View class="flex-1 gap-4 bg-background p-6">
      <Text role="header" class="text-base font-semibold text-foreground">
        Cursor timing
      </Text>
      <Text testID="cursor-state" class="text-sm text-foreground">
        {cursorText()}
      </Text>
      <Row>
        <Switch
          checked={playing()}
          accessibilityLabel="A video is playing"
          onChange={({ checked }) => {
            playing.set(checked);
            void controller.setPlaying(checked).then(read);
          }}
        >
          <Text class="text-xs text-foreground">Playing</Text>
        </Switch>
        <Switch
          checked={overVideo()}
          accessibilityLabel="The pointer is over the video"
          onChange={({ checked }) => {
            overVideo.set(checked);
            void controller.setPointerOverVideo(checked).then(read);
          }}
        >
          <Text class="text-xs text-foreground">Over video</Text>
        </Switch>
        <Switch
          checked={keptOverlay()}
          accessibilityLabel="The pointer is over the video's controls"
          onChange={({ checked }) => {
            keptOverlay.set(checked);
            void controller.setPointerOverKeptOverlay(checked).then(read);
          }}
        >
          <Text class="text-xs text-foreground">Kept overlay</Text>
        </Switch>
        <Switch
          checked={focused()}
          accessibilityLabel="The window has the focus"
          onChange={({ checked }) => {
            focused.set(checked);
            void controller.onFocusChange(checked).then(read);
          }}
        >
          <Text class="text-xs text-foreground">Focused</Text>
        </Switch>
        <Switch
          checked={modalOpen()}
          accessibilityLabel="A modal is open"
          onChange={({ checked }) => {
            modalOpen.set(checked);
            void controller.setModalOpen(checked).then(read);
          }}
        >
          <Text class="text-xs text-foreground">Modal</Text>
        </Switch>
      </Row>
      <Row>
        <Button
          size="sm"
          accessibilityLabel="Read state"
          onPress={() => {
            read();
          }}
        >
          <Text>Read state</Text>
        </Button>
        <Button
          size="sm"
          accessibilityLabel="Note activity"
          onPress={() => {
            void controller.noteActivity().then(read);
          }}
        >
          <Text>Activity</Text>
        </Button>
        <Button
          size="sm"
          accessibilityLabel="Report an unchanged playback tick"
          onPress={() => {
            // The shell reports `playing` from the engine roster on every
            // refresh, and the roster also changes on progress: the same value
            // arriving again is the regression case (review N2). It is not
            // activity and must not move an armed deadline.
            playing.set(true);
            void controller.setPlaying(true).then(read);
          }}
        >
          <Text>Tick</Text>
        </Button>
        <Button
          size="sm"
          accessibilityLabel="Turn the cursor setting on"
          onPress={() => {
            void controller.configureCursor(true, TIMEOUT_MS).then(read);
          }}
        >
          <Text>Cursor on</Text>
        </Button>
        <Button
          size="sm"
          accessibilityLabel="Turn the cursor setting off"
          onPress={() => {
            void controller.configureCursor(false, TIMEOUT_MS).then(read);
          }}
        >
          <Text>Cursor off</Text>
        </Button>
        <Button
          size="sm"
          accessibilityLabel="Show the cursor now"
          onPress={() => {
            void controller.showCursorNow().then(read);
          }}
        >
          <Text>Show cursor</Text>
        </Button>
      </Row>
    </View>
  );
}

mount(() => {
  void controller.configureCursor(true, TIMEOUT_MS).then(read);
  return <Host />;
});
