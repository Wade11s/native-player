// Test-only entry: renders the native panel read-back as text (P0.5, issue
// #6). `nsh test` opens it from `Panel.test.tsx`; nothing in the app imports
// it.
//
// Why an entry of its own: with `nsh test --target macos --headless` the
// native modules live in the app the test opens, so a module function can only
// be reached *through* a mounted component — not called from the test file.
// The probe therefore mounts like the real app and draws what
// `Panel.inspectOpenPanelDefaults()` / `inspectSavePanelDefaults()` read back
// from a real `NSOpenPanel`/`NSSavePanel` **without ever presenting one**.
// Under pure headless `nsh test` the same entry runs with no `NSApplication`,
// and the probe reports `appRunning=no` — the test asserts both.
import { mount, resource, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Panel, type PanelConfig } from "player-core";

const yes = (value: boolean) => (value ? "yes" : "no");

/** One panel's read-back as one greppable line. */
function describe(label: string, config: PanelConfig): string {
  return [
    `${label} kind=${config.kind === "" ? "-" : config.kind}`,
    `appRunning=${yes(config.appRunning)}`,
    `files=${yes(config.canChooseFiles)}`,
    `dirs=${yes(config.canChooseDirectories)}`,
    `multiple=${yes(config.allowsMultipleSelection)}`,
    `otherTypes=${yes(config.allowsOtherFileTypes)}`,
    `mkdir=${yes(config.canCreateDirectories)}`,
    `hidden=${yes(config.extensionHidden)}`,
    `hiddenExt=${yes(config.canSelectHiddenExtension)}`,
    `types=${config.allowedFileTypes.join(",")}`,
    `name=${config.nameFieldValue || "-"}`,
    `prompt=${config.prompt || "-"}`,
    `message=${config.message || "-"}`,
    `title=${config.title || "-"}`,
  ].join(" ");
}

function Probe() {
  // The pure helper surface, computed in the app (reachable from a test file
  // in both modes) so the conventions are asserted where they run.
  const uri = `uri=${Panel.fileUri("/Users/a/My Movies/x #1.mp4")}`;
  const path = `path=${Panel.pathFromFileUri("file:///Users/a/My%20Movies/x%20%231.mp4") ?? "-"}`;
  const plain = `plain=${Panel.pathFromFileUri("/Users/a/x.mp4") ?? "-"}`;
  const remote = `remote=${Panel.pathFromFileUri("https://example.com/x.mp4") ?? "-"}`;
  const share = `share=${Panel.pathFromFileUri("file://server/share/x.mp4") ?? "-"}`;
  const media = `media=${["/a/CLIP.MKV", "/a/track.flac", "/a/list.gpls"]
    .map((path) => (Panel.isMedia(path) ? "yes" : "no"))
    .join(",")}`;
  const extensions = `extensions=${Panel.videoExtensions().join(",")}`;
  // One resource so both lines settle together: the test waits for the save
  // line's terminal `kind=` and reads both.
  const report = resource(
    async () => ({
      open: describe("open", await Panel.inspectOpenPanelDefaults()),
      save: describe("save", await Panel.inspectSavePanelDefaults("My Grid")),
    }),
    {
      initialValue: {
        open: "open kind=pending",
        save: "save kind=pending",
      },
    },
  );
  return (
    <View class="flex-1 gap-1 bg-background p-4">
      <Text testID="probe-uri" class="text-xs text-foreground">
        {uri}
      </Text>
      <Text testID="probe-path" class="text-xs text-foreground">
        {path}
      </Text>
      <Text testID="probe-plain" class="text-xs text-foreground">
        {plain}
      </Text>
      <Text testID="probe-remote" class="text-xs text-foreground">
        {remote}
      </Text>
      <Text testID="probe-share" class="text-xs text-foreground">
        {share}
      </Text>
      <Text testID="probe-media" class="text-xs text-foreground">
        {media}
      </Text>
      <Text testID="probe-extensions" class="text-xs text-foreground">
        {extensions}
      </Text>
      <Text testID="probe-open" class="text-xs text-foreground">
        {report().open}
      </Text>
      <Text testID="probe-save" class="text-xs text-foreground">
        {report().save}
      </Text>
    </View>
  );
}

mount(() => (
  <Window id="main">
    <View class="flex-1 bg-background">
      <Probe />
    </View>
  </Window>
));
