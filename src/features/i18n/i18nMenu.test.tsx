// The localized menus' tests (P3.4, issue #28): the application menu bar's
// labels and P1.7's context menus follow the language, five switches back and
// forth leave no leaked menu owner, and choosing an item afterwards runs its
// action exactly once without touching playback.
//
// `app.menu()` reads the context menu the app opens (`Menu.popup`); the
// application menu bar is not readable in a headless run, so its labels are
// asserted on `buildApplicationMenuItems` — the same builder the installed
// effect uses — with a state built here (the test's JS surface has its own
// module instances, so an app's store is not its). The installed host is
// exercised live through the context menu it builds from the same localized
// context.
import { type App, expect, open, test } from "nsh/test";
import { setLocale } from "nsh/i18n";
import { keystrokeLabel } from "../../runtime/actionKeymap";
import {
  buildApplicationMenuItems,
  buildContextMenuItems,
  flattenMenuItemLabels,
} from "../../runtime/actionMenus";
import { actionById } from "../../runtime/actions";
import {
  defaultCellActionState,
  emptyActionContextState,
  type ActionContext,
  type ActionContextState,
} from "../../runtime/actionTypes";
import { createLocalizedActionContext, initializeI18n, localizedActionTitle } from "./index";

/** Open the localized menu preview. */
async function openMenuPreview(): Promise<App> {
  initializeI18n();
  return open("./MenuPreview.tsx", { platform: "macos", width: 1200, height: 900 });
}

/** A diagnostics line of the action probe by prefix. */
function readLine(app: App, prefix: string): string {
  const line = app.texts().find((text) => text.startsWith(prefix));
  if (line === undefined) throw new Error(`no diagnostics line starting with ${prefix}`);
  return line;
}

/** The state the menu builders are asserted with: cell A has a muted video. */
function menuState(): ActionContextState {
  const base = emptyActionContextState();
  const cell = defaultCellActionState("a");
  return {
    ...base,
    activeCellId: "a",
    order: ["a"],
    cells: {
      a: {
        ...cell,
        hasVideo: true,
        playback: "playing",
        pausable: true,
        seekable: true,
        durationMs: 60_000,
        muted: true,
      },
    },
  };
}

/** A context over `menuState()` with the app's translation. */
function localizedContext(state: ActionContextState): ActionContext {
  return createLocalizedActionContext({ state: () => state, intents: {} });
}

/** The application menu bar's flattened labels for the test's language. */
function applicationLabels(state: ActionContextState): string[] {
  return flattenMenuItemLabels(buildApplicationMenuItems(state, localizedContext(state)));
}

/** The labels of cell A's context menu for the test's language. */
function contextLabels(state: ActionContextState): string[] {
  return flattenMenuItemLabels(buildContextMenuItems("a", state, localizedContext(state)));
}

test("the application menu bar's labels translate in German, Japanese and French", () => {
  initializeI18n();
  const state = menuState();

  try {
    setLocale("en-US");
    const english = applicationLabels(state);
    expect(english).toContain("File");
    expect(english).toContain("Playback");
    expect(english).toContain("Subtitles");
    expect(english).toContain("View");

    setLocale("de-DE");
    const german = applicationLabels(state);
    expect(german).toContain("Datei");
    expect(german).toContain("Wiedergabe");
    expect(german).toContain("Untertitel");
    expect(german).toContain("Ansicht");
    expect(german).not.toContain("File");
    expect(german).toContain("NativePlayer > About NativePlayer");
    expect(german).toContain("Wiedergabe > Stoppen");
    expect(german).toContain("Datei > Playlist speichern");

    setLocale("ja-JP");
    const japanese = applicationLabels(state);
    expect(japanese).toContain("ファイル");
    expect(japanese).toContain("再生");
    expect(japanese).toContain("字幕");
    expect(japanese).toContain("表示");

    setLocale("fr-FR");
    const french = applicationLabels(state);
    expect(french).toContain("Fichier");
    expect(french).toContain("Relecture");
    expect(french).toContain("Sous-titres");
    expect(french).toContain("Affichage");

    // Upstream has no `Window`/`Help` catalogs: they fall back to English.
    expect(french).toContain("Window");
    expect(french).toContain("Help");
    // The app's own name is never translated.
    expect(french).toContain("NativePlayer");
  } finally {
    setLocale("en-US");
  }
});

