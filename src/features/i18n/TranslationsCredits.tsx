// Translator credits, the Crowdin link and the licensing note (P3.4, issue #28).
//
// The translations come from GridPlayer's Crowdin community, so the app credits
// the named translators upstream's `LANGUAGES_CONTRIB` lists and links the
// project the work happens on. The catalog texts are GPL-3.0-or-later, like the
// rest of the derived data (`docs/i18n.md`).
//
// A shell mounts this from its About/Translations item; `onOpenUrl` is injected
// so a test never opens a browser (NSH records `openUrl` calls instead).

import type { JSX } from "nsh";
import { Scroll, Text, View } from "nsh";

import { Button, Dialog } from "../../ui";
import { CROWDIN_PROJECT_URL, LOCALE_MANIFEST, UPSTREAM_REPOSITORY_URL } from "./manifest";
import { ensureI18nInitialized } from "./runtime";
import { tSource } from "./t";

/** Props of `<TranslationsCredits>`. */
export interface TranslationsCreditsProps {
  /** Open (controlled): the app owns it and keeps it in sync. */
  open: boolean;
  /** The dialog asked to open/close; the app sets its signal to it. */
  onOpenChange: (event: { open: boolean }) => void;
  /** Open a URL (the shell calls `openUrl`; tests inject a recorder). */
  onOpenUrl?: (url: string) => void;
  /** A stable id for tests. */
  testID?: string;
}

/** The translator credits and licensing note, as a dialog. */
export function TranslationsCredits(props: TranslationsCreditsProps): JSX.Element {
  ensureI18nInitialized();

  return (
    <Dialog
      open={props.open}
      onOpenChange={(open) => props.onOpenChange({ open })}
      title={tSource("Translations")}
      description={tSource("Every language here comes from GridPlayer's community work.")}
      testID={props.testID ?? "translations-credits"}
      footer={
        <Button variant="primary" onPress={() => props.onOpenChange({ open: false })}>
          <Text>{tSource("Done")}</Text>
        </Button>
      }
    >
      <View class="gap-3">
        <Text class="text-xs text-muted-foreground">
          {tSource("The catalogs are derived from GridPlayer and distributed under GPL-3.0-or-later.")}
        </Text>

        <View class="flex-row items-center gap-2">
          <Button
            size="sm"
            variant="outline"
            accessibilityLabel={tSource("Open the Crowdin project")}
            onPress={() => props.onOpenUrl?.(CROWDIN_PROJECT_URL)}
          >
            <Text>{tSource("Crowdin")}</Text>
          </Button>
          <Text testID="credits-crowdin-url" class="text-xs text-muted-foreground">
            {CROWDIN_PROJECT_URL}
          </Text>
        </View>

        <Text testID="credits-upstream-url" class="text-xs text-muted-foreground">
          {UPSTREAM_REPOSITORY_URL}
        </Text>

        <Scroll class="h-56">
          <View class="gap-2 pr-2">
            {LOCALE_MANIFEST.map((locale) => (
              <View testID={`credits-${locale.code}`} class="gap-0.5">
                <Text class="text-sm font-medium text-foreground">
                  {`${locale.nativeName} — ${locale.englishName}`}
                </Text>
                <Text class="text-xs text-muted-foreground">
                  {`${locale.checked}% ${tSource("checked")} · ${locale.ai}% ${tSource("AI translated")}`}
                </Text>
                <Text class="text-xs text-muted-foreground">
                  {locale.authors.length === 0
                    ? tSource("No translators credited")
                    : locale.authors.map((author) => author.name).join(", ")}
                </Text>
              </View>
            ))}
          </View>
        </Scroll>
      </View>
    </Dialog>
  );
}
