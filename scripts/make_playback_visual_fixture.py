#!/usr/bin/env python3
"""Write the `.gpls` playlist `RootPlaybackVisual.native.test.tsx` opens.

The native visual test's second case opens a real playlist through the app's
own File > Open Playlist path, so it needs a `.gpls` file whose entries are
absolute paths inside this checkout's gitignored `testdata/` directory (and one
`https://` entry, so the "a streaming URL is never handed to mpv" rule is proved
by the canvas showing three cells, not four).

Usage (from anywhere; the paths are resolved against this file):

    python3 scripts/make_playback_visual_fixture.py

Writes `/tmp/np-playback-visual/fixture-playlist.gpls` and prints its path. The
script refuses with a clear message when the clips have not been generated (run
`scripts/make_test_media.sh` first): a fixture pointing at missing files would
make the open path look broken for the wrong reason.

Standard library only: no third-party dependency, no network, no user data.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

#: The playlist the native visual test opens.
OUTPUT = Path("/tmp/np-playback-visual/fixture-playlist.gpls")
#: The clips the fixture plays (`scripts/make_test_media.sh` writes them).
CLIPS = ("clip-1.mp4", "clip-2.mp4", "clip-3.mp4")
#: A remote entry: the codec keeps it and the canvas must never open it.
REMOTE = "https://example.com/np-playback-visual-skip.m3u8"


def repo_root() -> Path:
    """The checkout this script lives in (`scripts/..`)."""
    return Path(__file__).resolve().parent.parent


def main() -> int:
    root = repo_root()
    clips = [root / "testdata" / name for name in CLIPS]
    missing = [str(path) for path in clips if not path.is_file()]
    if missing:
        print(
            "error: the test clips are missing, so the fixture would point at "
            "nothing:\n  " + "\n  ".join(missing) + "\n\n"
            "Run scripts/make_test_media.sh first (it needs ffmpeg).",
            file=sys.stderr,
        )
        return 1

    playlist = {
        "format": "gridplayer-playlist",
        "version": 1,
        "videos": [{"uri": str(path)} for path in clips] + [{"uri": REMOTE}],
    }
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT.write_text(json.dumps(playlist, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {OUTPUT}")
    print(f"  {len(clips)} local entries, 1 remote entry the canvas must skip")
    for path in clips:
        print(f"  {path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
