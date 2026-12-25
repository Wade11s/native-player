# Audio EQ / Filter & Subtitle Property-Mapping Golden Oracle

Generated from the real upstream GridPlayer modules at commit
`0d395209d6a59a98c64019ab0fbe92d147602f83` (read-only checkout; no repository file was edited).
Every value was produced by **calling upstream pure functions** in an isolated
`uv` environment with `QT_QPA_PLATFORM=offscreen`, a temp `HOME`, and a temp
`QSettings` Ini path — no libmpv loaded, no window opened, no playback, and no
user preferences read or written.

Recording pattern: `mpv_player/audio_effects.py` and `mpv_player/subtitles.py`
expose pure functions returning filter strings / an ordered property dict. For the
audio *chain* (`player.py:audio_chain`, which consults the module-level
`abilities` singleton and probes VLC's HRTF file) the generator injects a
deterministic `abilities` stub and a patched `_room_file`, so the sofalizer
fallback branches are recorded without VLC installed. Recorded values are exactly
what `MpvPlayer` sends to libmpv: `set_option(name, value)` →
`command("set", name, value)` with the name spelled verbatim (asserted at
generation time, see `signatures.json:delay_assertions`).

## Files

| file | contents | count |
|---|---|---|
| `eq_presets.json` | all 18 presets, band frequencies, bounds, sentinels, filter templates | 18 presets |
| `audio_effects_cases.json` | `AudioEffects` → model dump + mpv filter/chain mapping | 138 cases, 11 transitions, 10 validation probes |
| `subtitle_mapping_cases.json` | `SubtitleStyle` × view × limits → mpv subtitle options | 1230 cases + views, limits, colours, codepages, delays |
| `signatures.json` | files, sha256, exact function signatures, constants, env versions | 6 modules |
| `generate_audio_sub_oracle.py` | reproducible generator (`--out`, `--upstream`) | — |
| `VERSION.json` | counts and dependency versions used | — |

## eq_presets.json

Upstream stores `EQ_PRESETS[name] = (preamp, (band1..band10))`, the preamp being
VLC's own minus `VLC_PREAMP_NONE` (12 dB). This bundle serialises every entry as
`{"preamp": float, "bands": [10 floats]}` with that same plain-dB preamp, e.g.
`flat` → preamp `0.0`, ten zeros; `club` → preamp `-6.0`, bands
`[0, 0, 8, 5.6, 5.6, 5.6, 3.2, 0, 0, 0]`. `raw_vlc_presets` keeps the untouched
upstream tuples (VLC preamp first) so the 12 dB offset is auditable.

`bands_hz = [60, 170, 310, 600, 1000, 3000, 6000, 12000, 14000, 16000]`, `EQ_BAND_MIN/MAX = ±20.0`,
`EQ_PREAMP_MIN = -20.0`, `EQ_PREAMP_MAX = 8.0`, `EQ_OFF = "off"`,
`EQ_CUSTOM = "custom"`, `FLAT_BANDS` = ten zeros, `Levelling` =
`off | light | strong`. `mpv_filter_templates` holds the exact f-string shapes
used for the af entries (preamp, firequalizer, levelling, night, labels, targets,
`NEEDED_FILTERS`).

## audio_effects_cases.json — schema

```json
{
  "cases": [{ "id", "kind", "construction", "model_dump",
             "derived": {"is_eq_on", "is_on"},
             "abilities", "room_file",
             "effect_filters": ["..."],
             "audio_chain": {"audio-swresample-o", "af", "audio-channels"} }],
  "transitions": [{ "id", "note", "was", "now",
                    "eq_commands": null | [["af-command", label, prop, value, target]],
                    "fallback_chain_af" }],
  "validation_probes": [{"fields", "outcome", "errors": [{"type","loc","msg"}]}]
}
```

`effect_filters` is the ordered list of af entries appended after the channel-mode
filter (the `af` option joins them with commas). `eq_commands` is `null` exactly
when the chain must be set anew: either side has the EQ off, or `levelling` /
`is_night_mode` changed. `audio_chain` is upstream `audio_chain(mode, channels,
effects)` with a two-channel `UNSET` track unless `channel_mode` /
`track_channels` say otherwise (channel-mode cases record those fields).

Formatting traps worth porting carefully: the model may hold a preamp the filter
text rounds (`eq_preamp = 0.05` renders `volume=0.1dB`, because the template is
`{preamp:.1f}dB`), and `with_preamp` / `with_band` round to 0.1 dB with
`round(min(max(v, lo), hi), 1)`. `validation_probes` records pydantic's real
messages, including its `too_short ... after validation, not 9` report when a band
value fails its bound in a ten-value tuple.

Construction paths covered: direct model constructor, `with_preset`,
`with_setting`, `with_band`, `with_preamp`, every preset, `off`, `custom`, bogus
strings, preamp across `-20..8` including rounding cases, ten-value custom bands,
`levelling` off/light/strong, night mode, all combinations, six `abilities`
variants (unknown / all present / each filter missing), and every
`AudioChannelMode` at 1/2/6 track channels with the VLC room file present,
absent, and marked broken.

## subtitle_mapping_cases.json — schema

```json
{
  "cases": [{ "id", "style_label", "style_input_fields", "style_model_dump",
             "view_input": {"source":[x,y,w,h], "source_size", "frame_size", "full_height"},
             "view": {"bottom", "height", "cut_off_each_side", "pixels_high"},
             "limits", "options", "option_order" }],
  "view_inputs": [...],
  "style_presets": [...],
  "limits_cases": [...],
  "color_opacity_cases": [...],
  "style_color_cases": [...],
  "codepage_cases": [...],
  "delay_cases": [...]
}
```

`options` is the exact ordered dict `subtitle_options()` returns; `option_order`
is the order mpv is told them (dict insertion order), each as its own `set`.
Cases are the full cross product of 34 style variants ×
18 views × 2 libmpv limit sets, plus six explicit limit probes.

## Key exact formats (copied verbatim from this bundle)

Audio (`mpv_player/audio_effects.py`):

- preamp entry, preset `rock`: `@gp-preamp:lavfi=[volume=volume=-7.0dB]`
- equalizer entry, preset `rock`: `@gp-eq:lavfi=[firequalizer=gain_entry='entry(60,8.0);entry(170,4.8);entry(310,-5.6);entry(600,-8.0);entry(1000,-3.2);entry(3000,4.0);entry(6000,8.8);entry(12000,11.2);entry(14000,11.2);entry(16000,11.2)':scale=loglog]`
- levelling: `"lavfi=[dynaudnorm=f=500:g=31:r=0.1:m=4]"` (light),
  `"lavfi=[dynaudnorm=f=150:g=15:r=0.1:m=10]"` (strong)
- night mode: `"lavfi=[acompressor=threshold=-30dB:ratio=6:knee=6:attack=20:release=250:makeup=4]"`
- af-commands (transition `band_and_preamp`): `[["af-command", "gp-preamp", "volume", "-2.0dB", "Parsed_volume_0"], ["af-command", "gp-eq", "gain_entry", "entry(60,1.0);entry(170,4.8);entry(310,-5.6);entry(600,-8.0);entry(1000,-3.2);entry(3000,4.0);entry(6000,8.8);entry(12000,11.2);entry(14000,11.2);entry(16000,11.2)", "Parsed_firequalizer_0"]]`
- channel-mode prefix: `format=channels=stereo,lavfi=[pan=stereo|c0=c1|c1=c0],@gp-preamp:lavfi=[volume=volume=-7.0dB],@gp-eq:lavfi=[firequalizer=gain_entry='entry(60,4.8);entry(170,1.6);entry(310,0.0);entry(600,-2.4);entry(1000,0.0);entry(3000,4.0);entry(6000,8.0);entry(12000,9.6);entry(14000,11.2);entry(16000,12.0)':scale=loglog]`
- headphones surround room: `lavfi=[sofalizer=sofa=/opt/np-oracle-vlc/libvlc/hrtfs/dodeca_and_7channel_3DSL_HRTF.sofa:gain=8.1:lfegain=3],@gp-preamp:lavfi=[volume=volume=-7.0dB],@gp-eq:lavfi=[firequalizer=gain_entry='entry(60,4.8);entry(170,1.6);entry(310,0.0);entry(600,-2.4);entry(1000,0.0);entry(3000,4.0);entry(6000,8.0);entry(12000,9.6);entry(14000,11.2);entry(16000,12.0)':scale=loglog]`
  (falls back to the plain mix when the file or filter is missing)
- chain options: `af`, `audio-channels` (`auto-safe` / `stereo`),
  `audio-swresample-o` (`rematrix_volume=1.41421356` for a one-channel track)

Subtitles (`mpv_player/subtitles.py`):

- `sub-font` (`"sans-serif"` when the style font is empty), `sub-font-size` always
  `"50"`, `sub-scale` = `max(size/100, 0.1) * view.height` formatted `%.4f`
- `sub-pos` = `max(view.bottom - margin/view.pixels_high*view.height, 0) * 100`,
  `%.2f`
- `sub-margin-x` = `round((25*view.height + view.cut_off_each_side) / sub-scale)`,
  clamped to the libmpv's `sub-margin-x` max
- `sub-margin-y` = `round(34 / max(size/100, 0.1))`
- `sub-outline-size` ∈ `{0,1,2,3}` (none/thin/normal/thick); on libmpv 0.37 the
  names are `sub-border-size` / `sub-border-color`; `sub-border-style` is
  `background-box` or `outline-and-shadow`; `sub-back-color` is `#00000000` when
  the style has no box
- colours: the model stores `#rrggbb` lowercased (invalid input → field default);
  mpv takes opacity as **`#aarrggbb` (alpha first)**, e.g. `sub-shadow-color`
  `#80000000`, `sub-back-color` `#FF000080`
- worked example (`sub_all_effects_on_fill_zoom_center_default`): `sub-scale` `0.9444`,
  `sub-pos` `63.99`, `sub-margin-x` `299`,
  `sub-margin-y` `23`
- `sub-delay` = `subtitle_delay_ms / 1000` seconds (float); `sub-codepage` is the
  encoding, with a `+` prefix for the three seven-bit ISO-2022 encodings
- view: `height = min(rect_h/source_h, 1)`, `bottom = min((y+rect_h)/source_h, 1)`,
  `cut_off_each_side = (1 - min(rect_w/source_w,1))/2 * 720 * frame_w/frame_h`,
  `pixels_high = max(full_height, frame_h)`

## Reproduce

```sh
QT_QPA_PLATFORM=offscreen PYTHONPATH=<upstream> \
  uv run --isolated --python 3.13.18 --with pydantic==2.14.4 \
  --with PyQt6==6.12.2 --with python-mpv==1.0.8 \
  --with pycountry==26.2.16 \
  --with pydantic-extra-types==2.11.1 \
  python generate_audio_sub_oracle.py --out /tmp/np-audio-sub-oracle --upstream <upstream>
```

Determinism: no timestamps and no absolute temp paths are embedded (the temp HOME
is never written into a bundle); module constants are sorted. Two runs are
byte-identical (`diff -ru run1 run2`).
