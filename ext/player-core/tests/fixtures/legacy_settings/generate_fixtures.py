#!/usr/bin/env python3
"""Regenerate the real-Qt legacy settings fixtures (Issue #24).

Run it on macOS with `uv`:

    UV_CACHE_DIR=/tmp/np-uv-cache QT_QPA_PLATFORM=offscreen \
        uv run --with PyQt6 python generate_fixtures.py

It writes four files into this script's own directory and nowhere else:

- `settings.ini`            real PyQt6 `QSettings(IniFormat)` output (upstream's
                            macOS storage format: `get_app_data_dir()/settings.ini`)
- `qt_utf8.ini`             the same writer's output for non-ASCII **values**: Qt
                            stores them as raw UTF-8, which is what
                            `settings_import::ini` decodes (issue #24 review H1)
- `qsettings_native.xml.plist`  real PyQt6 `QSettings(NativeFormat)` output,
                            converted to XML with `plutil`
- `qsettings_native.bin.plist`  the same plist converted to binary with `plutil`

Safety: no `QApplication`/`QWidget` is created (a `QCoreApplication` is enough
for `QSettings`), QSettings is given an **explicit path inside a temporary
directory** (never `~/Library/Preferences`), and the script refuses to write
outside its own directory.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
TARGETS = {
    "settings.ini",
    "qt_utf8.ini",
    "qsettings_native.xml.plist",
    "qsettings_native.bin.plist",
}

KEYMAP = {
    "Play / Pause": ["Ctrl+Space"],
    "View Mode Fill": ["Meta+Shift+F"],
    "Play [ALL]": ["Ctrl+Alt+P"],
    "Unknown Action From A Later Release": ["Ctrl+U"],
}


def main() -> int:
    os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

    from PyQt6.QtCore import QCoreApplication, QSettings

    QCoreApplication.setOrganizationName("vzhd1701")
    QCoreApplication.setApplicationName("GridPlayer")

    with tempfile.TemporaryDirectory(prefix="np-i24-qt-fixtures-") as temporary:
        tmp = Path(temporary)

        ini = QSettings(str(tmp / "settings.ini"), QSettings.Format.IniFormat)
        ini.setValue("player/color_scheme", "dark")
        ini.setValue("player/language", "zh_CN")
        # Upstream serializes KeymapOverrides with `.model_dump_json()`, so the
        # whole override map is one JSON string in the ini.
        ini.setValue("player/keymap", json.dumps(KEYMAP, separators=(", ", ": ")))
        ini.setValue("playlist/grid_mode", "auto_cols")
        ini.setValue("playlist/grid_rows", 2)
        ini.setValue("playlist/grid_cols", 4)
        ini.setValue("playlist/disable_mouse_click_events", True)
        ini.setValue("playlist/overlay_show", "always")
        ini.setValue("playlist/overlay_timeout", 5)
        ini.setValue("playlist/seek_step_short", 3)
        ini.setValue("playlist/overlay_marks_shown", ["paused", "loud"])
        ini.setValue("video_defaults/rate", 1.5)
        ini.setValue("video_defaults/volume", 1.25)
        ini.setValue("video_defaults/volume_max", 150)
        ini.setValue("video_defaults/end_action", "loop_file")
        ini.setValue("video_defaults/subtitle_bold", True)
        ini.setValue("video_defaults/subtitle_color", "#ffcc00")
        ini.setValue("video_defaults/subtitle_font", "Helvetica")
        ini.setValue("video_defaults/subtitle_size", 120)
        ini.setValue("network/proxy_mode", "system")
        ini.setValue("player/update_check", True)
        ini.setValue("sponsorblock/enabled", True)
        ini.sync()

        # Non-ASCII values are written as raw UTF-8 (no `\x`/`%U` escapes), and
        # a value holding `;`, `=` or `,` is quoted: this fixture pins both.
        utf8 = QSettings(str(tmp / "qt_utf8.ini"), QSettings.Format.IniFormat)
        utf8.setValue("subtitles/font", "思源黑体")
        utf8.setValue("subtitles/color", "#ffcc00")
        utf8.setValue("misc/label", '字体 "黑体"')
        utf8.setValue("screenshots/dir", "/tmp/a;b#c dir")
        utf8.sync()

        plist = QSettings(str(tmp / "vzhd1701.GridPlayer"), QSettings.Format.NativeFormat)
        plist.setValue("player/color_scheme", "light")
        plist.setValue("player/keymap", json.dumps({"Play / Pause": ["Ctrl+Space"]}))
        plist.setValue("playlist/grid_mode", "auto_cols")
        plist.setValue("playlist/grid_rows", 2)
        plist.setValue("playlist/disable_mouse_click_events", True)
        plist.setValue("playlist/overlay_marks_shown", ["paused", "loud"])
        plist.setValue("video_defaults/rate", 1.5)
        plist.setValue("video_defaults/volume_max", 150)
        plist.sync()

        xml = tmp / "qsettings_native.xml.plist"
        subprocess.run(["plutil", "-convert", "xml1", "-o", str(xml), str(tmp / "vzhd1701.GridPlayer")], check=True)

        outputs = {
            "settings.ini": (tmp / "settings.ini").read_bytes(),
            "qt_utf8.ini": (tmp / "qt_utf8.ini").read_bytes(),
            "qsettings_native.xml.plist": xml.read_bytes(),
            "qsettings_native.bin.plist": subprocess.run(
                ["plutil", "-convert", "binary1", "-o", "-", str(xml)], check=True, capture_output=True
            ).stdout,
        }

    # The venv's umask and localized dates never reach these files; refuse to
    # write anywhere but here, and only the three known names.
    if not tmp.is_relative_to(Path(tempfile.gettempdir())):
        raise SystemExit(f"refusing unexpected temporary directory {tmp}")
    for name, data in outputs.items():
        if name not in TARGETS:
            raise SystemExit(f"refusing unexpected fixture name {name}")
        (HERE / name).write_bytes(data)
        print(f"wrote {name} ({len(data)} bytes)")

    if not HERE.is_dir() or HERE.name != "legacy_settings":
        raise SystemExit(f"refusing to write outside the fixture directory: {HERE}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
