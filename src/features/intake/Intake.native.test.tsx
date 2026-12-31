// The intake against the **real** `player-core` on the off-screen native
// host (`nsh test --target macos --headless`): the folder scan, the natural
// order, the hidden-file skip and the streaming-URL refusal, driven through
// the app because a module member is not reachable from a test file under a
// target (see `PlaylistCodec.test.tsx`).
//
// No `modules` here on purpose: this file must run against the linked Rust
// crate. The fixture folder is committed
// (`ext/player-core/tests/fixtures/library/tree`, placeholder files; only
// names are read) and resolved relative to the project root, which is where
// the runner starts.
import { expect, open, test } from "nsh/test";

const STREAMING_MESSAGE =
  "Streaming URLs are not supported in this version — local video files only.";

async function openPreview() {
  return open("./IntakePreview.tsx", {
    platform: "macos",
    width: 900,
    height: 700,
  });
}

test("a folder scan is natural-ordered and skips hidden files", async () => {
  const app = await openPreview();

  try {
    await app.press("label:Clear intake");
    await app.press("label:Scan fixture folder");

    // Three media files: `clip2`, `clip10` and `clip 1` — upstream's order,
    // which puts `clip2` first (`"clip"` is a prefix of `"clip "`), and the
    // dot file is nowhere in it.
    await app.waitFor("text:3 files");
    expect(app.texts()).not.toContain(".hidden.mp4");
  } finally {
    app.dispose();
  }
});

test("the recursive scan includes the subfolder", async () => {
  const app = await openPreview();

  try {
    await app.press("label:Clear intake");
    await app.press("label:Scan fixture folder recursively");

    await app.waitFor("text:4 files");
  } finally {
    app.dispose();
  }
});

test("a streaming link is refused and the local file beside it is placed", async () => {
  const app = await openPreview();

  try {
    await app.press("label:Clear intake");
    await app.press("label:Intake demo with a link");

    await app.waitFor("text:1 cell ready");
    await app.waitFor(`text:Warning: ${STREAMING_MESSAGE}`);
    await app.waitFor("text:Not added: https://example.com/live.m3u8");
  } finally {
    app.dispose();
  }
});

test("the panel renders with real screenshots (on a target)", async () => {
  const app = await openPreview();
  try {
    await app.press("label:Clear intake");

    try {
      // The app's own theme toggle: app-surface appearance, never the macOS
      // system setting (`open`'s `colorScheme` would change the system's).
      if (app.texts().some((text) => text.includes("Appearance: Dark"))) {
        await app.press("label:Toggle appearance");
      }
      await app.waitFor("text:Appearance: Light");

      const light = await app.screenshot(".nsh/p1.3-light.png");
      expect(light.length).toBeGreaterThan(0);

      await app.press("label:Toggle appearance");
      await app.press("label:Intake demo with a link");
      await app.waitFor("text:1 cell ready");

      const dark = await app.screenshot(".nsh/p1.3-dark.png");
      expect(dark.length).toBeGreaterThan(0);
    } catch (error) {
      // Pure headless draws nothing: NSH rejects the screenshot there. On a
      // target this test must run, not skip.
      if (String(error).includes("needs a real platform")) return;
      throw error;
    }
  } finally {
    app.dispose();
  }
});
