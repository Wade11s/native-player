// The English copy of the sync surfaces (P2.4, issue #19).
//
// There is no `locales/` entry for this feature yet: `#15` owns the translation
// files and this issue must not touch them. Every string the Sync Offset dialog
// and the sync controls show is here, in one place, so the shell's translation
// pass has a single source to move (upstream's contexts in brackets):
//
// - `Dialog - Set sync offset` (`dialogs/sync_offset.py`);
// - `Video Status` (`widgets/video_block_sync.py`: the hold and offset notes,
//   which the *bridge* produces in English);
// - `Actions` / `Sync` / `Video Parameters` (`params/actions.py`: the offset
//   steps and the three sync switches).

/** The dialog's copy. */
export const SYNC_DIALOG = {
  /** `translate("Dialog - Set sync offset", "Set sync offset", "Header")`. */
  title: "Set sync offset",
  /** `translate("Dialog - Set sync offset", "+ = things happen later in this video")`. */
  description: "+ = things happen later in this video",
  /** The field's visible label and the input's accessibility label. */
  offsetLabel: "Offset",
  /** The typed value's help line. */
  offsetHelp: "Milliseconds; positive means the moment comes later in this file.",
  /** The typed value could not be read. */
  offsetInvalid: "Type a whole number of milliseconds.",
  /** The value was applied. */
  applied: "The offset is set; this cell moves to the same moment.",
  /** The frame comparison's two lines. */
  sharedReadout: "Shared moment",
  cellReadout: "This cell",
  /** The quick steps (`params/actions.py:1492-1552`). */
  frameBack: "-1 frame",
  frameForward: "+1 frame",
  secondBack: "-1 s",
  secondForward: "+1 s",
  tenthBack: "-0.1 s",
  tenthForward: "+0.1 s",
  /** `Offset Reset` and `Clear Sync Offsets`. */
  resetThis: "Reset",
  resetAll: "Clear sync offsets",
  /** The dialog's action. */
  close: "Close",
} as const;

/** The seek-sync selector and the three switches (`params/actions.py:2997-3045`). */
export const SYNC_CONTROLS = {
  /** `Seek Sync`'s three choices: `Disabled`, `Sync By Percent`, `Sync By Timecode`. */
  seekSyncLabel: "Seek sync",
  modeDisabled: "Disabled",
  modePercent: "Sync by percent",
  modeTimecode: "Sync by timecode",
  /** `Sync Play / Pause`, `Sync Speed`, `Sync Zoom and Position`. */
  pauseSyncLabel: "Play / pause",
  rateSyncLabel: "Speed",
  viewSyncLabel: "Zoom and position",
  /** One line under the controls. */
  hint: "Sync keeps the cells on the same moment; an offset says how much later the same moment is in a file.",
} as const;

/** A refusal's prefix, so a Toast can tell a sync failure from another. */
export const SYNC_NOTICE_PREFIX = "Sync: ";