test("a context menu's labels translate with its state", () => {
  initializeI18n();
  const state = menuState();

  try {
    setLocale("en-US");
    const english = contextLabels(state);
    // Cell A is muted, so its toggle offers `Unmute` (a state-driven title).
    expect(english).toContain("Unmute");
    expect(english).toContain("Aspect Ratio");

    setLocale("de-DE");
    const german = contextLabels(state);
    expect(german).toContain("Stummschaltung aufheben");
    expect(german).toContain("Seitenverhältnis");
    expect(german).toContain("Tonspur");

    setLocale("ja-JP");
    expect(contextLabels(state)).toContain("ミュート解除");

    setLocale("fr-FR");
    expect(contextLabels(state)).toContain("Réactiver le Son");
  } finally {
    setLocale("en-US");
  }
});

test("a keymap row's title translates while its keystroke glyph does not", () => {
  initializeI18n();
  const state = menuState();
  const mute = actionById("audio.toggleMute");
  expect(mute).not.toBeUndefined();
  if (mute === undefined) return;

  try {
    setLocale("de-DE");
    expect(localizedActionTitle(mute, state, state.cells["a"])).toBe("Stummschaltung aufheben");
    // Keystroke glyphs are symbols of the keyboard, not translatable text.
    expect(keystrokeLabel("mod+s")).toBe("⌘S");
    expect(keystrokeLabel("mod+shift+o")).toBe("⇧⌘O");

    setLocale("ja-JP");
    expect(localizedActionTitle(mute, state, state.cells["a"])).toBe("ミュート解除");
  } finally {
    setLocale("en-US");
    expect(localizedActionTitle(mute, state, state.cells["a"])).toBe("Unmute");
  }
});

test("five language switches later, choosing a menu item runs its action once", async () => {
  const app = await openMenuPreview();
  try {
    expect(readLine(app, "dispatch=")).toBe("dispatch=0");

    /** Opens the cell's context menu and answers its labels. */
    const openMenu = async (): Promise<string[]> => {
      await app.rightClick("id:ctx-target");
      await app.waitUntil(() => app.menu() !== null);
      return (app.menu() ?? []).map((entry) => entry.label);
    };

    // English first: the popup's labels are the sources.
    expect(await openMenu()).toContain("Unmute");
    await app.closeMenu();
    expect(app.menu()).toBeNull();

    // German.
    await app.press("id:menu-lang-de");
    expect(await openMenu()).toContain("Stummschaltung aufheben");
    await app.closeMenu();

    // Japanese.
    await app.press("id:menu-lang-ja");
    expect(await openMenu()).toContain("ミュート解除");
    await app.closeMenu();

    // French.
    await app.press("id:menu-lang-fr");
    expect(await openMenu()).toContain("Réactiver le Son");
    await app.closeMenu();

    // Back to English, then German again.
    await app.press("id:menu-lang-en");
    expect(await openMenu()).toContain("Unmute");
    await app.closeMenu();

    await app.press("id:menu-lang-de");
    expect(await openMenu()).toContain("Stummschaltung aufheben");

    // Choosing after the switches dispatches exactly once: one owner, one
    // handler, one action.
    expect(readLine(app, "dispatch=")).toBe("dispatch=0");
    await app.chooseMenuItem("Stummschaltung aufheben");
    expect(app.menu()).toBeNull();
    expect(readLine(app, "dispatch=")).toBe("dispatch=1");
    expect(readLine(app, "last=")).toBe("last=1|audio.toggleMute|a|ok");
    expect(readLine(app, "engine=")).toBe("engine=muted a false");
    // Nothing was paused, stopped or seeked by the switches or the choice.
    expect(readLine(app, "seeks=")).toBe("seeks=0");
  } finally {
    if (app.menu() !== null) await app.closeMenu();
  }
});
