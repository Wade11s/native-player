// The app-owned theme overrides the P0.4 spike switches between (issue #5,
// review M9).
//
// Issue #5 asks for light/dark evidence for the overlay surface. Switching the
// *system's* appearance is off limits for an automated run (on the macOS host
// `open(..., { colorScheme })` / `app.setColorScheme()` change the real user's
// OS appearance), so the spike switches its own theme instead:
//
//   `setTheme(theme)` — "Makes `theme` the app's theme while it runs … `token()`
//   reads it at once, and classes naming tokens, `nsh/base` and Rust
//   components' `theme()` follow with the next frame… `null` gives back the
//   theme the app was built with."
//   (`.nsh/types/nsh/index.d.ts`, `setTheme`)
//
// Nothing outside the app window changes; the machine keeps its appearance.
//
// Both maps mirror `theme.json` (the build's own tokens) with BOTH blocks
// omitted in favour of one explicit `light` block: `Theme`'s documentation says
// "`light`'s in the light one and in the dark one where `dark` leaves them
// out", so `LIGHT_THEME` renders the light tokens in either appearance and
// `DARK_THEME` the dark ones. That makes the two screenshots reproducible on a
// light-mode and a dark-mode machine alike — a headless run's appearance is
// light, a macOS host follows the user's setting.
//
// `theme.json` stays the single source of truth: these are the runtime copies
// the spike hands `setTheme`, and the finishing-checklist screenshots in
// `docs/screenshots/p0.4/` were captured with them. If a token changes in
// `theme.json`, change it here too (the spike is test-only; P1.6 should feed
// `setTheme` from the real theme pipeline instead).

import type { Theme } from "nsh";

/** `theme.json`'s non-appearance tokens (the radius used by every control). */
const SHAPE: Record<string, string> = {
  radius: "0.5rem",
};

/** `theme.json`'s `"light"` tokens, as a whole app theme. */
export const LIGHT_THEME: Theme = {
  cssVars: {
    theme: SHAPE,
    light: {
      background: "oklch(0.985 0 0)",
      foreground: "oklch(0.205 0 0)",
      card: "oklch(1 0 0)",
      "card-foreground": "oklch(0.205 0 0)",
      popover: "oklch(1 0 0)",
      "popover-foreground": "oklch(0.205 0 0)",
      primary: "oklch(0.55 0.19 258)",
      "primary-foreground": "oklch(0.985 0 0)",
      secondary: "oklch(0.96 0 0)",
      "secondary-foreground": "oklch(0.235 0 0)",
      muted: "oklch(0.96 0 0)",
      "muted-foreground": "oklch(0.52 0 0)",
      accent: "oklch(0.94 0.01 258)",
      "accent-foreground": "oklch(0.235 0 0)",
      destructive: "oklch(0.577 0.245 27.3)",
      "destructive-foreground": "oklch(0.985 0 0)",
      border: "oklch(0.91 0 0)",
      input: "oklch(0.91 0 0)",
      ring: "oklch(0.55 0.19 258)",
      "video-bg": "oklch(0.13 0 0)",
      "overlay-surface": "oklch(0 0 0 / 55%)",
      "overlay-text": "oklch(0.98 0 0)",
      "overlay-accent": "oklch(0.65 0.16 258)",
    },
  },
};

/** `theme.json`'s `"dark"` tokens, as a whole app theme. */
export const DARK_THEME: Theme = {
  cssVars: {
    theme: SHAPE,
    light: {
      background: "oklch(0.16 0 0)",
      foreground: "oklch(0.96 0 0)",
      card: "oklch(0.205 0 0)",
      "card-foreground": "oklch(0.96 0 0)",
      popover: "oklch(0.205 0 0)",
      "popover-foreground": "oklch(0.96 0 0)",
      primary: "oklch(0.68 0.15 258)",
      "primary-foreground": "oklch(0.16 0 0)",
      secondary: "oklch(0.24 0 0)",
      "secondary-foreground": "oklch(0.96 0 0)",
      muted: "oklch(0.24 0 0)",
      "muted-foreground": "oklch(0.68 0 0)",
      accent: "oklch(0.28 0.02 258)",
      "accent-foreground": "oklch(0.96 0 0)",
      destructive: "oklch(0.704 0.191 22.2)",
      "destructive-foreground": "oklch(0.985 0 0)",
      border: "oklch(1 0 0 / 10%)",
      input: "oklch(1 0 0 / 15%)",
      ring: "oklch(0.6 0.13 258)",
      "video-bg": "oklch(0.09 0 0)",
      "overlay-surface": "oklch(0 0 0 / 55%)",
      "overlay-text": "oklch(0.98 0 0)",
      "overlay-accent": "oklch(0.68 0.15 258)",
    },
  },
};
