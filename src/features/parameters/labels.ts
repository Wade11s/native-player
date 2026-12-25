// The Parameters panel's English strings (P2.2, issue #17).
//
// They live here rather than in `locales/` on purpose: that directory is owned
// by the shell's localization work on another branch, and this feature must
// not collide with it. The shell's translation pass can move these keys later;
// until then the tabs read as English, which SPEC §9.8's English-only UI
// baseline allows.

/** Every visible string of the Audio and Subtitles tabs. */
export const PARAMETERS_LABELS = {
  title: "Video Parameters",
  scope: "Apply to:",
  scopeCell: "This cell",
  scopeAll: "All open cells",
  copyAudio: "Copy Audio Parameters",
  copySubtitles: "Copy Subtitle Parameters",
  paste: "Paste Parameters",
  copiedAudio: "Audio parameters copied",
  copiedSubtitles: "Subtitle parameters copied",
  pasted: "Parameters pasted",
  nothingCopied: "Copy Audio or Subtitle parameters first",
  tabs: {
    playback: "Playback",
    audio: "Audio",
    subtitles: "Subtitles",
    view: "View",
  },
  placeholders: {
    playback: "Playback parameters arrive in P2.3.",
    view: "View parameters arrive in P2.3.",
  },
  audio: {
    track: "Track",
    trackOff: "Off",
    trackDefault: "Default",
    trackPreferred: "Preferred",
    cycle: "Cycle Audio Track",
    addFile: "Add Audio File…",
    removeFile: "Remove",
    noExternal: "No external audio files",
    delay: "Audio Delay",
    reset: "Reset",
    volume: "Volume",
    volumeMax: "Volume Limit",
    mute: "Mute",
    effects: "Effects",
    equalizer: "Equalizer",
    equalizerOff: "Equalizer Off",
    preamp: "Preamp",
    levelling: "Volume Levelling",
    nightMode: "Night Mode",
    channelMode: "Channel Mode",
    resetEffects: "Reset Effects",
    band: "Band",
    degraded: "Headphone room effect unavailable: playing the plain stereo mix.",
    unavailable: "Unavailable on this libmpv",
    /** `AudioChannelMode`'s eight values, as VLC (and upstream) names them
     * (`params/settings_fields/choices.py` `audio_modes`). */
    channelModes: {
      unset: "Original",
      stereo: "Stereo",
      rstereo: "Reverse Stereo",
      left: "Left",
      right: "Right",
      dolbys: "Dolby Surround",
      headphones: "Headphones",
      mono: "Mono",
    },
  },
  subtitles: {
    track: "Track",
    trackOff: "Off",
    trackDefault: "Default",
    trackPreferred: "Preferred",
    cycle: "Cycle Subtitle Track",
    loadExternal: "Load External Subtitle…",
    removeFile: "Remove",
    noExternal: "No external subtitle files",
    encoding: "Subtitle Encoding",
    delay: "Subtitle Delay",
    reset: "Reset",
    style: "Style",
    size: "Text Size",
    raise: "Raise from Bottom",
    color: "Text Color",
    font: "Font",
    bold: "Bold",
    outline: "Outline",
    outlineColor: "Outline Color",
    shadow: "Shadow",
    shadowColor: "Shadow Color",
    background: "Background Box",
    backgroundColor: "Box Color",
    resetStyle: "Reset Styles",
    layout: "Subtitle Layout",
    /** `SubtitleOutline`'s four values, as upstream's `subtitle_outlines`
     * names them (the values themselves stay the file strings). */
    outlines: {
      none: "None",
      thin: "Thin",
      normal: "Normal",
      thick: "Thick",
    },
  },
  diagnostics: {
    lastCommand: "Last command",
    commands: "commands",
  },
} as const;
