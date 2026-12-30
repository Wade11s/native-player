import { Text, View } from "nsh";

import { Button, Dialog } from "../../ui";

export interface AboutDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  appVersion: string;
  coreVersion: string;
  nshVersion: string;
  onOpenCredits: () => void;
  translate?: (text: string) => string;
}

/** Application About dialog showing version, runtime metadata, and license attribution. */
export function AboutDialog(props: AboutDialogProps) {
  const t = (text: string): string => (props.translate ? props.translate(text) : text);
  return (
    <Dialog
      open={props.open}
      onOpenChange={props.onOpenChange}
      title={t("About NativePlayer")}
      testID="about-dialog"
      footer={
        <>
          <Button testID="about-credits" variant="outline" onPress={props.onOpenCredits}>
            <Text>{t("Translation Credits")}</Text>
          </Button>
          <Button testID="about-close" variant="primary" onPress={() => props.onOpenChange(false)}>
            <Text>{t("Close")}</Text>
          </Button>
        </>
      }
    >
      <View class="gap-2">
        <Text class="text-sm font-medium text-foreground">
          {`NativePlayer ${props.appVersion}`}
        </Text>
        <Text class="text-xs text-muted-foreground">
          {`${t("Core")}: ${props.coreVersion} · NSH ${props.nshVersion}`}
        </Text>
        <Text class="text-xs text-muted-foreground">
          {t("Native macOS multi-video grid player for local media, compatible with GridPlayer .gpls playlists.")}
        </Text>
        <Text class="text-xs text-muted-foreground">
          {t("Licensed under GPL-3.0-or-later. Derived from GridPlayer (vzhd1701).")}
        </Text>
      </View>
    </Dialog>
  );
}
