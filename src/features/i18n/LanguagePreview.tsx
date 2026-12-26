// The i18n feature's headless test screen (P3.4, issue #28).
//
// It mounts the pieces a real window would: labels translated at render time
// (`tSource`/`tc`/`tPlural`), the overlay's labels, the error pair, the language
// selector and the credits dialog. The tests in `i18nReactive.test.tsx` drive
// it through `nsh test`'s pure-headless runner; no native panel, menu bar or
// screenshot is involved.
//
// A mount counter proves the language switch re-renders text **without**
// remounting the component that shows it: the counter is incremented in the
// component's body, which NSH runs once per mount.

import { ErrorBoundary, locale, mount, Scroll, signal, Text, View, type JSX } from "nsh";
import { Window } from "nsh/desktop";

import { Button } from "../../ui";
import { applyLanguageSetting, initializeI18n } from "./runtime";
import { errorDetails, overlayLabel, tPlural, tSource, tc } from "./index";
import { TranslationsCredits } from "./TranslationsCredits";

/** The last explicit language choice the buttons made (`-` before any). */
const applied = signal("-");
/** How many times `Labels` mounted (read when the check button is pressed). */
const mounts = signal(0);
/** The mount count of `Labels`, as a plain closure variable: writing a signal
 * in a component body would be a render-time write. */
let labelMounts = 0;
/** The URLs the credits asked to open (recorded, never opened). */
const opened = signal<string[]>([]);
/** Whether the credits dialog shows. */
const creditsOpen = signal(false);

/** The component whose text must change without remounting. */
function Labels() {
  labelMounts += 1;
  return (
    <View class="gap-1">
      <Text testID="label-mute">{tSource("Mute")}</Text>
      <Text testID="label-aspect">{tSource("Aspect Ratio")}</Text>
      <Text testID="label-subtitles">{tSource("Subtitles")}</Text>
      <Text testID="label-context">
        {tc("Actions", "Speed")}
      </Text>
      <Text testID="label-context-other">
        {tc("Show Overlay", "Speed")}
      </Text>
      <Text testID="label-videos">{tSource("Videos: {}", { args: [3] })}</Text>
      <Text testID="label-plural-1">{tPlural("%{count} video", "%{count} videos", 1)}</Text>
      <Text testID="label-plural-2">{tPlural("%{count} video", "%{count} videos", 2)}</Text>
      <Text testID="label-plural-0">{tPlural("%{count} video", "%{count} videos", 0)}</Text>
      <Text testID="label-fallback">{tSource("Close Video")}</Text>
      <Text testID="overlay-play" accessibilityLabel={tSource("Play")}>
        {overlayLabel("play")}
      </Text>
      <Text testID="error-message">{errorDetails("file", "mpv: cannot open /tmp/a.mkv").message}</Text>
      <Text testID="error-technical">
        {errorDetails("file", "mpv: cannot open /tmp/a.mkv").technicalDetails}
      </Text>
    </View>
  );
}

/** A component that throws while rendering, for the boundary check. */
function Explodes(): JSX.Element {
  throw new Error("this component fails on purpose");
}

function Screen() {
  // Every surface has its own dictionary: merge this app's catalogs before the
  // first label renders (the shell does the same once at startup).
  initializeI18n();
  // Runs once per open: reset the diagnostics so each test starts from zero.
  applied.set("-");
  labelMounts = 0;
  mounts.set(0);
  opened.set([]);
  creditsOpen.set(false);

  const switchTo = (setting: string): void => {
    applied.set(applyLanguageSetting(setting) ?? "system");
  };

  return (
    <View class="flex-1 gap-2 bg-background p-4">
      <Scroll class="h-[26rem]">
        <View class="gap-2">
          <Labels />
          <ErrorBoundary
            fallback={
              <Text testID="boundary-fallback">{tSource("Something went wrong.")}</Text>
            }
          >
            <Explodes />
          </ErrorBoundary>
          <Text testID="diag-locale">{`locale=${locale()}`}</Text>
          <Text testID="diag-applied">{`applied=${applied()}`}</Text>
          <Text testID="diag-mounts">{`mounts=${mounts()}`}</Text>
          <Text testID="diag-opened">{`opened=${opened().join(",")}`}</Text>

          <View class="flex-row gap-2">
            <Button size="sm" testID="lang-de" onPress={() => switchTo("de_DE")}>
              <Text>de</Text>
            </Button>
            <Button size="sm" testID="lang-ja" onPress={() => switchTo("ja_JP")}>
              <Text>ja</Text>
            </Button>
            <Button size="sm" testID="lang-fr" onPress={() => switchTo("fr_FR")}>
              <Text>fr</Text>
            </Button>
            <Button size="sm" testID="lang-ar" onPress={() => switchTo("ar_SA")}>
              <Text>ar</Text>
            </Button>
            <Button size="sm" testID="lang-en" onPress={() => switchTo("en_US")}>
              <Text>en</Text>
            </Button>
            <Button size="sm" testID="lang-system" onPress={() => switchTo("system")}>
              <Text>system</Text>
            </Button>
            <Button size="sm" testID="check-mounts" onPress={() => mounts.set(labelMounts)}>
              <Text>mounts</Text>
            </Button>
          </View>

          <Button size="sm" testID="open-credits" onPress={() => creditsOpen.set(true)}>
            <Text>credits</Text>
          </Button>
          <TranslationsCredits
            open={creditsOpen()}
            onOpenChange={(event) => creditsOpen.set(event.open)}
            onOpenUrl={(url) => opened.set([...opened(), url])}
          />
        </View>
      </Scroll>
    </View>
  );
}

mount(() => (
  <Window id="main">
    <Screen />
  </Window>
));
