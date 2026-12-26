// The Update Controller (P3.8, issue #32): the one owner of the check state,
// the banner, the dialog and the persisted settings.
//
// Every decision comes from `player-core`'s `Updates` nshm (`bridge`): the due
// gate, the automatic outcome (log lines, `last_check` write, offer), the
// manual outcome, and the click model. This file performs the effects:
//
// * read settings through [`UpdateSettingsPort`] (the `SettingsStore` in the
//   shell), write the one value the policy asked for;
// * fetch the manifest through [`ManifestFetcher`] (a 15 s `AbortController`
//   fetch in production, a fake in tests);
// * show an offer as a **non-modal banner** for an automatic check and as a
//   themed dialog for a manual one — an automatic newer version never opens a
//   modal over the videos;
// * open the release page through [`OpenUrlPort`] and nothing else.
//
// Three failure modes this controller is shaped around:
//
// 1. **Stale responses.** Two manual checks (a double click, or a check while
//    the first is in flight) increment a generation; a response whose
//    generation is not the current one is dropped, so a slow older answer can
//    never overwrite a newer one. An automatic response is dropped when the
//    user switched automatic checks off while it was in flight.
// 2. **Silent automatic failures.** A network or timeout failure of the
//    automatic check goes to the injected logger only: no banner, no dialog,
//    and no `last_check` write, so the next start retries. The manual check
//    shows the same failure politely.
// 3. **Leaks.** Every timer is the scheduler's and is cleared by
//    [`UpdateController.stopAutoChecks`]/[`UpdateController.dispose`]; a
//    disposed controller drops late results and schedules nothing.

import { type Accessor, signal } from "nsh";

import type { UpdateBridge } from "./bridge";
import type { ManifestFetcher } from "./fetcher";
import type { OpenUrlPort } from "./openUrlPort";
import { readUpdateSettings, writeUpdateSettings, type UpdateSettingsPort } from "./settingsPort";
import {
  AUTO_CHECK_START_DELAY_MS,
  type AvailableUpdate,
  type FetchAnswer,
  type ManifestData,
  type UpdateEvent,
  type UpdateInterval,
  type UpdateSettings,
  type UpdateViewState,
  sanitizeReason,
} from "./types";

/** A timer source, injected so a test never waits 5 s (or a week). */
export interface UpdateScheduler {
  setTimeout(handler: () => void, timeoutMs: number): number;
  clearTimeout(id: number): void;
}

/** The real scheduler (NSH's global `setTimeout`/`clearTimeout`). */
export const DEFAULT_UPDATE_SCHEDULER: UpdateScheduler = {
  setTimeout: (handler, timeoutMs) => setTimeout(handler, timeoutMs),
  clearTimeout: (id) => clearTimeout(id),
};

/** What the shell gives the controller. */
export interface UpdateControllerDeps {
  bridge: UpdateBridge;
  settings: UpdateSettingsPort;
  fetcher: ManifestFetcher;
  openUrl: OpenUrlPort;
  /** The running app's version (`nsh.json` `"version"`). */
  currentVersion: string;
  /** The app name in dialog titles (default `NativePlayer`). */
  appName?: string;
  /** The brand in the offer text (default `NativePlayer`). */
  brandName?: string;
  /** The clock, Unix seconds (a fake in tests). */
  now?: () => number;
  /** Where the policy's structured log lines go. */
  logger?: (event: UpdateEvent) => void;
}

