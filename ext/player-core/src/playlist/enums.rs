//! Every string enum the `.gpls` format uses, with upstream's exact values.
//!
//! Upstream `gridplayer/params/static.py` declares these as `AutoName(Enum)`
//! whose `_generate_next_value_` returns `name.lower()`, so `VideoCellViewMode.FILL`
//! is `"fill"` and `VideoEndAction.LOOP_FILE` is `"loop_file"`. `docs/SPEC.md`
//! §6.3 lists the verified set. Values are the file format: never rename or
//! re-derive one by string-munging a variant name.

/// Declares a string enum backed by the exact `snake_case` values in the
/// `.gpls` file, plus `as_str`/`parse`/`ALL` for the rest of the codec.
macro_rules! gpls_enum {
    (
        $(#[$meta:meta])*
        $name:ident {
            $($variant:ident => $value:literal),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(
            Debug,
            Clone,
            Copy,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            serde::Serialize,
            serde::Deserialize,
        )]
        pub enum $name {
            $(
                /// The `$value` value.
                #[serde(rename = $value)]
                $variant,
            )*
        }

        impl $name {
            /// The exact string written to the file.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $value,)*
                }
            }

            /// Every value, in upstream's declaration order (which is the order
            /// flag lists such as `tile_snaps` are written in).
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// The value a file's string names, if it is one of ours.
            pub fn parse(value: &str) -> Option<Self> {
                match value {
                    $($value => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(self.as_str())
            }
        }
    };
}

gpls_enum! {
    /// How the cells are laid out (`playlist/grid_mode`, `grid_state.mode`).
    GridMode {
        AutoRows => "auto_rows",
        AutoCols => "auto_cols",
        AutoShapes => "auto_shapes",
        Fixed => "fixed",
        Free => "free",
        Mosaic => "mosaic",
    }
}

gpls_enum! {
    /// Free Tiles tiles that may overlap.
    TileOverlap {
        Off => "off",
        On => "on",
        Push => "push",
    }
}

gpls_enum! {
    /// Whether a resized tile keeps its picture's shape.
    TileResize {
        Fit => "fit",
        Keep => "keep",
    }
}

gpls_enum! {
    /// How hard a moved tile is pulled to what it lined up with.
    TilePull {
        Off => "off",
        Near => "near",
        Far => "far",
    }
}

gpls_enum! {
    /// What a moved or resized tile snaps to.
    TileSnap {
        TileEdges => "tile_edges",
        TileMiddles => "tile_middles",
        WindowEdges => "window_edges",
        WindowMiddle => "window_middle",
        OldPlace => "old_place",
        VideoShape => "video_shape",
        EqualGaps => "equal_gaps",
    }
}

gpls_enum! {
    /// When a cell's overlay shows.
    OverlayShow {
        Pointer => "pointer",
        Always => "always",
        Never => "never",
    }
}

gpls_enum! {
    /// The parts of a cell's overlay.
    OverlayPart {
        Title => "title",
        ListPlace => "list_place",
        Size => "size",
        Parameters => "parameters",
        Close => "close",
        PlayPause => "play_pause",
        PreviousNext => "previous_next",
        Time => "time",
        SeekBar => "seek_bar",
        Volume => "volume",
    }
}

gpls_enum! {
    /// What stays marked on a cell once its controls are gone.
    OverlayMark {
        Paused => "paused",
        SoundOn => "sound_on",
        Loud => "loud",
        Live => "live",
        Speed => "speed",
        Zoomed => "zoomed",
        SyncOffset => "sync_offset",
        Loop => "loop",
        Effects => "effects",
        ListPlace => "list_place",
    }
}

gpls_enum! {
    /// The Single Mode strip.
    StripMode {
        Off => "off",
        Swap => "swap",
        Fixed => "fixed",
    }
}

gpls_enum! {
    /// Which side the Single Mode strip is on.
    StripSide {
        Auto => "auto",
        Right => "right",
        Left => "left",
        Bottom => "bottom",
        Top => "top",
    }
}

gpls_enum! {
    /// What dropping files into the grid does.
    DropAction {
        Insert => "insert",
        Replace => "replace",
    }
}

gpls_enum! {
    /// How a video is fitted into its cell.
    VideoCellViewMode {
        Fill => "fill",
        Fit => "fit",
        Stretch => "stretch",
    }
}

gpls_enum! {
    /// What a zoomed or cropped picture is anchored to.
    VideoAnchor {
        Center => "center",
        Top => "top",
        Bottom => "bottom",
        Left => "left",
        Right => "right",
        TopLeft => "top_left",
        TopRight => "top_right",
        BottomLeft => "bottom_left",
        BottomRight => "bottom_right",
    }
}

gpls_enum! {
    /// A clockwise turn of the picture, or its mirror.
    VideoTransform {
        Rotate90 => "rotate_90",
        Rotate180 => "rotate_180",
        Rotate270 => "rotate_270",
        Hflip => "hflip",
        Vflip => "vflip",
        Transpose => "transpose",
        Antitranspose => "antitranspose",
        None => "none",
    }
}

gpls_enum! {
    /// Whether deinterlacing is used for a video.
    VideoDeinterlace {
        Auto => "auto",
        On => "on",
        Off => "off",
    }
}

gpls_enum! {
    /// Which deinterlacing filter.
    VideoDeinterlaceMode {
        Auto => "auto",
        Discard => "discard",
        Blend => "blend",
        Mean => "mean",
        Bob => "bob",
        Linear => "linear",
        X => "x",
        Yadif => "yadif",
        Yadif2x => "yadif2x",
        Phosphor => "phosphor",
        Ivtc => "ivtc",
    }
}

gpls_enum! {
    /// How a still picture is scaled up.
    PictureScaling {
        Smooth => "smooth",
        Pixelated => "pixelated",
    }
}

gpls_enum! {
    /// Which files a folder action steps through.
    FolderKinds {
        Same => "same",
        Videos => "videos",
        Music => "music",
        Pictures => "pictures",
        VideosMusic => "videos_music",
        VideosPictures => "videos_pictures",
        MusicPictures => "music_pictures",
        Everything => "everything",
    }
}

gpls_enum! {
    /// What a video does when it ends.
    VideoEndAction {
        LoopFile => "loop_file",
        NextFile => "next_file",
        PreviousFile => "previous_file",
        ShuffleFile => "shuffle_file",
        Pause => "pause",
        Stop => "stop",
        Close => "close",
    }
}

gpls_enum! {
    /// What a cell does when a list item will not play.
    ListFailAction {
        ShowError => "show_error",
        PlayNext => "play_next",
    }
}

gpls_enum! {
    /// What a cell does at the end of the list it plays.
    ListEndAction {
        StartOver => "start_over",
        Pause => "pause",
        Stop => "stop",
        Close => "close",
    }
}

gpls_enum! {
    /// How files added to the grid are given cells.
    AddMode {
        CellEach => "cell_each",
        OneCell => "one_cell",
        CellPerFile => "cell_per_file",
        Ask => "ask",
    }
}

gpls_enum! {
    /// How a list is shown.
    ListView {
        Titles => "titles",
        TitlesAndLocations => "titles_and_locations",
        Locations => "locations",
        Thumbnails => "thumbnails",
    }
}

gpls_enum! {
    /// How often a linked list is read again.
    ListUpdate {
        OnLoad => "on_load",
        FiveMinutes => "five_minutes",
        FifteenMinutes => "fifteen_minutes",
        Hourly => "hourly",
        SixHours => "six_hours",
        Daily => "daily",
        Manual => "manual",
        Custom => "custom",
    }
}

gpls_enum! {
    /// The order a list was put in by what its items are.
    ListSort {
        Name => "name",
        Length => "length",
        Group => "group",
        Views => "views",
        Published => "published",
        Shuffle => "shuffle",
    }
}

gpls_enum! {
    /// What a list was read from.
    ListSourceKind {
        Folder => "folder",
        File => "file",
        Url => "url",
    }
}

gpls_enum! {
    /// How a video starts.
    VideoInitialState {
        Playing => "playing",
        Paused => "paused",
        Stopped => "stopped",
    }
}

gpls_enum! {
    /// How seeks are synced between cells.
    SeekSyncMode {
        Disabled => "disabled",
        Percent => "percent",
        Timecode => "timecode",
    }
}

gpls_enum! {
    /// What closing a playlist with unsaved changes does.
    UnsavedChangesMode {
        Ask => "ask",
        Discard => "discard",
        AutoSaveDiscard => "auto_save_discard",
        AutoSaveAsk => "auto_save_ask",
    }
}

gpls_enum! {
    /// Retrying a stream that dropped.
    NetworkRetryMode {
        Off => "off",
        Times => "times",
        Infinite => "infinite",
    }
}

gpls_enum! {
    /// Which sound track a video plays.
    AudioTrackMode {
        Default => "default",
        Preferred => "preferred",
        Disabled => "disabled",
    }
}

gpls_enum! {
    /// Which subtitle track a video shows.
    SubtitleTrackMode {
        Disabled => "disabled",
        Preferred => "preferred",
        Default => "default",
    }
}

gpls_enum! {
    /// How subtitle text is outlined.
    SubtitleOutline {
        None => "none",
        Thin => "thin",
        Normal => "normal",
        Thick => "thick",
    }
}

gpls_enum! {
    /// What fills the grid behind the cells.
    Background {
        Theme => "theme",
        Custom => "custom",
    }
}

gpls_enum! {
    /// Which speakers the sound goes to.
    AudioChannelMode {
        Unset => "unset",
        Stereo => "stereo",
        Rstereo => "rstereo",
        Left => "left",
        Right => "right",
        Dolbys => "dolbys",
        Headphones => "headphones",
        Mono => "mono",
    }
}

gpls_enum! {
    /// How much a video's volume is evened out.
    Levelling {
        Off => "off",
        Light => "light",
        Strong => "strong",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_the_exact_file_strings() {
        assert_eq!(VideoCellViewMode::Stretch.as_str(), "stretch");
        assert_eq!(VideoEndAction::LoopFile.as_str(), "loop_file");
        assert_eq!(VideoEndAction::ShuffleFile.as_str(), "shuffle_file");
        assert_eq!(VideoTransform::Rotate270.as_str(), "rotate_270");
        assert_eq!(VideoTransform::Antitranspose.as_str(), "antitranspose");
        assert_eq!(VideoDeinterlaceMode::Yadif2x.as_str(), "yadif2x");
        assert_eq!(VideoDeinterlaceMode::Ivtc.as_str(), "ivtc");
        assert_eq!(VideoAnchor::TopLeft.as_str(), "top_left");
        assert_eq!(ListEndAction::StartOver.as_str(), "start_over");
        assert_eq!(ListFailAction::PlayNext.as_str(), "play_next");
        assert_eq!(AddMode::CellEach.as_str(), "cell_each");
        assert_eq!(AudioChannelMode::Rstereo.as_str(), "rstereo");
        assert_eq!(AudioChannelMode::Dolbys.as_str(), "dolbys");
        assert_eq!(FolderKinds::VideosMusic.as_str(), "videos_music");
        assert_eq!(GridMode::AutoRows.as_str(), "auto_rows");
        assert_eq!(AudioTrackMode::Default.as_str(), "default");
        assert_eq!(SubtitleTrackMode::Disabled.as_str(), "disabled");
        assert_eq!(NetworkRetryMode::Times.as_str(), "times");
        assert_eq!(ListUpdate::OnLoad.as_str(), "on_load");
        assert_eq!(
            ListView::TitlesAndLocations.as_str(),
            "titles_and_locations"
        );
        assert_eq!(Levelling::Strong.as_str(), "strong");
        assert_eq!(OverlayShow::Never.as_str(), "never");
        assert_eq!(SeekSyncMode::Timecode.as_str(), "timecode");
        assert_eq!(UnsavedChangesMode::AutoSaveAsk.as_str(), "auto_save_ask");
        assert_eq!(Background::Theme.as_str(), "theme");
        assert_eq!(ListSourceKind::Url.as_str(), "url");
        assert_eq!(TileSnap::VideoShape.as_str(), "video_shape");
        assert_eq!(OverlayPart::SeekBar.as_str(), "seek_bar");
        assert_eq!(OverlayMark::SyncOffset.as_str(), "sync_offset");
        assert_eq!(StripSide::Bottom.as_str(), "bottom");
        assert_eq!(DropAction::Replace.as_str(), "replace");
        assert_eq!(VideoInitialState::Stopped.as_str(), "stopped");
    }

    #[test]
    fn parse_round_trips_every_value() {
        for value in VideoEndAction::ALL {
            assert_eq!(VideoEndAction::parse(value.as_str()), Some(*value));
        }
        for value in OverlayMark::ALL {
            assert_eq!(OverlayMark::parse(value.as_str()), Some(*value));
        }
        for value in AudioChannelMode::ALL {
            assert_eq!(AudioChannelMode::parse(value.as_str()), Some(*value));
        }
        assert_eq!(VideoEndAction::parse("dir_shuffle"), None);
    }

    #[test]
    fn serde_uses_the_file_strings() {
        let json = serde_json::to_string(&VideoTransform::Rotate90).unwrap();
        assert_eq!(json, "\"rotate_90\"");
        let parsed: VideoTransform = serde_json::from_str("\"antitranspose\"").unwrap();
        assert_eq!(parsed, VideoTransform::Antitranspose);
        assert!(
            serde_json::from_str::<VideoCellViewMode>("\"16:9\"").is_err(),
            "a legacy aspect ratio string is no view mode (oracle case \
             legacy_aspect_ratio_string_rejected)",
        );
    }

    /// Upstream's own enum tables, exported by running its bindings probe
    /// (`scripts/parity/export_gpls_fixtures.py`, `enums` in
    /// `settings_bindings_maps.json`).
    const UPSTREAM_ENUMS: &str =
        include_str!("../../../../tests/fixtures/parity/settings_bindings_maps.json");

    /// Every enum here, by the name upstream calls it. A new enum has to be
    /// added to this list to be checked.
    fn our_enums() -> Vec<(&'static str, Vec<&'static str>)> {
        vec![
            (
                "GridMode",
                GridMode::ALL.iter().map(|value| value.as_str()).collect(),
            ),
            (
                "TileOverlap",
                TileOverlap::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "TileResize",
                TileResize::ALL.iter().map(|value| value.as_str()).collect(),
            ),
            (
                "TilePull",
                TilePull::ALL.iter().map(|value| value.as_str()).collect(),
            ),
            (
                "TileSnap",
                TileSnap::ALL.iter().map(|value| value.as_str()).collect(),
            ),
            (
                "OverlayShow",
                OverlayShow::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "OverlayPart",
                OverlayPart::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "OverlayMark",
                OverlayMark::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "StripMode",
                StripMode::ALL.iter().map(|value| value.as_str()).collect(),
            ),
            (
                "StripSide",
                StripSide::ALL.iter().map(|value| value.as_str()).collect(),
            ),
            (
                "DropAction",
                DropAction::ALL.iter().map(|value| value.as_str()).collect(),
            ),
            (
                "VideoCellViewMode",
                VideoCellViewMode::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "VideoAnchor",
                VideoAnchor::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "VideoTransform",
                VideoTransform::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "VideoDeinterlace",
                VideoDeinterlace::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "VideoDeinterlaceMode",
                VideoDeinterlaceMode::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "PictureScaling",
                PictureScaling::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "FolderKinds",
                FolderKinds::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "VideoEndAction",
                VideoEndAction::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "ListFailAction",
                ListFailAction::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "ListEndAction",
                ListEndAction::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "AddMode",
                AddMode::ALL.iter().map(|value| value.as_str()).collect(),
            ),
            (
                "ListView",
                ListView::ALL.iter().map(|value| value.as_str()).collect(),
            ),
            (
                "ListUpdate",
                ListUpdate::ALL.iter().map(|value| value.as_str()).collect(),
            ),
            (
                "ListSort",
                ListSort::ALL.iter().map(|value| value.as_str()).collect(),
            ),
            (
                "ListSourceKind",
                ListSourceKind::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "VideoInitialState",
                VideoInitialState::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "SeekSyncMode",
                SeekSyncMode::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "UnsavedChangesMode",
                UnsavedChangesMode::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "NetworkRetryMode",
                NetworkRetryMode::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "AudioTrackMode",
                AudioTrackMode::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "SubtitleTrackMode",
                SubtitleTrackMode::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "SubtitleOutline",
                SubtitleOutline::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "Background",
                Background::ALL.iter().map(|value| value.as_str()).collect(),
            ),
            (
                "AudioChannelMode",
                AudioChannelMode::ALL
                    .iter()
                    .map(|value| value.as_str())
                    .collect(),
            ),
            (
                "Levelling",
                Levelling::ALL.iter().map(|value| value.as_str()).collect(),
            ),
        ]
    }

    #[test]
    fn every_value_matches_the_exported_upstream_tables() {
        let bindings: serde_json::Value =
            serde_json::from_str(UPSTREAM_ENUMS).expect("the bindings fixture is JSON");
        let upstream = bindings["enums"].as_object().expect("an enums object");

        for (name, values) in our_enums() {
            let theirs = upstream[name]
                .as_array()
                .unwrap_or_else(|| panic!("{name} is in the fixture"))
                .iter()
                .map(|value| value.as_str().expect("a string value"))
                .collect::<Vec<_>>();

            assert_eq!(values, theirs, "{name} drifted from upstream");
        }

        assert_eq!(
            our_enums().len(),
            upstream.len(),
            "every exported enum is checked (ours: {}, upstream: {})",
            our_enums().len(),
            upstream.len(),
        );
    }

    #[test]
    fn declaration_order_is_upstreams_order() {
        // `overlay_marks_shown` and `tile_snaps` are written in this order.
        assert_eq!(
            OverlayMark::ALL.first().map(|mark| mark.as_str()),
            Some("paused"),
        );
        assert_eq!(
            TileSnap::ALL.last().map(|snap| snap.as_str()),
            Some("equal_gaps"),
        );
    }
}
