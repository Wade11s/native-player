# Upstream window-title golden oracle

Source: `vzhd1701/gridplayer` commit `0d395209d6a59a98c64019ab0fbe92d147602f83`.
Produced by running every test in upstream `tests/test_window_title.py` verbatim (unmodified test bodies/asserts) against pure AST-extracted upstream title functions and a pure Qt-semantics window stub (all tests passed in Python; see `generate.py`).
Copy `oracle.json` into `ext/player-core/tests/fixtures/windowing/window_title_oracle.json` with this README and commit both. Port `final_display_title`, document-file-path / modified-marker policy (adapt cleanly to NSH `WindowRef` capabilities) and `told_trace` (only push title/modified updates to native window on actual change!) into Rust unit tests.