/** The controller's surface for components, menus and tests. */
export interface UpdateController {
  /** What the components draw. */
  state: Accessor<UpdateViewState>;
  /** The manual "Check for Updates…" action; ignores the toggle, interval and
   * skipped version. */
  checkNowManual(): Promise<void>;
  /** The automatic check, if it is enabled and due; resolves whether a fetch
   * was made. */
  autoCheckIfDue(): Promise<boolean>;
  /** Persist "Skip This Version" for the offered version and hide it. */
  skipThisVersion(): Promise<void>;
  /** Open the offered release page in the browser and close the dialog. */
  openDownloadPage(): Promise<void>;
  /** Close the dialog without writing anything. */
  later(): void;
  /** Open the dialog for the banner's update (its "View Update" button). */
  viewUpdate(): void;
  /** Hide the banner without skipping the version. */
  dismissBanner(): void;
  /** Turn automatic checks on or off (persists and stops the timer when off). */
  setAutoCheck(enabled: boolean): void;
  /** Change the interval (persists it). */
  setInterval(interval: UpdateInterval): void;
  /** Schedule the first automatic check after the startup delay and repeat it
   * per interval; idempotent. */
  startAutoChecks(scheduler?: UpdateScheduler): void;
  /** Clear the scheduled check. */
  stopAutoChecks(): void;
  /** Drop pending work and stop the timer; the controller is inert after. */
  dispose(): void;
}

/** The state before anything is checked. */
export function initialUpdateState(settings: UpdateSettings): UpdateViewState {
  return {
    settings,
    checking: false,
    manual: "idle",
    message: "",
    reason: "",
    banner: null,
    dialog: "closed",
    dialogUpdate: null,
    dialogInformative: "",
  };
}

