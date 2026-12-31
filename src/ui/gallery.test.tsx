// The `ui` layer's tests, driven through the gallery (`./gallery.tsx`),
// which mounts every control. Cross-mode: this file runs green under BOTH
// pure headless `nsh test` and the off-screen native host
// `nsh test --target macos --headless` (no `modules` stand-ins here).
import { type App, expect, open, test } from "nsh/test";

// A desktop `platform` runs under every desktop target, and `width`/`height`
// are honored on desktops.
async function openGallery() {
  return open("./gallery.tsx", {
    platform: "macos",
    width: 1280,
    height: 800,
  });
}

test("button variant and icon tone restyle after mount (reactive props)", async () => {
  const app: App = await openGallery();
  try {
    expect(app.texts()).toContain("variant: primary · tone: primary");
    // Pressing cycles the signals the Button's variant and the Icon's tone
    // are bound to: the components read their props in JSX bindings, so the
    // restyle happens without remounting them.
    await app.press("label:Cycle variant");
    await app.waitFor("text:variant: ghost · tone: muted-foreground");
    expect(app.texts()).not.toContain("variant: primary · tone: primary");
    // And back.
    await app.press("label:Cycle variant");
    await app.waitFor("text:variant: primary · tone: primary");
  } finally {
    app.dispose();
  }
});

test("the select opens, chooses an option, and follows the value", async () => {
  const app: App = await openGallery();
  try {
    expect(app.texts()).toContain("Quality: high");
    await app.press("label:Playback quality");
    // On a real host the popup is a platform window of its own that shows
    // after the trigger's press step has resolved; wait for the option to
    // be on screen before pressing it (headless shows it at once). A real
    // host under load can take seconds, hence the explicit timeout.
    await app.waitFor("text:Best", { timeout: 15_000 });
    await app.press("text:Best");
    await app.waitFor("text:Quality: best");
    // Choosing closed the popup: the trigger holds the chosen title.
    expect(app.texts()).toContain("Best");
    expect(app.texts()).not.toContain("Quality: high");
  } finally {
    app.dispose();
  }
});

test("the dialog opens, cancels, reopens, and confirms", async () => {
  const app: App = await openGallery();
  try {
    // Like the Select popup, a dialog is a platform window that shows after
    // the opening press step has resolved; every appearance is waited for.
    await app.press("text:Show dialog");
    await app.waitFor("text:Reset settings?", { timeout: 15_000 });
    expect(app.texts()).toContain("The action cannot be undone.");
    // Cancel closes it and resets nothing.
    await app.press("role:button[Cancel]");
    await app.waitFor("text:Reset settings?", { state: "gone", timeout: 15_000 });
    expect(app.shows("id:gallery-reset")).toBe(false);
    // Escape closes it too.
    await app.press("text:Show dialog");
    await app.waitFor("text:Reset settings?", { timeout: 15_000 });
    await app.keyboard.press("escape");
    await app.waitFor("text:Reset settings?", { state: "gone", timeout: 15_000 });
    // Confirm resets.
    await app.press("text:Show dialog");
    await app.waitFor("text:Reset settings?", { timeout: 15_000 });
    await app.press("role:button[Reset]");
    await app.waitFor("id:gallery-reset", { timeout: 15_000 });
    expect(app.texts()).toContain("Settings were reset.");
  } finally {
    app.dispose();
  }
});

test("the field edits and submits with object payloads", async () => {
  const app: App = await openGallery();
  try {
    await app.type("label:Nickname", "grid");
    await app.submit("label:Nickname");
    await app.waitFor("id:gallery-submitted");
    expect(app.texts()).toContain("Submitted: grid");
  } finally {
    app.dispose();
  }
});
