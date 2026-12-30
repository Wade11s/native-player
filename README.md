# NativePlayer

A native macOS multi-video grid player built with **Native Shell (TSX UI + Rust nshm core)** and **libmpv**, focused on **local video files and folders** and compatible with GridPlayer `.gpls` playlists.

Inspired by — and behaviorally compatible with local playback features of — [`vzhd1701/gridplayer`](https://github.com/vzhd1701/gridplayer), rebuilt from the ground up without Qt or an embedded Python runtime.

## Status

🚧 **Phases 0–3 roadmap implemented** — hardening, architecture unification, and interactive feature integration are actively tracked in GitHub issues (see `#93`–`#102`).

| Resource | Link |
|---|---|
| Full Product & Engineering SPEC | [`docs/SPEC.md`](docs/SPEC.md) |
| Pinned Master Tracking Issue | [#1 — Implementation Roadmap](https://github.com/Wade11s/native-player/issues/1) |
| GitHub Milestones | [All Milestones](https://github.com/Wade11s/native-player/milestones) |
| SPEC Sub-issue Index | [SPEC §13.2](docs/SPEC.md#132-sub-issue-index) |
| Agent & Execution Rules (models, testing, review, auto-merge) | [`AGENTS.md`](AGENTS.md) |
| Design System & Motion Inventories | [`DESIGN.md`](DESIGN.md) |
| Local Development Guide | [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md) |

## Scope at a Glance

- **In scope (v1)**: macOS only; local video/audio files and folders; multi-instance libmpv playback; grid layouts, templates, Free Tiles and Mosaic; four-tier adaptive overlays; frame-accurate loops and stepping; full audio/subtitle/picture parameters; multi-video sync; bookmarks and snapshots; native menus, keymaps, Now Playing and media keys; `.gpls` compatibility; signed/notarized `.dmg` distribution.
- **Explicitly deferred**: streaming URL resolution (`yt-dlp`, `streamlink`, stream proxy), cookies, SponsorBlock, Windows/Linux ports, libVLC engine, HDR passthrough, and Mac App Store sandboxing. Architectural seams (`MediaSource` struct, `TimeAhead` timers, generic seek marks) keep future additions cheap.

## Tech Stack & Rendering Architecture

- **UI**: TypeScript/TSX in Native Shell's native runtime (AppKit views on macOS), styled with semantic theme tokens and an app-owned `src/ui/` layer.
- **Playback & platform core**: Rust `nshm` module in `ext/player-core` imported by TSX (`player-core`), owning libmpv handles and playback state so TSX hot reload never interrupts playback.
- **Video rendering**: libmpv frames into `gpuView` (`wgpu`) surfaces — NSH's built-in `<Video>` (AVPlayer) is intentionally not used because it cannot provide GridPlayer's format, subtitle, loop, and synchronization features. Software frame transport is the guaranteed baseline; VideoToolbox hardware path is researched in Phase 0 and landed in Phase 2.8 with automatic fallback.
- **libmpv loading**: dynamically loaded via `libloading` at runtime — Homebrew's `libmpv.2.dylib` during development, MPVKit's single-file dylib bundled inside `NativePlayer.app/Contents/Frameworks/` for distribution.

## Roadmap Milestones

1. **Phase 0 · Rendering & Playback Core Spike** ([Milestone 1](https://github.com/Wade11s/native-player/milestone/1)) — mixed-mode scaffolding, libmpv loader/FFI, `gpuView` bridge benchmark, overlay/menu/gesture verification, native panels & VideoToolbox research.
2. **Phase 1 · Local Multi-Video MVP** ([Milestone 2](https://github.com/Wade11s/native-player/milestone/2)) — playback state engine, `.gpls` codec & parity tests, local folders/lists, grid layout & drag-and-drop, geometry parity, adaptive overlay, menus/keymaps, macOS window/power/cursor, settings persistence.
3. **Phase 2 · Precision, Parameters & macOS Experience** ([Milestone 3](https://github.com/Wade11s/native-player/milestone/3)) — exact seek / frame step / `TimeAhead` loops, parameters tabs, sync & offsets, bookmarks/chapters/marks, snapshots, Now Playing, hardware decoding path, legacy settings import.
4. **Phase 3 · Advanced Layouts, Polish & Release** ([Milestone 4](https://github.com/Wade11s/native-player/milestone/4)) — Free Tiles/Mosaic parity, templates & grid editing, shortcut/gesture editors, i18n, bookmark/list tools, Checkup & logs, MPVKit notarized DMG, release CI & updates.

## Development Quick Start

Requires macOS 14+, the pinned `nsh` **0.10.1** CLI and a Rust stable toolchain (see [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md) for the full loop):

```sh
nsh check   # type checks TSX against the declarations generated from Rust
nsh build   # bundle; treat every warning as a finding
nsh test    # cargo test + headless TSX tests
nsh run     # open the AppKit app interactively
```

The first build compiles NSH's hosts and takes minutes; later runs are cached.

## License & Attribution

Licensed under **GPL-3.0-or-later** (see [`LICENSE`](LICENSE)).

`NativePlayer` derives design semantics, file-format compatibility, and ported algorithms from [GridPlayer](https://github.com/vzhd1701/gridplayer) by **vzhd1701** and its contributors (GPL-3.0-or-later). Community translations from GridPlayer's Crowdin project are credited in the app and in `docs/i18n.md` (Phase 3.4). NativePlayer is an independent project and is not an official release of GridPlayer.
