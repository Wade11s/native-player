# Changelog

All notable changes to NativePlayer are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html): a prerelease tag
(`v0.2.0-rc.1`) is published as a GitHub prerelease and never replaces the
stable `latest.json` the in-app update check reads.

## [Unreleased]

## [0.1.0] - 2025-12-26

The first local-playback release: a macOS multi-video grid player for local
video and audio files and folders.

### Added

- Multi-video grid playback of local files and folders, with the grid layout
  engine, drag-to-resize, single/auto grid modes, per-cell lists and
  local folder intake.
- libmpv loaded at runtime (never linked), one session per cell, software
  rendering into the GPU grid view with the exact frame format the renderer
  negotiates.
- GridPlayer `.gpls` playlist compatibility: the JSON v1 envelope, the legacy
  `#GRIDPLAYER` format, enum spellings, defaults and `video_defaults`
  precedence, and lossless round trips of unknown fields.
- Playback control: play/pause/stop, seek steps by keyboard and menu, frame
  stepping, A-B loops, end-of-file actions, playback rate and volume.
- Hardware decoding (VideoToolbox) with a software fallback, the 4K copy-back
  budget and a non-blocking notice when a request cannot be honored.
- Audio and subtitle parameters (track selection, external subtitle files,
  audio filters and equalizer presets) and the View & Playback parameters
  (aspect, crop, zoom, deinterlace, rotation/flip).
- Settings persisted as upstream GridPlayer's own key paths with atomic
  writes, corrupt-file recovery, the three-tier playlist precedence, recent
  lists and the `.gpls` document session.
- The cell overlay (auto-hiding controls, buffering indicator, marks) and the
  action registry with its menus, keyboard shortcuts and predicate trees.
- Window behaviors: titles, display-sleep assertion, cursor auto-hide and
  pausing while hidden.
- macOS packaging: pinned MPVKit libmpv fetch with SHA-256 verification, a
  dependency audit, inside-out signing, Developer ID notarization support and
  a UDZO DMG (`NativePlayer-<version>-<arch>.dmg`).
- Update check: an opt-in automatic check of the signed release manifest
  (`latest.json`) with a non-modal banner, a manual "Check for Updates…"
  dialog, "Skip This Version" persistence and a browser hand-off to the
  GitHub release page. The app never downloads or replaces its own binary.
