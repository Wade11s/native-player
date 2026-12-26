# Upstream time formatting, bookmarks, seek marks & loop bounds golden oracle

Source: `vzhd1701/gridplayer` commit `0d395209d6a59a98c64019ab0fbe92d147602f83`. Useful for Issues #16 (A-B loop bounds, exact seeking/time display) and #20 (bookmarks, chapters, seek marks).
All expected outputs come from executing AST-extracted upstream pure functions verbatim in Python (zero Qt; 5+ function families verified present via asserts, e.g. `merged` and `default_bookmark_name` covered). `pure_sources` preserves exact upstream source used. Copy `oracle.json` into `ext/player-core/tests/fixtures/` subdir and commit with this README unchanged.
