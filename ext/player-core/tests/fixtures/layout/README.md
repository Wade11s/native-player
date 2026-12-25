# Upstream pure-Python grid layout golden oracle

Source: `vzhd1701/gridplayer` commit `0d395209d6a59a98c64019ab0fbe92d147602f83`.
Produced by running real upstream `gridplayer/utils/layout/{boxes,flow_layout,grid_layout,lines,strip}.py` directly in Python with `__path__` package stubs to bypass PyQt package `__init__.py` files (`generate.py` is the exact generator).
Copy `oracle.json` into `ext/player-core/tests/fixtures/layout/upstream_oracle.json` with this README and commit both so `cargo test` runs offline without Python. Never hand-edit generated numbers.
