# The self-check clip

`self_check_clip.mp4` is the one-second clip the Checkup's decode step plays. It
is committed (25 KB) so Checkup works on a Mac **without `ffmpeg`**, and so no
test generates media at run time.

- **Origin: self-generated, synthetic, CC0-equivalent** — the picture is
  `ffmpeg`'s `testsrc2` generator and the sound is its `sine` generator. Neither
  contains any third-party content, and the file can be regenerated or replaced
  freely.
- **Exact generation command** (`ffmpeg 9.1`, run once by this branch):

  ```sh
  ffmpeg -hide_banner -loglevel error -y \\
    -f lavfi -i "testsrc2=size=320x180:rate=30:duration=1" \\
    -f lavfi -i "sine=frequency=440:sample_rate=44100:duration=1" \\
    -c:v libx264 -preset veryslow -crf 30 -pix_fmt yuv420p -g 15 \\
    -c:a aac -b:a 48k -movflags +faststart -shortest \\
    self_check_clip.mp4
  ```

- **What it is**: 320×180 H.264 (yuv420p) at 30 fps, 1.000 s, plus AAC-LC
  44.1 kHz mono, 1.000 s, in an MP4 with `moov` first (`+faststart`). The key
  frame interval of 15 keeps the file small while still letting the decoder show
  a picture immediately.
- **Size**: 25,475 bytes (the issue allows ~100–200 KB; smaller is better for a
  committed fixture, and the bound is asserted at `< 204800` bytes in
  `tests/diagnostics_probe.rs`).
- **Not LFS**: `git check-attr filter -- …/self_check_clip.mp4` reports
  `unspecified`, so git stores the bytes itself (the repository has no
  `.gitattributes` filters at all).
- **What uses it**: `probe::default_self_check_clip()` (the production path,
  resolved from `CARGO_MANIFEST_DIR`) and
  `tests/diagnostics_probe.rs::the_real_self_check_decodes_the_committed_clip`,
  which asserts the clip decodes with a picture **and** a sound on this Mac and
  prints the numbers (`position 0.03s of 1.00s, 1 frames, 107 ms` at last run).

The sibling `checkup_oracle.json` and `README.md` are a different thing: they are
copied byte-for-byte from the pinned upstream commit (SHA-256
`e18ed6f5fb1e1803c87e2bcb5823c47fc54a9ef73061850ed62f2f41e1661072`) and must
never be edited. This file is the one that documents the clip.
