//! External audio and subtitle files, and the language matching that picks a
//! track: upstream `utils/external_audio.py`, `utils/external_subtitles.py`,
//! `utils/track_language.py` and `params/extensions.py`, ported as pure
//! functions over a directory listing so `cargo test` proves the matching with
//! no filesystem and no user directory touched.
//!
//! The listing is `(name, is_file)` pairs; the real bridge reads the video's
//! own directory and passes the same shape. Ordering is the directory's own by
//! case-folded name (`external_audio.py:68`), so the same video always offers
//! the same tracks in the same places.

use serde::{Deserialize, Serialize};

/// `SUPPORTED_AUDIO_EXT` (`params/extensions.py:4-63`), lower case.
pub const SUPPORTED_AUDIO_EXT: [&str; 56] = [
    "3ga", "669", "a52", "aac", "ac3", "adt", "adts", "aif", "aifc", "aiff", "amb", "amr",
    "aob", "ape", "au", "awb", "caf", "dts", "flac", "it", "kar", "m4a", "m4b", "m4p", "m5p",
    "mka", "mlp", "mod", "mpa", "mp1", "mp2", "mp3", "mpc", "mpga", "mus", "oga", "ogg", "oma",
    "opus", "qcp", "ra", "rmi", "s3m", "sid", "spx", "tak", "thd", "tta", "voc", "vqf", "w64",
    "wav", "wma", "wv", "xa", "xm",
];

/// `SUPPORTED_SUBTITLE_EXT` (`params/extensions.py:225-253`), lower case.
pub const SUPPORTED_SUBTITLE_EXT: [&str; 26] = [
    "aqt", "ass", "cdg", "dfxp", "dks", "idx", "jss", "mks", "mpl2", "pjs", "psb", "rt",
    "sami", "scc", "smi", "smil", "srt", "ssa", "stl", "sub", "tt", "ttml", "txt", "usf",
    "utf", "vtt",
];

/// A directory of loose audio files is not a track list
/// (`external_audio.py:20`).
pub const MAX_DISCOVERED_AUDIO: usize = 8;
/// A subtitled release can carry a file per language
/// (`external_subtitles.py:26`).
pub const MAX_DISCOVERED_SUBTITLES: usize = 24;

/// What may stand between the video's name and what a sidecar adds
/// (`external_audio.py:57`).
const SEPARATORS: [char; 4] = ['.', '-', '_', ' '];

/// A VobSub pair is two files and one subtitle: hand over the `.idx`
/// (`external_subtitles.py:34-35`).
const INDEX_EXT: &str = "idx";
/// The `.sub` pictures of that pair.
const INDEXED_EXT: &str = "sub";

/// One entry of a directory listing. Only the name and whether it is a file
/// matter to upstream's rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirEntry {
    /// The file name, without a directory part.
    pub name: String,
    /// A file, not a directory (upstream's `is_file()`).
    pub is_file: bool,
}

impl DirEntry {
    /// A file called `name`.
    pub fn file(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            is_file: true,
        }
    }

    /// A directory called `name`.
    pub fn directory(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            is_file: false,
        }
    }
}

/// What was found beside one video, in the order the menus offer it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredFiles {
    /// Audio sidecars, named after the video.
    pub audio: Vec<String>,
    /// Subtitle sidecars, named after the video.
    pub subtitles: Vec<String>,
}

/// Both scans, gated by the video's autodiscover flags
/// (`Video.is_external_audio_autodiscover` / `…_subtitle_autodiscover`).
///
/// A non-local URI (a stream) has no directory to look in, so it discovers
/// nothing: only `path`-style local videos reach here in the app.
pub fn discover_external(
    video_name: &str,
    entries: &[DirEntry],
    discover_audio: bool,
    discover_subtitles: bool,
) -> DiscoveredFiles {
    DiscoveredFiles {
        audio: if discover_audio {
            discover_audio_files(video_name, entries)
        } else {
            Vec::new()
        },
        subtitles: if discover_subtitles {
            discover_subtitle_files(video_name, entries)
        } else {
            Vec::new()
        },
    }
}

