// The update feature's wire types and settings keys (P3.8, issue #32).
//
// Wire shapes mirror `player-core`'s `Updates` nshm JSON exactly
// (`ext/player-core/src/updates/bridge.rs`): settings/timestamps in
// snake_case, the policy's outcomes as the Rust module serializes them.
// Nothing here decides anything: which version is newer, when a check is due,
// whether a skipped version is offered and what a click does are all Rust's,
// so the banner, the dialog and the oracle cannot disagree.

/** The three automatic-check intervals (upstream's `UpdateInterval`). */
export type UpdateInterval = "daily" | "weekly" | "monthly";

/** Every interval, in the order the settings control lists them. */
export const UPDATE_INTERVALS: UpdateInterval[] = ["daily", "weekly", "monthly"];

/** The settings control's labels for the intervals. */
export const UPDATE_INTERVAL_LABELS: Record<UpdateInterval, string> = {
  daily: "Daily",
  weekly: "Weekly",
  monthly: "Monthly",
};

/** `nsh.json`'s version, when the shell does not pass one. */
export const FALLBACK_CURRENT_VERSION = "0.1.0";

/** The five persisted keys (upstream GridPlayer's own paths). */
export const UPDATE_SETTING_KEYS = {
  /** `player/update_check`: automatic checks on. */
  check: "player/update_check",
  /** `player/update_check_dev`: include dev builds. */
  checkDev: "player/update_check_dev",
  /** `player/update_check_interval`: `daily` | `weekly` | `monthly`. */
  interval: "player/update_check_interval",
  /** `player/update_last_check`: Unix seconds. */
  lastCheck: "player/update_last_check",
  /** `player/update_skipped`: the version the user skipped. */
  skipped: "player/update_skipped",
} as const;

/** The typed settings snapshot the policy reads. */
export interface UpdateSettings {
  /** `player/update_check`. */
  check: boolean;
  /** `player/update_check_dev`. */
  check_dev: boolean;
  /** `player/update_check_interval`. */
  interval: UpdateInterval;
  /** `player/update_last_check`, Unix seconds. */
  last_check: number;
  /** `player/update_skipped`. */
  skipped: string;
}

/** The upstream defaults: off, weekly, never checked, nothing skipped. */
export const UPDATE_SETTINGS_DEFAULTS: UpdateSettings = {
  check: false,
  check_dev: false,
  interval: "weekly",
  last_check: 0,
  skipped: "",
};

/** A release the check found (`x.y.z` or `x.y.z.dev.<hex>`). */
export interface ReleaseNotice {
  version: string;
  is_dev: boolean;
  url: string;
}

/** What a check fetched, as the Rust `FetchAnswer` serializes. */
export type FetchAnswer =
  | { kind: "release"; release: ReleaseNotice }
  | { kind: "none" }
  | { kind: "error"; error: string };

/** The button pressed in an offer. */
export type OfferChoice = "download" | "skip" | "later" | "close";

/** One structured log line (`Updates`'s `UpdateEvent`). */
export type UpdateEvent =
  | { kind: "log_info"; message: string }
  | { kind: "log_debug"; message: string }
  | { kind: "log_failure"; label: string; error: string };

/** The offer, as the Rust policy words it. */
export interface NoticeDialog {
  title: string;
  text: string;
  informative: string;
  buttons: string[];
  default_label: string;
}

/** A one-line notice (up to date, or a failure). */
export interface StaticNotice {
  kind: string;
  title: string;
  text: string;
  info: string;
}

/** What a clicked offer button does. */
export interface ClickOutcome {
  open_url: string | null;
  skipped_write: string | null;
}

/** One scheduled check. */
export interface CheckRun {
  what: string;
  include_dev: boolean;
}

/** The automatic check's result. */
export interface AutoOutcome {
  events: UpdateEvent[];
  last_check_write: number | null;
  dialog: NoticeDialog | null;
  offered_version: string | null;
  release_url: string | null;
}

/** The manual check's result. */
export interface ManualOutcome {
  dialog: NoticeDialog | null;
  static_notice: StaticNotice | null;
  offered_version: string | null;
  release_url: string | null;
}

/** A validated `latest.json` (the five required fields plus the optional notes). */
export interface ManifestData {
  version: string;
  tag: string;
  notes_url: string;
  notes?: string;
  macos_arm64: {
    url: string;
    sha256: string;
  };
}

/** `Updates.parseManifest`'s answer. */
export interface ParsedManifest {
  manifest: ManifestData;
  is_prerelease: boolean;
}

/** One update the UI can offer. */
export interface AvailableUpdate {
  version: string;
  /** The GitHub release page "Open Download Page" opens in the browser. */
  releaseUrl: string;
  /** The release notes excerpt from the manifest, `""` when absent. */
  notes: string;
}

/** Which dialog the UI has open. */
export type UpdateDialogState = "closed" | "checking" | "up_to_date" | "available" | "failed";

/** What the manual check last found. */
export type ManualCheckState = "idle" | "checking" | "up_to_date" | "available" | "failed";

/** Everything the components draw. */
export interface UpdateViewState {
  /** The persisted settings in effect. */
  settings: UpdateSettings;
  /** Whether a check is running (the button and menu item are disabled). */
  checking: boolean;
  /** The manual check's state. */
  manual: ManualCheckState;
  /** The polite one-line message ("You have the latest version", …). */
  message: string;
  /** The sanitized reason under a failure, `""` otherwise. */
  reason: string;
  /** The non-modal banner for an automatic check, `null` when none. */
  banner: AvailableUpdate | null;
  /** The dialog's state. */
  dialog: UpdateDialogState;
  /** The update the dialog offers (also the one "Skip This Version" hides). */
  dialogUpdate: AvailableUpdate | null;
  /** The policy's "You have X." line under the offer. */
  dialogInformative: string;
}

/** The startup delay before the first automatic check, in milliseconds.
 * Exported for the tests and the ADR; `Updates.delayMs()` is the authority. */
export const AUTO_CHECK_START_DELAY_MS = 5_000;

/** The manifest the release workflow publishes. */
export const DEFAULT_MANIFEST_URL =
  "https://github.com/Wade11s/native-player/releases/latest/download/latest.json";

/** The manifest fetch's timeout (issue #32: 15 s with an `AbortController`). */
export const UPDATE_FETCH_TIMEOUT_MS = 15_000;

/** A sanitized failure reason: one line, at most 300 characters, never a
 * stack trace and never a URL with credentials. */
export function sanitizeReason(reason: unknown): string {
  const text = reason instanceof Error ? reason.message : String(reason ?? "");
  const single = text.replace(/\s+/g, " ").trim();
  if (single.length <= 300) {
    return single;
  }
  return `${single.slice(0, 297)}...`;
}

/** The notes excerpt shown in the dialog, cut on a character boundary. */
export function notesExcerpt(notes: string, limit = 4_000): string {
  if (notes.length <= limit) {
    return notes;
  }
  return `${notes.slice(0, limit)}…`;
}
