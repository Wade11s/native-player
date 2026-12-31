// The update UI composite (P3.8, issue #32).
//
// `UpdateCenter` is what a settings pane (or a preview) mounts: the settings
// section, the non-modal banner an automatic check raises, and the details
// dialog. It owns no state: every signal is the controller's, and the banner
// only shows while the controller's state says an automatic check found
// something, so an automatic check never opens a modal on its own.

import { View } from "nsh";
import type { UpdateController } from "./updateController";
import { UpdateAvailableBanner } from "./UpdateAvailableBanner";
import { UpdateNoticeDialog } from "./UpdateNoticeDialog";
import { UpdateSettingsSection } from "./UpdateSettingsSection";

/** The composite's props. */
export interface UpdateCenterProps {
  controller: UpdateController;
  /** The running app's version, shown in the section. */
  currentVersion: string;
  /** The app name in the banner ("NativePlayer 0.2.0 is available"). */
  appName?: string;
  translate?: (text: string) => string;
  /** When `false`, renders only the settings section (host mounts banner & dialog at root). */
  showModals?: boolean;
}

/** The settings section plus the banner and dialog it drives. */
export function UpdateCenter(props: UpdateCenterProps) {
  const appName = props.appName ?? "NativePlayer";
  const showModals = props.showModals ?? true;
  const state = () => props.controller.state();
  return (
    <View class="gap-2">
      <UpdateSettingsSection
        controller={props.controller}
        currentVersion={props.currentVersion}
        translate={props.translate}
      />
      <If when={showModals && state().banner !== null}>
        <View class="px-4">
          <UpdateAvailableBanner
            update={state().banner ?? { version: "", releaseUrl: "", notes: "" }}
            appName={appName}
            translate={props.translate}
            onView={() => props.controller.viewUpdate()}
            onSkip={() => {
              void props.controller.skipThisVersion();
            }}
            onDismiss={() => props.controller.dismissBanner()}
          />
        </View>
      </If>
      <If when={showModals}>
        <UpdateNoticeDialog
          state={state()}
          translate={props.translate}
          onOpenChange={(open) => {
            if (!open) {
              props.controller.later();
            }
          }}
          onOpenDownloadPage={() => {
            void props.controller.openDownloadPage();
          }}
          onLater={() => props.controller.later()}
          onSkip={() => {
            void props.controller.skipThisVersion();
          }}
        />
      </If>
    </View>
  );
}