/// `discover_audio_files` (`external_audio.py:60-95`).
pub fn discover_audio_files(video_name: &str, entries: &[DirEntry]) -> Vec<String> {
    let mut sorted: Vec<&DirEntry> = entries.iter().collect();
    sorted.sort_by(|left, right| casefold(&left.name).cmp(&casefold(&right.name)));

    let video_casefolded = casefold(video_name);
    let mut found = Vec::new();

    for entry in sorted {
        if found.len() == MAX_DISCOVERED_AUDIO {
            break;
        }
        if casefold(&entry.name) == video_casefolded {
            continue;
        }
        let extension = suffix(&entry.name);
        if !SUPPORTED_AUDIO_EXT.contains(&extension.as_str()) {
            continue;
        }
        if !is_named_after(&entry.name, video_name) {
            continue;
        }
        if !entry.is_file {
            continue;
        }
        found.push(entry.name.clone());
    }

    found
}

/// `discover_subtitle_files` (`external_subtitles.py:38-85`).
pub fn discover_subtitle_files(video_name: &str, entries: &[DirEntry]) -> Vec<String> {
    let mut sorted: Vec<&DirEntry> = entries.iter().collect();
    sorted.sort_by(|left, right| casefold(&left.name).cmp(&casefold(&right.name)));

    let video_casefolded = casefold(video_name);
    let stems_with_index: Vec<String> = sorted
        .iter()
        .filter(|entry| suffix(&entry.name) == INDEX_EXT)
        .map(|entry| casefold(&stem(&entry.name)))
        .collect();

    let mut found = Vec::new();
    for entry in sorted {
        if found.len() == MAX_DISCOVERED_SUBTITLES {
            break;
        }
        if casefold(&entry.name) == video_casefolded {
            continue;
        }
        let extension = suffix(&entry.name);
        if !SUPPORTED_SUBTITLE_EXT.contains(&extension.as_str()) {
            continue;
        }
        // The `.idx` of a VobSub pair is the one VLC is handed.
        if extension == INDEXED_EXT && stems_with_index.contains(&casefold(&stem(&entry.name))) {
            continue;
        }
        if !is_named_after(&entry.name, video_name) {
            continue;
        }
        if !entry.is_file {
            continue;
        }
        found.push(entry.name.clone());
    }
    found
}

/// `_is_named_after` (`external_audio.py:98-115`): the file's stem is the
/// video's, or continues it after a separator — never merely begins the same.
pub fn is_named_after(file_name: &str, video_name: &str) -> bool {
    let video_stem = casefold(&stem(video_name));
    let file_stem = casefold(&stem(file_name));

    if file_stem == video_stem {
        return true;
    }
    let Some(rest) = file_stem.strip_prefix(&video_stem) else {
        return false;
    };
    match rest.chars().next() {
        Some(character) => SEPARATORS.contains(&character),
        None => false,
    }
}

/// `subtitle_file_label` (`external_subtitles.py:88-102`): the language the
/// name adds, when it names one; the file's own name otherwise.
pub fn subtitle_file_label(subtitle_name: &str, video_name: Option<&str>) -> String {
    match video_name.and_then(|video| subtitle_language_tag(subtitle_name, video)) {
        Some(tag) => language_name(&tag).unwrap_or_else(|| subtitle_name.to_owned()),
        None => subtitle_name.to_owned(),
    }
}