/** Create a controller. */
export function createUpdateController(deps: UpdateControllerDeps): UpdateController {
  const appName = deps.appName ?? "NativePlayer";
  const brandName = deps.brandName ?? "NativePlayer";
  const now = deps.now ?? (() => Math.floor(Date.now() / 1000));
  const logger = deps.logger ?? (() => {});

  const state = signal<UpdateViewState>(initialUpdateState(readUpdateSettings(deps.settings)));

  let manualGeneration = 0;
  let autoInFlight = false;
  let disposed = false;
  let autoTimer: number | undefined;
  let scheduler: UpdateScheduler = DEFAULT_UPDATE_SCHEDULER;

  const currentSettings = (): UpdateSettings => readUpdateSettings(deps.settings);

  const update = (patch: Partial<UpdateViewState>): void => {
    state.set({ ...state(), ...patch });
  };

  const closeDialog = (): void => {
    update({ dialog: "closed", dialogUpdate: null });
  };

  const logEvents = (events: UpdateEvent[]): void => {
    for (const event of events) {
      logger(event);
    }
  };

  /** The `FetchAnswer` for a manifest: a release when it is offerable, none
   * when it is not newer (or is a prerelease without the dev opt-in). */
  const answerFor = (
    raw: unknown,
    includeDev: boolean,
  ): { answer: FetchAnswer; data: ManifestData } => {
    const parsed = deps.bridge.parseManifest(JSON.stringify(raw));
    if (!deps.bridge.offerable(parsed.manifest, deps.currentVersion, includeDev)) {
      return { answer: { kind: "none" }, data: parsed.manifest };
    }
    return {
      answer: {
        kind: "release",
        release: {
          version: parsed.manifest.version,
          is_dev: parsed.is_prerelease,
          url: parsed.manifest.notes_url,
        },
      },
      data: parsed.manifest,
    };
  };

  const available = (
    data: ManifestData | null,
    outcomeUrl: string | null,
    version: string | null,
  ): AvailableUpdate => ({
    version: version ?? data?.version ?? "",
    releaseUrl: outcomeUrl ?? data?.notes_url ?? "",
    notes: data?.notes ?? "",
  });

  const checkNowManual = async (): Promise<void> => {
    if (disposed) {
      return;
    }
    const generation = ++manualGeneration;
    update({
      checking: true,
      manual: "checking",
      message: "",
      reason: "",
      dialog: "checking",
      dialogUpdate: null,
      dialogInformative: "",
    });

    const settings = currentSettings();
    let answer: FetchAnswer;
    let data: ManifestData | null = null;
    try {
      // The manual check's dev flag is the policy's (`check && check_dev`).
      const run = deps.bridge.manualPlan(settings);
      const raw = await deps.fetcher.fetchManifest();
      if (disposed || generation !== manualGeneration) {
        return;
      }
      const result = answerFor(raw, run.include_dev);
      answer = result.answer;
      data = result.data;
    } catch (error) {
      if (disposed || generation !== manualGeneration) {
        return;
      }
      answer = { kind: "error", error: sanitizeReason(error) };
    }
    if (disposed || generation !== manualGeneration) {
      return;
    }

    let outcome;
    try {
      outcome = deps.bridge.manualOutcome(deps.currentVersion, appName, brandName, answer);
    } catch (error) {
      update({
        checking: false,
        manual: "failed",
        dialog: "failed",
        message: "Couldn't check for updates",
        reason: sanitizeReason(error),
        dialogUpdate: null,
        dialogInformative: "",
      });
      return;
    }

    if (outcome.dialog !== null) {
      const offered = available(data, outcome.release_url, outcome.offered_version);
      update({
        checking: false,
        manual: "available",
        dialog: "available",
        dialogUpdate: offered,
        dialogInformative: outcome.dialog.informative,
        message: outcome.dialog.text,
        reason: "",
      });
      return;
    }
    const notice = outcome.static_notice;
    if (notice !== null && notice.kind === "warning") {
      update({
        checking: false,
        manual: "failed",
        dialog: "failed",
        message: notice.text,
        reason: sanitizeReason(notice.info),
        dialogUpdate: null,
        dialogInformative: "",
      });
      return;
    }
    update({
      checking: false,
      manual: "up_to_date",
      dialog: "up_to_date",
      message: notice?.text ?? "You have the latest version",
      reason: "",
      dialogUpdate: null,
      dialogInformative: "",
    });
  };

  const autoCheckIfDue = async (): Promise<boolean> => {
    if (disposed || autoInFlight) {
      return false;
    }
    const settings = currentSettings();
    let run;
    try {
      run = deps.bridge.autoPlan(settings, now());
    } catch (error) {
      logger({ kind: "log_failure", label: "Update check failed", error: sanitizeReason(error) });
      return false;
    }
    if (run === null) {
      return false;
    }

    autoInFlight = true;
    let answer: FetchAnswer;
    let data: ManifestData | null = null;
    try {
      const raw = await deps.fetcher.fetchManifest();
      const result = answerFor(raw, run.include_dev);
      answer = result.answer;
      data = result.data;
    } catch (error) {
      answer = { kind: "error", error: sanitizeReason(error) };
    } finally {
      autoInFlight = false;
    }
    if (disposed) {
      return true;
    }

    const latest = currentSettings();
    if (!latest.check) {
      // The user turned automatic checks off while this was in flight: the
      // answer is stale, so it is dropped without a banner or a write.
      return true;
    }

    let outcome;
    try {
      outcome = deps.bridge.autoOutcome(
        latest,
        deps.currentVersion,
        appName,
        brandName,
        now(),
        answer,
      );
    } catch (error) {
      logger({ kind: "log_failure", label: "Update check failed", error: sanitizeReason(error) });
      return true;
    }

    logEvents(outcome.events);
    let nextSettings = latest;
    if (outcome.last_check_write !== null) {
      nextSettings = writeUpdateSettings(deps.settings, {
        last_check: outcome.last_check_write,
      });
    }
    update({ settings: nextSettings });

    if (
      outcome.dialog !== null &&
      outcome.offered_version !== null &&
      currentSettings().skipped !== outcome.offered_version
    ) {
      // A non-modal banner: the dialog stays closed until "View Update".
      update({
        banner: available(data, outcome.release_url, outcome.offered_version),
      });
    }
    return true;
  };

  const offered = (): AvailableUpdate | null => state().dialogUpdate ?? state().banner;

  const skipThisVersion = async (): Promise<void> => {
    const target = offered();
    if (target === null) {
      return;
    }
    const settings = currentSettings();
    let click;
    try {
      click = deps.bridge.applyOfferClick("skip", target.version, target.releaseUrl, settings.skipped);
    } catch (error) {
      update({ reason: sanitizeReason(error) });
      return;
    }
    let nextSettings = settings;
    if (click.skipped_write !== null) {
      nextSettings = writeUpdateSettings(deps.settings, { skipped: click.skipped_write });
    }
    update({
      settings: nextSettings,
      banner: null,
      dialog: state().dialog === "available" ? "closed" : state().dialog,
      dialogUpdate: null,
      dialogInformative: "",
      manual: state().manual === "available" ? "idle" : state().manual,
      message: "",
    });
  };

  const openDownloadPage = async (): Promise<void> => {
    const target = offered();
    if (target === null) {
      return;
    }
    let click;
    try {
      click = deps.bridge.applyOfferClick(
        "download",
        target.version,
        target.releaseUrl,
        currentSettings().skipped,
      );
    } catch (error) {
      update({ reason: sanitizeReason(error) });
      return;
    }
    if (click.open_url !== null) {
      try {
        await deps.openUrl.open(click.open_url);
      } catch (error) {
        update({ reason: sanitizeReason(error) });
      }
    }
    if (state().dialog === "available") {
      closeDialog();
    }
    update({ banner: null, manual: state().manual === "available" ? "idle" : state().manual });
  };

  const later = (): void => {
    update({
      dialog: "closed",
      dialogUpdate: null,
      dialogInformative: "",
      manual: state().manual === "available" ? "idle" : state().manual,
      message: "",
    });
  };

  const viewUpdate = (): void => {
    const banner = state().banner;
    if (banner === null) {
      return;
    }
    update({ dialog: "available", dialogUpdate: banner });
  };

  const dismissBanner = (): void => {
    update({ banner: null });
  };

  const stopAutoChecks = (): void => {
    if (autoTimer !== undefined) {
      scheduler.clearTimeout(autoTimer);
      autoTimer = undefined;
    }
  };

  const scheduleNext = (delayMs: number): void => {
    stopAutoChecks();
    if (disposed || !currentSettings().check) {
      return;
    }
    autoTimer = scheduler.setTimeout(() => {
      autoTimer = undefined;
      void autoCheckIfDue().then(() => {
        if (disposed || !currentSettings().check) {
          return;
        }
        let intervalMs = AUTO_CHECK_START_DELAY_MS;
        try {
          intervalMs = deps.bridge.intervalMs(currentSettings().interval);
        } catch {
          intervalMs = AUTO_CHECK_START_DELAY_MS;
        }
        scheduleNext(intervalMs);
      });
    }, delayMs);
  };

  const startAutoChecks = (nextScheduler?: UpdateScheduler): void => {
    if (disposed) {
      return;
    }
    if (nextScheduler !== undefined) {
      scheduler = nextScheduler;
    }
    const delay = (() => {
      try {
        return deps.bridge.delayMs();
      } catch {
        return AUTO_CHECK_START_DELAY_MS;
      }
    })();
    scheduleNext(delay);
  };

  const setAutoCheck = (enabled: boolean): void => {
    if (disposed) {
      return;
    }
    const settings = writeUpdateSettings(deps.settings, { check: enabled });
    update({ settings });
    if (enabled) {
      startAutoChecks();
    } else {
      stopAutoChecks();
    }
  };

  const setInterval = (interval: UpdateInterval): void => {
    if (disposed) {
      return;
    }
    const settings = writeUpdateSettings(deps.settings, { interval });
    update({ settings });
  };

  const dispose = (): void => {
    if (disposed) {
      return;
    }
    disposed = true;
    stopAutoChecks();
    manualGeneration += 1;
    autoInFlight = false;
  };

  return {
    state,
    checkNowManual,
    autoCheckIfDue,
    skipThisVersion,
    openDownloadPage,
    later,
    viewUpdate,
    dismissBanner,
    setAutoCheck,
    setInterval,
    startAutoChecks,
    stopAutoChecks,
    dispose,
  };
}

/** Mount the automatic lifecycle for a controller: the startup delay, then
 * one check per interval while automatic checks stay on. Returns the stop
 * function (the same one `dispose` uses). */
export function startAutomaticUpdateChecks(
  controller: UpdateController,
  scheduler: UpdateScheduler = DEFAULT_UPDATE_SCHEDULER,
): () => void {
  controller.startAutoChecks(scheduler);
  return () => controller.stopAutoChecks();
}
