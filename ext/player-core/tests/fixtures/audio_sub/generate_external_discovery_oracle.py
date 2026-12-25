"""Generate the external audio/subtitle discovery + language + selection oracle.

Calls the real upstream pure functions at commit 0d39520 in an isolated uv
environment. Creates a fresh empty-file directory per case under a temp HOME;
writes nothing to the user's directories. No Qt window, no libmpv, no playback.
"""
import json, os, sys, tempfile
from pathlib import Path

UPSTREAM = "/Users/hwj/Desktop/SI/NativePlayer/.cache/gridplayer-upstream"
OUT = Path("/tmp/np-external-av-oracle/oracle.json")
sys.path.insert(0, UPSTREAM)

from gridplayer.utils.external_audio import discover_audio_files
from gridplayer.utils.external_subtitles import (
    discover_subtitle_files,
    subtitle_file_label,
    subtitle_language_tag,
)
from gridplayer.utils.track_language import (
    canonical_tag,
    language_name,
    normalize,
    parse_preferences,
    pick_by_language,
)
from gridplayer.models.audio_selection import (
    AudioDefault, AudioPreferred, AudioDisabled, AudioLanguage, AudioExternal,
)
from gridplayer.models.audio_selection import AudioTrackId  # noqa
from gridplayer.models.subtitle_selection import (
    SubtitleDisabled, SubtitlePreferred, SubtitleDefault, SubtitleLanguage,
    SubtitleExternal, SubtitleSite, SubtitleTrackId,
)
from gridplayer.models.track_number import TrackNumber
from gridplayer.models.site_subtitle import SiteSubtitleKind


def label_of(obj):
    return type(obj).__name__