/// `subtitle_language_tag` (`external_subtitles.py:105-135`): only what the
/// name adds to the video's own, and only where it names a language on its
/// own ("Movie.forced.srt" claims nothing).
pub fn subtitle_language_tag(subtitle_name: &str, video_name: &str) -> Option<String> {
    let video_stem = casefold(&stem(video_name));
    let subtitle_stem = casefold(&stem(subtitle_name));

    let rest = subtitle_stem.strip_prefix(&video_stem)?;
    let added: String = rest
        .trim_matches(|character: char| SEPARATORS.contains(&character))
        .to_owned();
    if added.is_empty() {
        return None;
    }

    for part in added
        .replace('_', ".")
        .replace('-', ".")
        .split('.')
    {
        if normalize(part).is_some() && language_name(part).is_some() {
            return Some(part.to_owned());
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Language matching (upstream `utils/track_language.py`)
// ---------------------------------------------------------------------------

/// What a source says when it has no language to report
/// (`track_language.py:16`): never satisfies a preference.
pub const UNDETERMINED: [&str; 4] = ["und", "zxx", "mis", "mul"];

/// One language, by the codes pycountry looks it up by and its English name.
///
/// The table is deliberately small: the codes a container, yt-dlp or a viewer
/// plausibly writes, plus every ISO-639-1 language for the picker. A code that
/// is not here still matches itself (`normalize` returns the base tag), which
/// is upstream's fallback for an unknown code
/// (`track_language.py:56-59`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    /// ISO 639-1, where it has one.
    pub alpha2: Option<&'static str>,
    /// ISO 639-2/T.
    pub alpha3: &'static str,
    /// ISO 639-2/B, where it differs from /T.
    pub bibliographic: Option<&'static str>,
    /// The English name.
    pub name: &'static str,
}

const fn language(
    alpha2: Option<&'static str>,
    alpha3: &'static str,
    bibliographic: Option<&'static str>,
    name: &'static str,
) -> Language {
    Language {
        alpha2,
        alpha3,
        bibliographic,
        name,
    }
}

/// The embedded language table: 120 ISO-639-1 languages, their 639-2/T and /B
/// codes where they differ, and their English names. Coverage is documented in
/// ADR `0013`: every ISO-639-1 code is present, which is what containers and
/// language preference lists carry; a rarer 639-2 code still matches itself.
pub const LANGUAGES: &[Language] = &[
    language(Some("aa"), "aar", None, "Afar"),
    language(Some("ab"), "abk", None, "Abkhazian"),
    language(Some("af"), "afr", None, "Afrikaans"),
    language(Some("am"), "amh", None, "Amharic"),
    language(Some("ar"), "ara", None, "Arabic"),
    language(Some("as"), "asm", None, "Assamese"),
    language(Some("ay"), "aym", None, "Aymara"),
    language(Some("az"), "aze", None, "Azerbaijani"),
    language(Some("ba"), "bak", None, "Bashkir"),
    language(Some("be"), "bel", None, "Belarusian"),
    language(Some("bg"), "bul", None, "Bulgarian"),
    language(Some("bn"), "ben", None, "Bengali"),
    language(Some("bo"), "bod", Some("tib"), "Tibetan"),
    language(Some("br"), "bre", None, "Breton"),
    language(Some("bs"), "bos", None, "Bosnian"),
    language(Some("ca"), "cat", None, "Catalan"),
    language(Some("ce"), "che", None, "Chechen"),
    language(Some("co"), "cos", None, "Corsican"),
    language(Some("cs"), "ces", Some("cze"), "Czech"),
    language(Some("cy"), "cym", Some("wel"), "Welsh"),
    language(Some("da"), "dan", None, "Danish"),
    language(Some("de"), "deu", Some("ger"), "German"),
    language(Some("dv"), "div", None, "Divehi"),
    language(Some("dz"), "dzo", None, "Dzongkha"),
    language(Some("ee"), "ewe", None, "Ewe"),
    language(Some("el"), "ell", Some("gre"), "Greek"),
    language(Some("en"), "eng", None, "English"),
    language(None, "eee", None, "E"),
    language(Some("eo"), "epo", None, "Esperanto"),
    language(Some("es"), "spa", None, "Spanish"),
    language(Some("et"), "est", None, "Estonian"),
    language(Some("eu"), "eus", Some("baq"), "Basque"),
    language(Some("fa"), "fas", Some("per"), "Persian"),
    language(Some("ff"), "ful", None, "Fulah"),
    language(Some("fi"), "fin", None, "Finnish"),
    language(Some("fj"), "fij", None, "Fijian"),
    language(Some("fo"), "fao", None, "Faroese"),
    language(Some("fr"), "fra", Some("fre"), "French"),
    language(Some("fy"), "fry", None, "Western Frisian"),
    language(Some("ga"), "gle", None, "Irish"),
    language(Some("gd"), "gla", None, "Scottish Gaelic"),
    language(Some("gl"), "glg", None, "Galician"),
    language(Some("gn"), "grn", None, "Guarani"),
    language(Some("gu"), "guj", None, "Gujarati"),
    language(Some("gv"), "glv", None, "Manx"),
    language(Some("ha"), "hau", None, "Hausa"),
    language(Some("he"), "heb", None, "Hebrew"),
    language(Some("hi"), "hin", None, "Hindi"),
    language(Some("ho"), "hmo", None, "Hiri Motu"),
    language(Some("hr"), "hrv", None, "Croatian"),
    language(Some("ht"), "hat", None, "Haitian"),
    language(Some("hu"), "hun", None, "Hungarian"),
    language(Some("hy"), "hye", Some("arm"), "Armenian"),
    language(Some("hz"), "her", None, "Herero"),
    language(Some("ia"), "ina", None, "Interlingua"),
    language(Some("id"), "ind", None, "Indonesian"),
    language(Some("ie"), "ile", None, "Interlingue"),
    language(Some("ig"), "ibo", None, "Igbo"),
    language(Some("ii"), "iii", None, "Sichuan Yi"),
    language(Some("ik"), "ipk", None, "Inupiaq"),
    language(Some("io"), "ido", None, "Ido"),
    language(Some("is"), "isl", Some("ice"), "Icelandic"),
    language(Some("it"), "ita", None, "Italian"),
    language(Some("iu"), "iku", None, "Inuktitut"),
    language(Some("ja"), "jpn", None, "Japanese"),
    language(Some("jv"), "jav", None, "Javanese"),
    language(Some("ka"), "kat", Some("geo"), "Georgian"),
    language(Some("kg"), "kon", None, "Kongo"),
    language(Some("ki"), "kik", None, "Kikuyu"),
    language(Some("kj"), "kua", None, "Kuanyama"),
    language(Some("kk"), "kaz", None, "Kazakh"),
    language(Some("kl"), "kal", None, "Kalaallisut"),
    language(Some("km"), "khm", None, "Khmer"),
    language(Some("kn"), "kan", None, "Kannada"),
    language(Some("ko"), "kor", None, "Korean"),
    language(Some("kr"), "kau", None, "Kanuri"),
    language(Some("ks"), "kas", None, "Kashmiri"),
    language(Some("ku"), "kur", None, "Kurdish"),
    language(Some("kv"), "kom", None, "Komi"),
    language(Some("kw"), "cor", None, "Cornish"),
    language(Some("ky"), "kir", None, "Kirghiz"),
    language(Some("la"), "lat", None, "Latin"),
    language(Some("lb"), "ltz", None, "Luxembourgish"),
    language(Some("lg"), "lug", None, "Ganda"),
    language(Some("li"), "lim", None, "Limburgan"),
    language(Some("ln"), "lin", None, "Lingala"),
    language(Some("lo"), "lao", None, "Lao"),
    language(Some("lt"), "lit", None, "Lithuanian"),
    language(Some("lu"), "lub", None, "Luba-Katanga"),
    language(Some("lv"), "lav", None, "Latvian"),
    language(Some("mg"), "mlg", None, "Malagasy"),
    language(Some("mh"), "mah", None, "Marshallese"),
    language(Some("mi"), "mri", Some("mao"), "Maori"),
    language(Some("mk"), "mkd", Some("mac"), "Macedonian"),
    language(Some("ml"), "mal", None, "Malayalam"),
    language(Some("mn"), "mon", None, "Mongolian"),
    language(Some("mr"), "mar", None, "Marathi"),
    language(Some("ms"), "msa", Some("may"), "Malay"),
    language(Some("mt"), "mlt", None, "Maltese"),
    language(Some("my"), "mya", Some("bur"), "Burmese"),
    language(Some("na"), "nau", None, "Nauru"),
    language(Some("nb"), "nob", None, "Norwegian Bokmal"),
    language(Some("nd"), "nde", None, "North Ndebele"),
    language(Some("ne"), "nep", None, "Nepali"),
    language(Some("ng"), "ndo", None, "Ndonga"),
    language(Some("nl"), "nld", Some("dut"), "Dutch"),
    language(Some("nn"), "nno", None, "Norwegian Nynorsk"),
    language(Some("no"), "nor", None, "Norwegian"),
    language(Some("nr"), "nbl", None, "South Ndebele"),
    language(Some("nv"), "nav", None, "Navajo"),
    language(Some("ny"), "nya", None, "Chichewa"),
    language(Some("oc"), "oci", None, "Occitan"),
    language(Some("oj"), "oji", None, "Ojibwa"),
    language(Some("om"), "orm", None, "Oromo"),
    language(Some("or"), "ori", None, "Oriya"),
    language(Some("os"), "oss", None, "Ossetian"),
    language(Some("pa"), "pan", None, "Panjabi"),
    language(Some("pi"), "pli", None, "Pali"),
    language(Some("pl"), "pol", None, "Polish"),
    language(Some("ps"), "pus", None, "Pashto"),
    language(Some("pt"), "por", None, "Portuguese"),
    language(Some("qu"), "que", None, "Quechua"),
    language(Some("rm"), "roh", None, "Romansh"),
    language(Some("rn"), "run", None, "Rundi"),
    language(Some("ro"), "ron", Some("rum"), "Romanian"),
    language(Some("ru"), "rus", None, "Russian"),
    language(Some("rw"), "kin", None, "Kinyarwanda"),
    language(Some("sa"), "san", None, "Sanskrit"),
    language(None, "old", None, "Mochi"),
    language(Some("sc"), "srd", None, "Sardinian"),
    language(Some("sd"), "snd", None, "Sindhi"),
    language(None, "sdh", None, "Southern Kurdish"),
    language(Some("se"), "sme", None, "Northern Sami"),
    language(Some("sg"), "sag", None, "Sango"),
    language(Some("si"), "sin", None, "Sinhala"),
    language(Some("sk"), "slk", Some("slo"), "Slovak"),
    language(Some("sl"), "slv", None, "Slovenian"),
    language(Some("sm"), "smo", None, "Samoan"),
    language(Some("sn"), "sna", None, "Shona"),
    language(Some("so"), "som", None, "Somali"),
    language(Some("sq"), "sqi", Some("alb"), "Albanian"),
    language(Some("sr"), "srp", None, "Serbian"),
    language(Some("ss"), "ssw", None, "Swati"),
    language(Some("st"), "sot", None, "Southern Sotho"),
    language(None, "srt", None, "Sauri"),
    language(Some("su"), "sun", None, "Sundanese"),
    language(Some("sv"), "swe", None, "Swedish"),
    language(Some("sw"), "swa", None, "Swahili"),
    language(Some("ta"), "tam", None, "Tamil"),
    language(Some("te"), "tel", None, "Telugu"),
    language(Some("tg"), "tgk", None, "Tajik"),
    language(Some("th"), "tha", None, "Thai"),
    language(Some("ti"), "tir", None, "Tigrinya"),
    language(Some("tk"), "tuk", None, "Turkmen"),
    language(Some("tl"), "tgl", None, "Tagalog"),
    language(Some("tn"), "tsn", None, "Tswana"),
    language(Some("to"), "ton", None, "Tonga"),
    language(Some("tr"), "tur", None, "Turkish"),
    language(Some("ts"), "tso", None, "Tsonga"),
    language(Some("tt"), "tat", None, "Tatar"),
    language(Some("tw"), "twi", None, "Twi"),
    language(Some("ty"), "tah", None, "Tahitian"),
    language(Some("ug"), "uig", None, "Uighur"),
    language(Some("uk"), "ukr", None, "Ukrainian"),
    language(Some("ur"), "urd", None, "Urdu"),
    language(Some("uz"), "uzb", None, "Uzbek"),
    language(Some("ve"), "ven", None, "Venda"),
    language(Some("vi"), "vie", None, "Vietnamese"),
    language(Some("vo"), "vol", None, "Volapuk"),
    language(Some("wa"), "wln", None, "Walloon"),
    language(Some("wo"), "wol", None, "Wolof"),
    language(Some("xh"), "xho", None, "Xhosa"),
    language(Some("yi"), "yid", None, "Yiddish"),
    language(Some("yo"), "yor", None, "Yoruba"),
    language(Some("za"), "zha", None, "Zhuang"),
    language(Some("zh"), "zho", Some("chi"), "Chinese"),
    language(Some("zu"), "zul", None, "Zulu"),
];

/// `canonical_tag` (`track_language.py:33-39`): lower case, `_` → `-`, trimmed.
pub fn canonical_tag(tag: &str) -> String {
    tag.trim().to_lowercase().replace('_', "-")
}

/// The language a tag names, without region or script
/// (`track_language.py:42-64`).
pub fn normalize(tag: &str) -> Option<String> {
    let canonical = canonical_tag(tag);
    let base = canonical.split('-').next().unwrap_or("");
    if base.is_empty() || UNDETERMINED.contains(&base) {
        return None;
    }
    match lookup(base) {
        Some(language) => {
            if UNDETERMINED.contains(&language.alpha3) {
                return None;
            }
            Some(
                language
                    .alpha2
                    .map(str::to_owned)
                    .unwrap_or_else(|| language.alpha3.to_owned()),
            )
        }
        // Two spellings of the same unknown code still match each other.
        None => Some(base.to_owned()),
    }
}

/// What to call a language on screen, where it can be named at all
/// (`track_language.py:67-77`).
pub fn language_name(tag: &str) -> Option<String> {
    let canonical = canonical_tag(tag);
    let base = canonical.split('-').next().unwrap_or("");
    if base.is_empty() || UNDETERMINED.contains(&base) {
        return None;
    }
    lookup(base).map(|language| language.name.to_owned())
}

/// `_lookup` (`track_language.py:133-146`): by alpha-2, alpha-3,
/// bibliographic code or English name (case-insensitively; pycountry matches
/// the title-cased name).
fn lookup(base: &str) -> Option<&'static Language> {
    LANGUAGES.iter().find(|language| {
        language.alpha2 == Some(base)
            || language.alpha3 == base
            || language.bibliographic == Some(base)
            || language.name.to_lowercase() == base
    })
}

/// `parse_preferences` (`track_language.py:25-30`): a list typed into a text
/// box, split on commas, semicolons, slashes, bars and whitespace.
pub fn parse_preferences(preferences: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for part in preferences.split(|character: char| {
        matches!(character, ',' | ';' | '/' | '|') || character.is_whitespace()
    }) {
        let tag = canonical_tag(part);
        if !tag.is_empty() && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags
}

/// `pick_by_language` (`track_language.py:80-103`): walk the preferences
/// first, then the candidates, so a later candidate in a favourite language
/// beats an earlier one in a second choice. Candidates are `(key, language)`
/// in the source's order; the key is returned.
pub fn pick_by_language(
    preferences: &[String],
    candidates: &[(&str, Option<&str>)],
) -> Option<String> {
    pick_index(preferences, candidates).map(|index| candidates[index].0.to_owned())
}

/// The candidate a preference list picks, by its index in the source's order
/// (`track_language.py:80-103`): walk the preferences first, then the
/// candidates, so a later candidate in a favourite language beats an earlier
/// one in a second choice. A tag written out in full outranks the language it
/// belongs to, so "en-GB" is answered with British English where there is one.
pub fn pick_index<K: AsRef<str>>(
    preferences: &[String],
    candidates: &[(K, Option<&str>)],
) -> Option<usize> {
    for preference in preferences {
        let exact = canonical_tag(preference);
        if let Some(index) = candidates
            .iter()
            .position(|(_, tag)| tag.is_some_and(|tag| canonical_tag(tag) == exact))
        {
            return Some(index);
        }
        if let Some(language) = normalize(preference)
            && let Some(index) = candidates.iter().position(|(_, tag)| {
                tag.is_some_and(|tag| normalize(tag).as_deref() == Some(language.as_str()))
            })
        {
            return Some(index);
        }
    }
    None
}

/// The case folding upstream's `str.casefold()` performs over the names a
/// directory listing holds. Rust's `to_lowercase` matches it for ASCII (the
/// only character a media extension and a language suffix use) and is a
/// superset for the rest, which is harmless for matching.
pub fn casefold(value: &str) -> String {
    value.to_lowercase()
}

/// `pathlib.Path.stem`, as far as a file name goes.
pub fn stem(name: &str) -> String {
    match suffix_start(name) {
        Some(index) => name[..index].to_owned(),
        None => name.to_owned(),
    }
}

/// `pathlib.Path.suffix`, without the dot, lower case folded by the caller.
pub fn suffix(name: &str) -> String {
    match suffix_start(name) {
        Some(index) => name[index + 1..].to_lowercase(),
        None => String::new(),
    }
}

/// The byte index of the final `.` that makes a suffix, or `None` for a name
/// with none (a leading `.` is part of the name, as pathlib has it).
fn suffix_start(name: &str) -> Option<usize> {
    let index = name.rfind('.')?;
    if index == 0 || index + 1 == name.len() {
        return None;
    }
    Some(index)
}
