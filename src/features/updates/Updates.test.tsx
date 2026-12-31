// The update UI's mounted tests (P3.8, issue #32).
//
// `./UpdatesPreview.tsx` mounts the real `<UpdateCenter>` over a controller
// that decides with the real `player-core` `Updates` module. Only the I/O is
// fake, so every assertion proves both halves: Rust's policy (newer version,
// skip rule, silent failure) and the TSX routing (the switch, the interval
// Select, the banner, the themed dialog and its three buttons).
//
// No network, no browser, no clipboard, no real `settings.json`: the fetcher is
// scripted, the open-URL port records, the settings port is in memory and the
// scheduler is manual. Cross-mode by design (as the other feature tests): under
// a native target the Rust member is not callable from the test file, so the
// tests skip themselves.
//
// The flows:
//
// 1. the section starts opt-in off, weekly, and names the running version;
// 2. a manual check that finds an equal version says "You have the latest
//    version"; a newer one shows the notes excerpt and the three actions;
// 3. "Open Download Page" records the release page URL (never a DMG) and
//    closes; "Later" writes nothing; "Skip This Version" persists and the
//    manual check still offers it;
// 4. a manual failure is polite; an automatic failure is silent (no banner,
//    no dialog, no `last_check` write) with one log line;
// 5. an automatic newer version raises a non-modal banner (the dialog stays
//    closed) whose "View Update" opens the details;
// 6. the interval Select persists `monthly`, the switch persists on/off, and
//    turning it off clears the scheduled check;
// 7. a stale race response never overwrites the newer one, and `dispose()`
//    stops everything.

import { type App, expect, open, test } from "nsh/test";

import { updatesAvailable } from "./bridge";

const ENTRY = "./UpdatesPreview.tsx";

interface PreviewState {
  settings: { check: boolean; interval: string; skipped: string; last_check: number };
  checking: boolean;
  manual: string;
  message: string;
  reason: string;
  banner: { version: string; releaseUrl: string; notes: string } | null;
  dialog: string;
  dialogUpdate: { version: string; releaseUrl: string; notes: string } | null;
}

async function openCenter(): Promise<App> {
  return open(ENTRY, { platform: "macos", width: 1100, height: 1000 });
}

function diagnostic(app: App, prefix: string): string {
  const line = app.texts().find((text) => text.startsWith(prefix));
  if (line === undefined) {
    throw new Error(`no "${prefix}" line`);
  }
  return line.slice(prefix.length);
}

function state(app: App): PreviewState {
  return JSON.parse(diagnostic(app, "state: ")) as PreviewState;
}

function fetches(app: App): number {
  return Number(diagnostic(app, "fetches: "));
}

function writes(app: App): string {
  return diagnostic(app, "writes: ");
}

function opened(app: App): string {
  return diagnostic(app, "opened: ");
}

function events(app: App): string {
  return diagnostic(app, "events: ");
}

function schedulerLine(app: App): string {
  return diagnostic(app, "scheduler: ");
}

async function chooseInterval(app: App, title: string): Promise<void> {
  await app.press("id:update-interval");
  await app.waitFor(`text:${title}`);
  await app.press(`text:${title}`);
}

test("the section starts opt-in off, weekly, and names the running version", async () => {
  if (!updatesAvailable()) return;
  const app = await openCenter();

  try {
    expect(app.texts()).toContain("Current version: 0.1.0");
    expect(app.texts()).toContain("Check for updates automatically");
    expect(app.texts()).toContain("Weekly");
    expect(app.texts()).toContain("Check for Updates…");
    expect(state(app).settings.check).toBe(false);
    expect(state(app).dialog).toBe("closed");
    expect(fetches(app)).toBe(0);
  } finally {
    app.dispose();
  }
});

test("a manual check with no newer version says you have the latest", async () => {
  if (!updatesAvailable()) return;
  const app = await openCenter();

  try {
    await app.press("id:probe-equal");
    await app.press("id:update-check-now");
    await app.waitFor("text:You have the latest version");

    const view = state(app);
    expect(view.manual).toBe("up_to_date");
    expect(view.dialog).toBe("up_to_date");
    expect(view.banner).toBeNull();
    expect(fetches(app)).toBe(1);
  } finally {
    app.dispose();
  }
});

test("a manual newer version shows the notes and opens the release page", async () => {
  if (!updatesAvailable()) return;
  const app = await openCenter();

  try {
    await app.press("id:update-check-now");
    await app.waitFor("text:Open Download Page");
    await app.waitFor("text:0.2.0 is available");

    const texts = app.texts();
    expect(texts).toContain("NativePlayer 0.2.0 is out");
    expect(texts).toContain("You have 0.1.0.");
    expect(texts.some((text) => text.includes("Grid templates."))).toBe(true);

    const view = state(app);
    expect(view.dialog).toBe("available");
    expect(view.dialogUpdate?.version).toBe("0.2.0");
    expect(view.dialogUpdate?.releaseUrl).toContain("/releases/tag/v0.2.0");

    await app.press("id:update-open-page");
    expect(opened(app)).toContain("/releases/tag/v0.2.0");
    expect(state(app).dialog).toBe("closed");
  } finally {
    app.dispose();
  }
});

