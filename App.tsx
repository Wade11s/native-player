import {
  colorScheme,
  createMotion,
  ErrorBoundary,
  mount,
  setColorScheme,
  signal,
  Text,
  View,
} from "nsh";
import { Window } from "nsh/desktop";
import { PlayerCore } from "player-core";
import { Button, Icon, motion, Slider, Switch } from "./src/ui";

// The Rust core's version, read once at module scope (a synchronous call).
const CORE_VERSION = PlayerCore.version();

/**
 * The bootstrap shell: the media-first canvas with a centered card proving
 * the TSX → Rust bridge (`PlayerCore.version()`), the theme toggle, and a
 * sample of the `src/ui` controls. The video grid replaces it in Phase 1.
 */
function Shell() {
  // Entrance: rise 8 pt, fade in, from 0.97 scale — `slow` (360 ms)
  // ease-out (`DESIGN.md` motion inventory). Under reduced motion NSH
  // lands the motion where it ends without moving, so the card shows at
  // once.
  const enter = createMotion({
    initial: { opacity: 0, translateY: motion.enterRise, scale: motion.enterScale },
    enter: {
      keyframes: {
        opacity: [0, 1],
        translateY: [motion.enterRise, 0],
        scale: [motion.enterScale, 1],
      },
      duration: motion.slow,
      easing: "easeOut",
    },
  });

  const dark = () => colorScheme() === "dark";
  const muted = signal(false);
  const volume = signal(80);

  return (
    <View class="flex-1 items-center justify-center bg-video-bg p-6">
      <View
        style={enter.style}
        testID="shell-card"
        class={`w-96 max-w-full gap-5 rounded-(--radius) border border-border bg-card p-6 shadow-lg transition-colors duration-[${motion.fast}ms] ease-out motion-reduce:transition-none`}
      >
        <View class="gap-1">
          <Text role="header" class="text-base font-semibold text-foreground">
            NativePlayer
          </Text>
          <Text testID="core-version" class="text-sm text-muted-foreground">
            {`player-core ${CORE_VERSION}`}
          </Text>
        </View>

        <View class="flex-row items-center justify-between gap-3">
          <Text testID="scheme-label" class="text-sm text-muted-foreground">
            {`Appearance: ${dark() ? "Dark" : "Light"}`}
          </Text>
          <Button
            variant="outline"
            size="sm"
            accessibilityLabel="Toggle color scheme"
            testID="theme-toggle"
            onPress={() => setColorScheme(dark() ? "light" : "dark")}
            class="w-24"
          >
            {/* The glyph swap: sun and moon cross-fade, `base` (240 ms). */}
            <View class="relative size-4">
              <View
                class={`absolute inset-0 items-center justify-center transition-opacity duration-[${motion.base}ms] ease-in-out motion-reduce:transition-none`}
                style={{ opacity: dark() ? 0 : 1 }}
              >
                <Icon name="sun" size={14} />
              </View>
              <View
                class={`absolute inset-0 items-center justify-center transition-opacity duration-[${motion.base}ms] ease-in-out motion-reduce:transition-none`}
                style={{ opacity: dark() ? 1 : 0 }}
              >
                <Icon name="moon" size={14} />
              </View>
            </View>
            <Text>{dark() ? "Light" : "Dark"}</Text>
          </Button>
        </View>

        <View class="flex-row items-center justify-between gap-3">
          <Text class="text-sm text-foreground">Mute audio</Text>
          <View class="flex-row items-center gap-2">
            <Text testID="mute-value" class="text-xs text-muted-foreground">
              {muted() ? "On" : "Off"}
            </Text>
            <Switch
              checked={muted()}
              onChange={({ checked }) => muted.set(checked)}
              accessibilityLabel="Mute audio"
              testID="switch-mute"
            />
          </View>
        </View>

        <View class="gap-2">
          <View class="flex-row items-center justify-between gap-3">
            <Text class="text-sm text-foreground">Volume</Text>
            <Text testID="volume-value" class="text-xs text-muted-foreground">
              {`${volume()}%`}
            </Text>
          </View>
          <Slider
            value={volume()}
            min={0}
            max={100}
            accessibilityLabel="Volume"
            testID="slider-volume"
            onChange={({ value }) =>
              volume.set(typeof value === "number" ? value : value[1])
            }
          />
        </View>

        <Text class="text-xs text-muted-foreground">
          A placeholder shell — the video grid lands in Phase 1.
        </Text>
      </View>
    </View>
  );
}

function App() {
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
      <Shell />
    </ErrorBoundary>
  );
}

mount(() => (
  <Window id="main">
    <View class="flex-1 bg-background">
      <App />
    </View>
  </Window>
));
