import { mount, Text, View } from "nsh";
import { currentWindow, Window } from "nsh/desktop";

import { ErrorBoundary } from "nsh";
import { Button } from "./src/ui";
import { AppShell } from "./src/features/shell/AppShell";

let mainWindowCloseHandler: (() => void) | null = null;

function App() {
  const win = currentWindow();
  const windowControls = {
    setFullscreen: (enabled: boolean) => {
      win.setMode(enabled ? "fullScreen" : "normal");
    },
    setAlwaysOnTop: (enabled: boolean) => {
      win.set({ level: enabled ? "floating" : "normal" });
    },
    minimize: () => {
      win.minimize();
    },
    toggleMaximize: () => {
      win.setMode(win.state()?.mode === "maximized" ? "normal" : "maximized");
    },
  };
  return (
    <ErrorBoundary
      fallback={(error, reset) => (
        <View class="flex-1 items-center justify-center bg-background p-6">
          <View class="w-96 max-w-full gap-4 rounded-(--radius) border border-destructive/30 bg-card p-6">
            <Text role="header" class="text-base font-semibold text-foreground">
              Something went wrong
            </Text>
            <Text class="text-sm text-muted-foreground">{String(error)}</Text>
            <Button variant="outline" onPress={reset} class="self-start">
              <Text>Try again</Text>
            </Button>
          </View>
        </View>
      )}
    >
      <AppShell
        windowDragStripPt={WINDOW_TITLE_BAR_PT}
        windowControls={windowControls}
        registerCloseHandler={(handler) => {
          mainWindowCloseHandler = handler === null ? null : () => handler(() => win.close());
        }}
      />
    </ErrorBoundary>
  );
}

// The root window is the player: a HIDDEN title bar (ADR 0036) puts the dark
// `bg-video-bg` canvas on the window's top edge instead of under a light system
// title bar strip. macOS keeps its traffic lights (`controls: "system"`), and
// `title` stays so the Dock, the app switcher and accessibility still name the
// window. `PlaybackCanvas` keeps its top-left cell's title pill clear of those
// lights and owns the explicit window-drag strip (`desktop={{ windowDrag }}`).
/** The root window's hidden title bar height in points (ADR 0036): shared by
 * `<Window>` and the canvas's explicit window-drag strip so they never drift. */
const WINDOW_TITLE_BAR_PT = 28;

mount(() => (
  <Window
    id="main"
    title="NativePlayer"
    defaultSize={{ width: 1440, height: 900 }}
    titleBar={{ style: "hidden", height: WINDOW_TITLE_BAR_PT }}
    smoothWheel={true}
    closeOnPress={false}
    onClosePress={() => {
      if (mainWindowCloseHandler !== null) {
        mainWindowCloseHandler();
      }
    }}
  >
    <View class="h-full flex-1 bg-video-bg">
      <App />
    </View>
  </Window>
));
