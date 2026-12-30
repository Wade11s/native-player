// The update details dialog (P3.8, issue #32).
//
// It renders whatever the controller's state says: the manual check in
// progress, up to date, an available update with its notes excerpt, or the
// polite failure. It is the app's themed `Dialog` (`../../ui`), never a native
// `NSAlert`, so its buttons, focus ring and reduced-motion behaviour are the
// same as every other dialog.
//
// The offer's three actions are exactly the issue's: "Open Download Page"
// (browser hand-off to the GitHub release page, through the injected
// `OpenUrlPort`), "Later" (close, write nothing), and "Skip This Version"
// (persist the skip, hide the banner; the manual check still offers it).

import { Text, View } from "nsh";
import { Button, Dialog } from "../../ui";
import type { UpdateViewState } from "./types";
import { notesExcerpt } from "./types";

/** The dialog's props. */
export interface UpdateNoticeDialogProps {
  state: UpdateViewState;
  onOpenChange: (open: boolean) => void;
  onOpenDownloadPage: () => void;
  onLater: () => void;
  onSkip: () => void;
  translate?: (text: string) => string;
}

/** The dialog's title for a state. */
export function updateDialogTitle(
  state: UpdateViewState,
  translate: (text: string) => string = (text) => text,
): string {
  switch (state.dialog) {
    case "checking":
      return translate("Checking for updates...");
    case "up_to_date":
      return translate("You have the latest version");
    case "available":
      return state.dialogUpdate === null
        ? translate("Update available")
        : `${state.dialogUpdate.version} ${translate("is available")}`;
    case "failed":
      return translate("Couldn't check for updates");
    default:
      return "";
  }
}

/** The update details dialog. */
export function UpdateNoticeDialog(props: UpdateNoticeDialogProps) {
  const t = (text: string): string => (props.translate ? props.translate(text) : text);
  const state = () => props.state;
  const update = () => state().dialogUpdate;
  const open = () => state().dialog !== "closed";

  const footer = () => {
    if (state().dialog === "available") {
      return (
        <>
          <Button testID="update-later" variant="ghost" onPress={props.onLater}>
            <Text>{t("Later")}</Text>
          </Button>
          <Button testID="update-dialog-skip" variant="outline" onPress={props.onSkip}>
            <Text>{t("Skip This Version")}</Text>
          </Button>
          <Button testID="update-open-page" variant="primary" onPress={props.onOpenDownloadPage}>
            <Text>{t("Open Download Page")}</Text>
          </Button>
        </>
      );
    }
    return (
      <Button testID="update-close" variant="outline" onPress={props.onLater}>
        <Text>{t("Close")}</Text>
      </Button>
    );
  };

  return (
    <Dialog
      open={open()}
      onOpenChange={(next) => props.onOpenChange(next)}
      title={updateDialogTitle(state(), t)}
      testID="update-dialog"
      footer={footer()}
    >
      <View class="gap-2">
        <If when={state().dialog === "checking"}>
          <Text testID="update-checking" class="text-sm text-muted-foreground">
            {t("Checking for updates...")}
          </Text>
        </If>

        <If when={state().dialog === "up_to_date"}>
          <Text testID="update-message" class="text-sm text-muted-foreground">
            {t(state().message)}
          </Text>
        </If>

        <If when={state().dialog === "available" && update() !== null}>
          <Text testID="update-offer" class="text-sm text-foreground">
            {state().message}
          </Text>
          <Text testID="update-informative" class="text-xs text-muted-foreground">
            {state().dialogInformative}
          </Text>
          <If when={(update()?.notes ?? "") !== ""}>
            <Text testID="update-notes" class="text-xs text-muted-foreground">
              {notesExcerpt(update()?.notes ?? "")}
            </Text>
          </If>
        </If>

        <If when={state().dialog === "failed"}>
          <Text testID="update-message" class="text-sm text-foreground">
            {t(state().message)}
          </Text>
          <If when={state().reason !== ""}>
            <Text testID="update-reason" class="text-xs text-muted-foreground">
              {state().reason}
            </Text>
          </If>
        </If>
      </View>
    </Dialog>
  );
}