def main():
    cases = []

    def add(video, entries, note=""):
        cases.append({"video": video, "entries": list(entries), "note": note})

    # Exact basename matches, language suffixes, unrelated names, VobSub pairs,
    # audio sidecars, case folding, separators, limits, directories.
    listings = [
        ("Movie.mkv", ["Movie.mkv", "Movie.srt", "Movie.en.srt", "Movie.English.srt",
                       "movie.ja.srt", "Movie.ass", "Unrelated.srt", "Movie-cover.jpg",
                       "Movie.m4a", "Movie.ac3", "Movie.en.ac3"]),
        ("Movie.mkv", ["Movie.srt", "Movies Vol 2.srt", "Movie 2.srt", "Movie.old.srt"]),
        ("Movie.2001.mkv", ["Movie.2001.srt", "Movie.srt", "Movie.2001.en.srt"]),
        ("Movie.mkv", ["Movie.idx", "Movie.sub", "Movie.en.idx", "Movie.en.sub"]),
        ("Show S01E01.mkv", ["Show S01E01.en.srt", "Show S01E02.en.srt", "Show S01E01.mp3"]),
        ("Film.mkv", ["Film.MP3", "Film.FLAC", "Film.WAV", "Film.MKA", "Film.opus"]),
        ("Film.mkv", ["Film_rus.ac3", "Film-rus.mp3", "Film rus.m4a", "Filmrus.mp3"]),
        ("Film.mkv", ["Film.srt", "Film.SRT", "Film.srt.bak", "Film.txt"]),
        ("Film.mkv", ["Film.en.forced.srt", "Film.en.sdh.ass", "Film.forced.srt"]),
        ("Film.mkv", ["Film.zh-Hans.srt", "Film.pt_BR.srt", "Film.es-419.vtt"]),
        ("Film.mkv", ["Film.ogg", "Film.oga", "Film.spx"]),
        ("a.mkv", ["a.mp3", "b.mp3", "ab.mp3"]),
        ("Movie.mkv", ["Movie.mp3"] * 0 + ["Movie.01.mp3", "Movie.02.mp3", "Movie.03.mp3"]),
        ("Movie.mkv", [f"Movie.{i:02d}.ac3" for i in range(1, 13)]),
        ("Movie.mkv", [f"Movie.{i:02d}.srt" for i in range(1, 30)]),
        ("Movie.mkv", ["Movie.en.srt", "Movie.en-US.srt", "Movie.en_GB.srt"]),
        ("Movie.mkv", ["Movie.de.srt", "Movie.german.srt", "Movie.deu.srt"]),
        ("Movie.mkv", ["Movie.zz.srt", "Movie.und.srt", "Movie.mis.srt", "Movie.mul.srt"]),
        ("Movie.mkv", ["Movie.srt", ".srt", "srt"]),
        ("Movie.mkv", ["Movie.eng.srt", "Movie.en.srt", "Movie.english.srt"]),
        ("Movie.mkv", ["Movie.ja.srt", "Movie.jp.srt", "Movie.jpn.srt"]),
        ("Movie.mkv", ["Movie.srt", "Movie.ass", "Movie.ssa", "Movie.vtt", "Movie.sub"]),
        ("Movie.mkv", ["Movie.smi", "Movie.smil", "Movie.ttml", "Movie.dfxp", "Movie.tt"]),
        ("Movie.mkv", ["Movie.cdg", "Movie.mks", "Movie.rt", "Movie.scc", "Movie.stl"]),
        ("Movie.avi", ["Movie.mp3", "Movie.srt"]),
        ("Movie.webm", ["Movie.opus", "Movie.vtt"]),
        ("Movie.MKV", ["movie.mp3", "MOVIE.SRT", "Movie.En.SrT"]),
        ("Movie.mkv", ["Movie.en.srt", "Movie.srt", "movie.srt"]),
        ("Movie.mkv", ["Moviesen.srt", "Movie-srt", "Movie_.srt"]),
        ("Movie.mkv", ["Movie.en.srt"]),
        ("Movie.mkv", []),
        ("Movie.mkv", ["Sub/Movie.en.srt"]),
        ("Movie.mkv", ["Movie.en.srt", "Movie.en.srt"]),
        ("Movie.mkv", ["Movie.e.srt", "Movie.en.srt"]),
        ("Movie.mkv", ["Movie.en.srt.bak", "Movie.en.srt~", "Movie.en.srt.orig"]),
        ("Movie.mkv", ["Movie.ac3", "Movie.eac3", "Movie.dts", "Movie.aac"]),
        ("Movie.mkv", ["Movie.m4b", "Movie.m4p", "Movie.m4a"]),
        ("Movie.mkv", ["Movie.en.ac3", "Movie.en.mp3", "Movie.en.m4a"]),
        ("Movie.mkv", ["Movie.srt", "Other..srt", "..srt"]),
        ("Movie.mkv", ["Movie.en.srt", "Movie.EN.SRT"]),
        ("Movie.mkv", ["Movie.en.srt", "Movie.en.srt.old"]),
        ("Movie 2020.mkv", ["Movie 2020.en.srt", "Movie 2021.en.srt"]),
        ("Movie.mkv", ["Movie.en.srt", "Movie.en-US.srt", "Movie.en_US.srt"]),
        ("Movie.mkv", ["Movie.ass", "Movie.en.ass", "Movie.srt"]),
        ("Movie.mkv", ["Movie.en.srt", "Movie.en.idx", "Movie.en.sub"]),
        ("noext", ["noext.mp3", "noext.srt"]),
    ]
    for video, entries in listings:
        add(video, entries)

    with tempfile.TemporaryDirectory() as tmp:
        results = []
        for index, case in enumerate(cases):
            directory = Path(tmp) / f"case{index:03d}"
            directory.mkdir()
            for entry in case["entries"]:
                target = directory / entry
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(b"")
            # A directory named like a media file must not be discovered.
            (directory / "Movie.dir.mp3").mkdir(exist_ok=True)
            video = directory / case["video"]
            audio = discover_audio_files(video)
            subs = discover_subtitle_files(video)
            results.append({
                "video": case["video"],
                "entries": case["entries"],
                "audio": [p.name for p in audio],
                "subtitles": [p.name for p in subs],
                "subtitle_labels": [
                    {
                        "name": p.name,
                        "tag": subtitle_language_tag(p, video),
                        "label": subtitle_file_label(p, video),
                        "label_alone": subtitle_file_label(p),
                    }
                    for p in subs
                ],
            })

    tags = ["en", "ENG", "English", "en-US", "pt_BR", "zh-Hant-TW", "und", "zxx",
            "mis", "mul", "", None, "zz", "deu", "ger", "fr", "ja", "jpn", "es-419",
            "e", "xx-YY", "srt", "forced", "SDH", "  EN  "]
    languages = []
    for tag in tags:
        languages.append({
            "tag": tag,
            "canonical": canonical_tag(tag),
            "normalize": normalize(tag),
            "name": language_name(tag),
        })

    preference_lists = ["", "en", "en, ja", "en;ja|fr", "deu ger", "pt_BR, en-US",
                        "  ", "und", "en,,,ja"]
    preferences = [
        {"input": text, "parsed": list(parse_preferences(text))}
        for text in preference_lists
    ]

    candidate_sets = [
        ("en", [("a", None), ("b", "jpn"), ("c", "en"), ("d", "en-GB")]),
        ("en-GB", [("a", "en"), ("b", "en-GB"), ("c", "eng")]),
        ("deu", [("a", "de"), ("b", "ger")]),
        ("zz", [("a", "zz"), ("b", "en")]),
        ("", [("a", "en")]),
    ]
    picked = [
        {
            "preferences": list(parse_preferences(text)),
            "candidates": [[key, tag] for key, tag in candidates],
            "picked": pick_by_language(parse_preferences(text),
                                       [(key, tag) for key, tag in candidates]),
        }
        for text, candidates in candidate_sets
    ]

    selections = []
    for selection in [
        AudioDefault(), AudioPreferred(), AudioDisabled(),
        AudioTrackId(id=1), AudioLanguage(tag="en"),
        AudioExternal(file=Path("/media/Movie.en.ac3")),
        AudioExternal(file=Path("/media/Movie.ac3"), track=2),
    ]:
        selections.append({
            "selection": label_of(selection),
            "dump": selection.model_dump(mode="json"),
            "file_dump": selection.model_dump(mode="json", exclude_none=True),
        })
    for selection in [
        SubtitleDisabled(), SubtitlePreferred(), SubtitleDefault(),
        SubtitleTrackId(id=2), SubtitleLanguage(tag="ja"),
        SubtitleExternal(file=Path("/media/Movie.en.srt")),
        SubtitleExternal(file=Path("/media/Movie.srt"), track=1),
        SubtitleSite(language="en", source=SiteSubtitleKind.OWN),
        SubtitleSite(language="en", source=SiteSubtitleKind.AUTO),
    ]:
        selections.append({
            "selection": label_of(selection),
            "dump": selection.model_dump(mode="json"),
            "file_dump": selection.model_dump(mode="json", exclude_none=True),
        })

    oracle = {
        "meta": {
            "source": "gridplayer/utils/external_audio.py, external_subtitles.py, "
                      "track_language.py, models/audio_selection.py, "
                      "models/subtitle_selection.py",
            "upstream_commit": "0d395209d6a59a98c64019ab0fbe92d147602f83",
            "note": "Pure upstream functions called on synthetic empty-file "
                    "directories under a temp directory; no user data read.",
        },
        "cases": results,
        "languages": languages,
        "preferences": preferences,
        "picked": picked,
        "selections": selections,
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(oracle, indent=1, sort_keys=True) + "\n")
    print("cases:", len(results), "languages:", len(languages), "selections:", len(selections))


if __name__ == "__main__":
    main()
