# Upstream window-title golden oracle

`window_title_oracle.json` is the golden record of upstream GridPlayer's window
title behavior, at commit `0d395209d6a59a98c64019ab0fbe92d147602f83`
(`vzhd1701/gridplayer`). **It is never edited by hand**: the numbers are the
oracle the Rust port is checked against
(`ext/player-core/tests/windowing_title_oracle.rs`), and its SHA-256 is
`a64493b91b061bc421b1015294ce468a085920a2a25d91296c89f68c4c780f50`.

Provenance: the values were produced by running upstream's own test bodies
(`tests/test_window_title.py`) unmodified against the extracted pure title
functions and a pure Qt-semantics window stub, in a throwaway isolated `uv`
environment with the project's pinned PyQt6/PySide6 — nothing was installed
globally and no user `QSettings` or preference was read. The generator was
scratch code and is **not** committed (the repository keeps the golden file, not
a second implementation of Qt); the same values can be derived again from the
pinned upstream commit.

What the oracle holds:

- `direct_cases` — the 35 `raw_qt_template` values of `window_title`, with
  `display_title_when_(not_)modified`, so the `[*]` → `*` rule is checked for
  all 35.
- `scenario_runs` — 22 upstream scenarios with their `final_display_title` and
  the `told_trace` of native calls (title, path, modified — each only on a
  change), which is what the port's change-only push replays.

Upstream's functions live at `gridplayer/player/managers/playlist.py:35-50`
(`window_title`), `:325-355` (`update_window_title`) and
`gridplayer/player/managers/single_mode.py:10-28` (`video_shown_alone`,
`video_name`). NSH's window has one plain string title and no document path, so
the port composes the file name and the `*` marker into the string and records
the one documented divergence for `video_title = null` (see ADR 0009).
