// The native panel surface (P0.5, issue #6).
//
// One file, green under BOTH pure headless `nsh test` and the off-screen
// native host `nsh test --target macos --headless`. Everything is asserted
// through the app: `tests/panel-probe.tsx` mounts like the real app, draws the
// path/media helper results, and draws what
// `Panel.inspectOpenPanelDefaults()` / `inspectSavePanelDefaults()` read back
// from a real `NSOpenPanel` / `NSSavePanel` **without ever presenting one**.
//
// A test file cannot call a native module's functions directly under
// `--target` (they live in the app the test opens), so calling them here would
// only prove the placeholder throws; going through a mounted component is what
// exercises the real Rust crate in both modes.
//
// No test opens a panel: an open panel waits for a human click, so a test that
// showed one would hang forever. `inspect*` builds and reads the panel only.
import { expect, open, test } from "nsh/test";

/** Opens the probe entry and waits until it has drawn its read-back. */
async function openProbe() {
  const app = await open("./tests/panel-probe.tsx", {
    platform: "macos",
    width: 900,
    height: 700,
  });
  // The probe draws its read-back once both panels are configured; until then
  // the line says `pending`.
  await app.waitFor("text:/save kind=(save|-)/");
  return app;
}

test("the path and media conventions cross the bridge", async () => {
  const app = await openProbe();
  const line = (prefix: string) =>
    app.texts().find((text) => text.startsWith(prefix)) ?? "";

  expect(line("uri=")).toBe("uri=file:///Users/a/My%20Movies/x%20%231.mp4");
  expect(line("path=")).toBe("path=/Users/a/My Movies/x #1.mp4");
  expect(line("plain=")).toBe("plain=/Users/a/x.mp4");
  expect(line("remote=")).toBe("remote=-");
  expect(line("share=")).toBe("share=-");
  expect(line("media=")).toBe("media=yes,yes,no");
  expect(line("extensions=")).toContain("mp4,m4v,mov,mkv,avi,webm");
  expect(line("extensions=")).not.toContain("gpls");
});

test("the panel configuration is read back without showing a panel", async () => {
  const app = await openProbe();
  const line = (prefix: string) =>
    app.texts().find((text) => text.startsWith(prefix)) ?? "";
  const openLine = line("open kind=");
  const saveLine = line("save kind=");

  expect(openLine.length > 0).toBe(true);
  expect(saveLine.length > 0).toBe(true);
  if (openLine.includes("appRunning=yes")) {
    // The native host: a real NSOpenPanel configured for multiple video files.
    expect(openLine).toContain("kind=open appRunning=yes files=yes dirs=no multiple=yes");
    expect(openLine).toContain("otherTypes=no mkdir=no hidden=no hiddenExt=no");
    expect(openLine).toContain(
      "types=mp4,m4v,mov,mkv,avi,webm,mpg,mpeg,ts,m2ts,mts,wmv,flv,3gp,ogv",
    );
    expect(openLine).toContain("prompt=Open");
    expect(openLine).toContain("message=Choose videos to play.");
    expect(openLine).toContain("title=Open Videos");

    // A real NSSavePanel configured for `.gpls`: one type, the name field
    // already carrying the extension. `hidden=no`: AppKit ignores the
    // hidden-extension flag unless the user may toggle it, and toggling would
    // let a save answer lose `.gpls` (the answer is normalized instead).
    expect(saveLine).toContain("kind=save appRunning=yes files=no dirs=no multiple=no");
    expect(saveLine).toContain("otherTypes=no mkdir=yes hidden=no hiddenExt=no");
    expect(saveLine).toContain("types=gpls");
    expect(saveLine).toContain("name=My Grid.gpls");
    expect(saveLine).toContain("prompt=Save");
    expect(saveLine).toContain("message=Name the GridPlayer playlist.");
    expect(saveLine).toContain("title=Save Playlist");
  } else {
    // No `NSApplication` (the headless engine): the probe reports that instead
    // of building a panel, and nothing on screen waits for a click.
    expect(openLine).toContain("appRunning=no");
    expect(openLine).toContain("kind=-");
    expect(saveLine).toContain("appRunning=no");
    expect(saveLine).toContain("kind=-");
  }
});
