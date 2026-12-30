// The non-modal update banner (P3.8, issue #32).
//
// An automatic check that finds a newer version shows this subtle notice
// instead of a dialog: it must never cover the videos or steal focus. "View
// Update" opens the details dialog; "Skip This Version" persists the skip for
// that version (the manual check still offers it); "Dismiss" hides the banner
// without writing anything.

import { Text, View } from "nsh";
import { Button } from "../../ui";
import type { AvailableUpdate } from "./types";

/** The banner's props. */
export interface UpdateAvailableBannerProps {
  update: AvailableUpdate;
  /** The app name in the notice ("NativePlayer 0.2.0 is available"). */
  appName: string;
  onView: () => void;
  onSkip: () => void;
  onDismiss: () => void;
  translate?: (text: string) => string;
}

/** The automatic check's one-line notice. */
export function UpdateAvailableBanner(props: UpdateAvailableBannerProps) {
  const t = (text: string): string => (props.translate ? props.translate(text) : text);
  return (
    <View
      testID="update-banner"
      role="status"
      class="flex-row items-center gap-3 rounded-(--radius) border border-border bg-card px-3 py-2 shadow-sm"
    >
      <Text class="flex-1 text-sm text-foreground">
        {`${props.appName} ${props.update.version} ${t("is available")}`}
      </Text>
      <Button testID="update-view" variant="primary" size="sm" onPress={props.onView}>
        <Text>{t("View Update")}</Text>
      </Button>
      <Button testID="update-skip" variant="ghost" size="sm" onPress={props.onSkip}>
        <Text>{t("Skip This Version")}</Text>
      </Button>
      <Button testID="update-dismiss" variant="ghost" size="sm" onPress={props.onDismiss}>
        <Text>{t("Dismiss")}</Text>
      </Button>
    </View>
  );
}