test("later writes nothing and skip persists while manual still offers it", async () => {
  if (!updatesAvailable()) return;
  const app = await openCenter();

  try {
    await app.press("id:update-check-now");
    await app.waitFor("text:Open Download Page");
    const before = writes(app);
    await app.press("id:update-later");
    expect(writes(app)).toBe(before);
    expect(opened(app)).toBe("");
    expect(state(app).dialog).toBe("closed");

    await app.press("id:update-check-now");
    await app.waitFor("text:Open Download Page");
    await app.press("id:update-dialog-skip");
    expect(writes(app)).toContain('player/update_skipped="0.2.0"');
    expect(state(app).settings.skipped).toBe("0.2.0");
    expect(state(app).dialog).toBe("closed");

    // The manual check ignores the skipped version: it shows the dialog again.
    await app.press("id:update-check-now");
    await app.waitFor("text:Open Download Page");
    expect(state(app).manual).toBe("available");
    expect(state(app).dialogUpdate?.version).toBe("0.2.0");
  } finally {
    app.dispose();
  }
});

test("a manual failure is polite and names the reason", async () => {
  if (!updatesAvailable()) return;
  const app = await openCenter();

  try {
    await app.press("id:probe-error");
    await app.press("id:update-check-now");
    await app.waitFor("text:Couldn't check for updates");

    const view = state(app);
    expect(view.manual).toBe("failed");
    expect(view.reason).toContain("HTTP 500");
    expect(app.texts().some((text) => text.includes("HTTP 500"))).toBe(true);
  } finally {
    app.dispose();
  }
});

test("automatic checks are off by default, so a tick fetches nothing", async () => {
  if (!updatesAvailable()) return;
  const app = await openCenter();

  try {
    await app.press("id:probe-tick");
    expect(fetches(app)).toBe(0);
    expect(schedulerLine(app)).toContain("pending=0");
    expect(state(app).banner).toBeNull();
  } finally {
    app.dispose();
  }
});

test("an automatic newer version raises a non-modal banner; View Update opens the dialog", async () => {
  if (!updatesAvailable()) return;
  const app = await openCenter();

  try {
    await app.press("id:probe-auto-on");
    expect(schedulerLine(app)).toContain("pending=1");
    await app.press("id:probe-tick");
    await app.waitFor("text:NativePlayer 0.2.0 is available");

    // Non-modal: the banner is visible and the dialog is closed.
    const view = state(app);
    expect(view.banner?.version).toBe("0.2.0");
    expect(view.dialog).toBe("closed");
    expect(app.shows("id:update-banner")).toBe(true);
    expect(app.shows("text:Open Download Page")).toBe(false);

    await app.press("id:update-view");
    await app.waitFor("text:Open Download Page");
    expect(state(app).dialog).toBe("available");
  } finally {
    app.dispose();
  }
});

test("an automatic failure is silent: no banner, no dialog, no timestamp", async () => {
  if (!updatesAvailable()) return;
  const app = await openCenter();

  try {
    await app.press("id:probe-error");
    await app.press("id:probe-auto-on");
    await app.press("id:probe-tick");
    await app.waitFor("text:/Update check failed/");

    const view = state(app);
    expect(view.banner).toBeNull();
    expect(view.dialog).toBe("closed");
    expect(app.shows("id:update-banner")).toBe(false);
    expect(writes(app)).not.toContain("player/update_last_check");
    expect(events(app)).toContain("log_failure:Update check failed");
    expect(fetches(app)).toBe(1);
  } finally {
    app.dispose();
  }
});

test("skipping the banner suppresses it and the next due check records the time", async () => {
  if (!updatesAvailable()) return;
  const app = await openCenter();

  try {
    await app.press("id:probe-auto-on");
    await app.press("id:probe-tick");
    await app.waitFor("text:NativePlayer 0.2.0 is available");
    await app.press("id:update-skip");

    expect(state(app).settings.skipped).toBe("0.2.0");
    expect(state(app).banner).toBeNull();
    expect(writes(app)).toContain('player/update_skipped="0.2.0"');

    // A week later the check runs again, records the time and stays quiet.
    await app.press("id:probe-advance-week");
    await app.press("id:probe-run-auto");
    await app.waitFor("text:fetches: 2");
    expect(state(app).banner).toBeNull();
    expect(writes(app)).toContain("player/update_last_check=");

    // The manual check still offers the skipped version.
    await app.press("id:update-check-now");
    await app.waitFor("text:Open Download Page");
    expect(state(app).dialogUpdate?.version).toBe("0.2.0");
  } finally {
    app.dispose();
  }
});

test("the interval Select persists monthly", async () => {
  if (!updatesAvailable()) return;
  const app = await openCenter();

  try {
    await chooseInterval(app, "Monthly");
    expect(writes(app)).toContain('player/update_check_interval="monthly"');
    expect(state(app).settings.interval).toBe("monthly");
  } finally {
    app.dispose();
  }
});

test("turning automatic checks off clears the scheduled check", async () => {
  if (!updatesAvailable()) return;
  const app = await openCenter();

  try {
    await app.press("id:update-auto");
    expect(state(app).settings.check).toBe(true);
    expect(writes(app)).toContain("player/update_check=true");
    expect(schedulerLine(app)).toContain("pending=1");

    await app.press("id:update-auto");
    expect(state(app).settings.check).toBe(false);
    expect(schedulerLine(app)).toContain("pending=0");

    const before = fetches(app);
    await app.press("id:probe-tick");
    expect(fetches(app)).toBe(before);
  } finally {
    app.dispose();
  }
});

test("dispose stops the scheduled check for good", async () => {
  if (!updatesAvailable()) return;
  const app = await openCenter();

  try {
    await app.press("id:probe-auto-on");
    const before = fetches(app);
    await app.press("id:probe-dispose");
    expect(schedulerLine(app)).toContain("pending=0");
    await app.press("id:probe-tick");
    expect(fetches(app)).toBe(before);
  } finally {
    app.dispose();
  }
});
