# Upstream OverlayRules & overlay settings golden oracle (Issue #12)

Source: `vzhd1701/gridplayer` commit `0d395209d6a59a98c64019ab0fbe92d147602f83` (`gridplayer/models/overlay_rules.py`, `params/static.py`, `settings.py` `_default_settings`).
Produced by executing real `OverlayRules.from_settings`, its properties, `overlay_from_legacy` and `_default_settings` per-key AST evaluation in pure Python (no Qt; all 13 `OVERLAY_SETTINGS` defaults asserted present). Each case carries complete 13-key `settings` map (plain lists for `overlay_marks_shown`/`overlay_parts` and string enum values) and exact expected `rules` fields plus `properties` derived flags. Copy `oracle.json` into `ext/player-core/tests/fixtures/overlay/upstream_oracle.json` with README and commit unchanged.
