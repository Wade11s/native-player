// The intake panel's off-screen host: what `src/features/intake/Intake.native.test.tsx`
// opens under `nsh test --target macos --headless`, the same shape as
// `src/ui/gallery.tsx` is for the controls.
//
// It mounts the real `IntakePanel` and, beside it, the three actions a test
// needs to drive with no pointer on the machine: scan the committed fixture
// folder, scan it recursively, and plan a list holding one local fixture file
// plus a streaming URL (the case the app refuses).
//
// The fixture folder is a committed tree of placeholder files
// (`ext/player-core/tests/fixtures/library/tree`); the scan reads names, so
// nothing is decoded and no test media is needed.
import { colorScheme, mount, setColorScheme, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "../../ui";
import { IntakePanel } from "./IntakePanel";
import { intake, scanFolder } from "./intakeStore";

/** The committed fixture tree, relative to the project root. */
const FIXTURE_DIR = "ext/player-core/tests/fixtures/library/tree";

function Preview() {
  return (
    <View class="flex-1 items-center justify-center gap-4 bg-background p-6">
      <IntakePanel />
      <View class="w-96 max-w-full gap-2 rounded-(--radius) border border-border bg-card p-4">
        <Text class="text-xs text-muted-foreground">
          Off-screen test host: the controls below drive the real `Library`
          module.
        </Text>
        <Text testID="preview-appearance" class="text-xs text-muted-foreground">
          {`Appearance: ${colorScheme() === "dark" ? "Dark" : "Light"}`}
        </Text>
        <View class="flex-row flex-wrap items-center gap-2">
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
          <Button
            variant="secondary"
            size="sm"
            accessibilityLabel="Scan fixture folder"
            testID="preview-scan"
            onPress={() => {
              // The store reports a failure in the panel; this host has no
              // second place to show it, so the rejection ends here.
              void scanFolder(FIXTURE_DIR, false).catch(() => {});
            }}
          >
            <Text>Scan fixture</Text>
          </Button>
          <Button
            variant="secondary"
            size="sm"
            accessibilityLabel="Scan fixture folder recursively"
            testID="preview-scan-recursive"
            onPress={() => {
              void scanFolder(FIXTURE_DIR, true).catch(() => {});
            }}
          >
            <Text>Scan recursive</Text>
          </Button>
          <Button
            variant="secondary"
            size="sm"
            accessibilityLabel="Intake demo with a link"
            testID="preview-intake"
            onPress={() => {
              void intake([
                `${FIXTURE_DIR}/clip2.mp4`,
                "https://example.com/live.m3u8",
              ]).catch(() => {});
            }}
          >
            <Text>Intake demo</Text>
          </Button>
        </View>
      </View>
    </View>
  );
}

mount(() => (
  <Window id="main">
    <View class="flex-1 bg-background">
      <Preview />
    </View>
  </Window>
));
