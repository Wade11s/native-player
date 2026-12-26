# Upstream Qt `.ts` translation catalog golden oracle (Issue #28)

Source: `vzhd1701/gridplayer` commit `0d395209d6a59a98c64019ab0fbe92d147602f83` (`resources/translations/*.ts`).
Verified against upstream build script `scripts/qt_resources/build_resources.py` and `scripts/translations/pipeline/ts_file.py` docstring:
- Upstream runs `lrelease <ts> -silent -qm <out>` WITHOUT `-nounfinished`, so **non-empty `<translation type="unfinished">text</translation>` (AI translations) ARE compiled into runtime `.qm`** and shown to users.
- `<translation type="unfinished"/>` (empty text) is missing and falls back to English `source`.
- `<translation type="vanished">` is kept only as a hint for a replaced source string and is **excluded** from runtime `.qm`.

Key format: `<context>\x04<source>` (preserves Qt context disambiguation; key name without context fallback documented by importer). Value: `[translation_text_or_empty, status]` (+ optional 3rd list for `numerusform` plurals `[plural_text, status]`, + optional 4th dict of `extra-gp-*` provenance tags):
- `status == 2`: human approved translation (compiles to runtime).
- `status == 1`: AI / unfinished-marked translation **with non-empty text** (also compiles to runtime because `-nounfinished` is NOT passed!).
- `status == 0`: missing/empty translation (NOT compiled — runtime falls back to `source`).
- `status == 3`: `vanished` translation (NOT compiled — hint only; never emit as active translation, or expose only as replacement hint for source-migration UI).
Manifest records exact per-locale counts for all statuses so golden tests verify runtime dictionary size (`status in (1,2)`) == upstream runtime-compiled count.
