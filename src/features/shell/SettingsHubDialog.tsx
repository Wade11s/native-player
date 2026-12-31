// The Settings Hub (issue #83, ADR 0032): the GridPlayer-style paged settings
// window the shell's single gear button opens.
//
// Upstream model (read-only reference, `.cache/gridplayer-upstream`):
//
// ```text
// gridplayer/dialogs/paged_dialog.py   build_index(search=True)  -> left index
//                                      CurrentPageStackedWidget  -> right page
//                                      bottom button row (Done)
// gridplayer/dialogs/settings.py       SettingsDialog(PagedDialog)
// gridplayer/params/settings_pages.py  page icons/titles and their sections
// ```
//
// This file owns that chrome and the page registry: the search field and the
// icon+label index on the left, the current page's icon + title + subtitle and
// its scrollable body on the right, and one primary `Done` in the footer. Only
// the ACTIVE page's body is mounted (`CurrentPageStackedWidget`'s behaviour), so
// a page's controls exist once and never collide across pages.
//
// The shell passes one `SettingsHubContext`: the controllers and the callbacks
// that open its sub-dialogs. Closing the Hub before opening `Checkup`,
// `Bookmarks`, `Bookmark Library`, `Grid Templates`, `Keyboard Shortcuts`,
// `Legacy Import` or `Translation Credits` keeps exactly ONE modal dialog on
// screen (GridPlayer's dialogs are modal in the same way).
//
// Every row that shows a value reads it inside a JSX binding (NSH components
// run once), and every string goes through `nsh/i18n`'s `t` where a catalog key
// exists.

import type { JSX } from "nsh";
import { Scroll, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";

import { Button, Dialog, Field, Icon, Slider, Switch, type IconName } from "../../ui";
import { DecodeSettingsSection, type DecodeController } from "../decoding";
import { I18nSettingsSection, tSource } from "../i18n";
import { IntakePanel } from "../intake/IntakePanel";
import { MediaSessionToggle, type MediaSessionController } from "../mediaSession";
import { SettingsSectionFields, type SettingsController } from "../settings";
import { UpdateCenter, type UpdateController } from "../updates";

import { APP_VERSION, NSH_VERSION } from "./appInfo";

/** The Hub's pages, in index order (GridPlayer `settings_pages.py`). */
export type HubPageId =
  | "general"
  | "playback"
  | "audio"
  | "decoding"
  | "overlay"
  | "mouse"
  | "grid"
  | "library"
  | "shortcuts"
  | "language"
  | "system";

interface HubPage {
  id: HubPageId;
  title: string;
  subtitle: string;
  icon: IconName;
  /** Extra search words so `volume` finds Audio and `bookmark` finds Library. */
  keywords: readonly string[];
}

/**
 * Everything the pages read and do. Built ONCE by `AppShell` (never in a JSX
 * expression), so every member is a stable closure; the signal reads inside
 * them happen where the page reads them, which is what makes a row reactive.
 */
export interface SettingsHubContext {
  /** The persisted settings store (the five shared sections). */
  settings: SettingsController;
  /** The hardware decoding policy and its open-session driver. */
  decode: DecodeController;
  /** Now Playing / media keys (the decoding page's toggle). */
  media: MediaSessionController;
  /** The update policy centre (the language page's update card). */
  update: UpdateController;
  /** `player-core`'s version, shown in the About card. */
  coreVersion: string;
  /** Whether the window is in its dark appearance. */
  dark: () => boolean;
  /** Flip the appearance (same policy as the old shell toggle). */
  toggleColorScheme: () => void;
  /** The `player/language` value the language page shows. */
  languageValue: () => string;
  /** Apply a chosen language and persist it. */
  applyLanguage: (value: string) => void;
  /** Open a URL through the shell's tracked open-URL port. */
  openUrl: (url: string) => void;
  /** Add media: the shell's own open-files intake (the Library page's card). */
  openFiles: () => void;
  /** Add a folder: the shell's own folder intake. */
  openFolder: () => void;
  /** Open a `.gpls` playlist through the shell's document session. */
  openPlaylist: () => void;
  /** The master mute state. */
  muted: () => boolean;
  /** Set the master mute state (store + engine + canvas). */
  setMuted: (value: boolean) => void;
  /** The master volume percent. */
  volume: () => number;
  /** Set the master volume percent (store + engine + canvas). */
  setVolume: (value: number) => void;
  /** Whether the active file may be moved to the Trash right now. */
  trashEnabled: () => boolean;
  /** Move the active file to the Trash (guarded again by the shell). */
  moveToTrash: () => void;
  /** Add a bookmark at the active cell's position (Hub stays open). */
  addBookmark: () => void;
  /** Close the Hub and open the Bookmarks dialog. */
  openBookmarks: () => void;
  /** Close the Hub and open the Bookmark Library dialog. */
  openBookmarkLibrary: () => void;
  /** Close the Hub and open the Grid Template Manager. */
  openTemplates: () => void;
  /** Close the Hub and open the Keymap Editor. */
  openShortcuts: () => void;
  /** Close the Hub and open Checkup. */
  openCheckup: () => void;
  /** Close the Hub and open the GridPlayer import review. */
  openLegacyImport: () => void;
  /** Close the Hub and open the translation credits. */
  openCredits: () => void;
}

export interface SettingsHubDialogProps {
  /** Open (controlled): the shell owns the signal. */
  open: boolean;
  /** The dialog asked to open/close; the shell sets its signal to it. */
  onOpenChange: (event: { open: boolean }) => void;
  /** The controllers and the sub-dialog actions. */
  context: SettingsHubContext;
}

/** The Hub's open page (module scope: the shell re-mounts nothing to switch). */
const activeHubPage = signal<HubPageId>("general");

/** The index search field's text. */
const searchQuery = signal("");

/** The pages, built from the catalogs each time it is called (after i18n). */
function pageList(): HubPage[] {
  return [
    {
      id: "general",
      title: t("settings.sectionGeneral"),
      subtitle: "Theme, language, screenshots and the idle pointer",
      icon: "settings",
      keywords: ["appearance", "theme", "dark", "light", "colour", "color", "language", "screenshot", "pointer", "keep awake", "about", "version"],
    },
    {
      id: "playback",
      title: t("settings.sectionPlayback"),
      subtitle: "Speed, volume limit, fit and what happens at the end",
      icon: "play",
      keywords: ["rate", "speed", "volume", "fit", "fill", "stretch", "end action", "loop", "muted", "defaults"],
    },
    {
      id: "audio",
      title: "Audio",
      subtitle: "Master mute and the volume of every open cell",
      icon: "volume-2",
      keywords: ["volume", "mute", "sound", "master", "audio", "loud"],
    },
    {
      id: "decoding",
      title: "Hardware Decoding",
      subtitle: "Decode mode, the GPU frame pool and the media keys",
      icon: "sliders-horizontal",
      keywords: ["hwdec", "hardware", "decode", "decoding", "software", "gpu", "media keys", "now playing", "playback"],
    },
    {
      id: "overlay",
      title: t("settings.sectionOverlay"),
      subtitle: "When a cell's controls appear and how opaque they are",
      icon: "maximize",
      keywords: ["overlay", "opacity", "delay", "timeout", "controls", "cell"],
    },
    {
      id: "mouse",
      title: t("settings.sectionMouse"),
      subtitle: "Clicks, drops and the seek step sizes",
      icon: "mouse-pointer",
      keywords: ["mouse", "gesture", "click", "drop", "seek", "drag", "hidden"],
    },
    {
      id: "grid",
      title: t("settings.sectionGrid"),
      subtitle: "Grid mode, single-mode strip and what a playlist saves",
      icon: "layout-grid",
      keywords: ["grid", "playlist", "save", "template", "templates", "rows", "columns", "window"],
    },
    {
      id: "library",
      title: "Library & Bookmarks",
      subtitle: "Intake, bookmarks and moving a file to the Trash",
      icon: "bookmark",
      keywords: ["bookmark", "bookmarks", "intake", "trash", "files", "library", "delete", "media"],
    },
    {
      id: "shortcuts",
      title: "Keyboard Shortcuts",
      subtitle: "Rebind any action to a chord of your own",
      icon: "keyboard",
      keywords: ["keyboard", "shortcut", "shortcuts", "keymap", "bind", "hotkey", "chord"],
    },
    {
      id: "language",
      title: "Language & Updates",
      subtitle: "Interface language, translator credits and update policy",
      icon: "globe",
      keywords: ["language", "locale", "translation", "translations", "update", "updates", "credits", "version"],
    },
    {
      id: "system",
      title: "Diagnostics & Import",
      subtitle: "Checkup, GridPlayer import and translation credits",
      icon: "activity",
      keywords: ["checkup", "diagnostics", "support", "import", "legacy", "gridplayer", "credits", "log"],
    },
  ];
}

/** The pages whose title or keywords contain the current query. */
function visiblePages(): HubPage[] {
  const query = searchQuery().trim().toLowerCase();
  const pages = pageList();
  if (query === "") return pages;
  return pages.filter((page) => {
    if (page.title.toLowerCase().includes(query)) return true;
    return page.keywords.some((word) => word.includes(query));
  });
}

/** The page the right pane shows (the registry entry, never a snapshot). */
function currentPage(): HubPage {
  const id = activeHubPage();
  return pageList().find((page) => page.id === id) ?? pageList()[0];
}

/**
 * Point the Hub at a page before the shell opens it (a menu item that routes
 * here, e.g. `Language & Updates…` → the `language` page).
 */
export function showHubPage(page: HubPageId): void {
  activeHubPage.set(page);
}

/** Reset the index search (the shell does it when it opens the Hub fresh). */
export function clearHubSearch(): void {
  searchQuery.set("");
}

/**
 * The one card surface every page section uses (issue #87's modern pass): a
 * 16 pt padded `bg-card` box on the 8 pt radius with 12 pt rows, so a page
 * reads as a stack of grouped rows instead of a flat form.
 */
const CARD_CLASS = "gap-3 rounded-(--radius) border border-border bg-card p-4";

/** A small card: the shared page section wrapper (the modern row surface). */
function Card(props: { title: string; note?: string; children?: JSX.Element }): JSX.Element {
  return (
    <View class={CARD_CLASS}>
      <Text role="header" class="text-sm font-semibold text-foreground">
        {props.title}
      </Text>
      <If when={props.note}>
        <Text class="text-xs text-muted-foreground">{props.note}</Text>
      </If>
      {props.children}
    </View>
  );
}

/** General: appearance, the shared general rows and the version card. */
function GeneralPage(props: { context: SettingsHubContext }): JSX.Element {
  return (
    <View class="gap-3">
      <View class={CARD_CLASS}>
        <View class="flex-row items-center justify-between gap-3">
          <View class="gap-0.5">
            <Text class="text-sm font-semibold text-foreground">Theme</Text>
            <Text testID="scheme-label" class="text-xs text-muted-foreground">
              {`Appearance: ${props.context.dark() ? "Dark" : "Light"}`}
            </Text>
          </View>
          <Button
            variant="outline"
            size="icon"
            testID="theme-toggle"
            accessibilityLabel="Toggle color scheme"
            tooltip="Toggle color scheme"
            onPress={() => props.context.toggleColorScheme()}
          >
            <Icon name={props.context.dark() ? "moon" : "sun"} size={16} testID="icon-theme-toggle" />
          </Button>
        </View>
      </View>
      <SettingsSectionFields section="general" controller={props.context.settings} scope="global" />
      <Card title="About">
        <Text testID="core-version" class="text-xs text-muted-foreground">
          {`player-core ${props.context.coreVersion}`}
        </Text>
        <Text testID="shell-version-line" class="text-xs text-muted-foreground">
          {`App ${APP_VERSION} · NSH ${NSH_VERSION}`}
        </Text>
      </Card>
    </View>
  );
}

/** Playback defaults: the shared playback rows. */
function PlaybackPage(props: { context: SettingsHubContext }): JSX.Element {
  return (
    <View class="gap-3">
      <SettingsSectionFields section="playback" controller={props.context.settings} scope="global" />
    </View>
  );
}

/** Audio: the master mute switch and the master volume slider. */
function AudioPage(props: { context: SettingsHubContext }): JSX.Element {
  return (
    <View class="gap-3">
      <View class={CARD_CLASS}>
        <View class="flex-row items-center justify-between gap-3">
          <View class="gap-0.5">
            <Text class="text-sm font-semibold text-foreground">Mute audio</Text>
            <Text class="text-xs text-muted-foreground">
              Applies to the active cell and to every new one.
            </Text>
          </View>
          <View class="flex-row items-center gap-2">
            <Switch
              checked={props.context.muted()}
              onChange={({ checked }) => props.context.setMuted(checked)}
              accessibilityLabel="Mute audio"
              testID="switch-mute"
            />
            <Text testID="mute-value" class="w-6 text-right text-xs text-muted-foreground">
              {props.context.muted() ? "On" : "Off"}
            </Text>
          </View>
        </View>
        <View class="gap-1.5 border-t border-border pt-3">
          <View class="flex-row items-center justify-between gap-3">
            <Text class="text-sm font-semibold text-foreground">Volume</Text>
            <Text testID="volume-value" class="text-xs text-muted-foreground">
              {`${props.context.volume()}%`}
            </Text>
          </View>
          <Slider
            value={props.context.volume()}
            min={0}
            max={100}
            accessibilityLabel="Volume"
            testID="slider-volume"
            onChange={({ value }) => {
              props.context.setVolume(typeof value === "number" ? value : value[1]);
            }}
          />
        </View>
      </View>
    </View>
  );
}

/** Hardware decoding: the shipped section plus the media-keys toggle. */
function DecodingPage(props: { context: SettingsHubContext }): JSX.Element {
  return (
    <View class="gap-3">
      {/* `DecodeSettingsSection` draws its own 16 pt card padding, so this
          wrapper supplies only the card surface. */}
      <View class="rounded-(--radius) border border-border bg-card">
        <DecodeSettingsSection controller={props.context.decode} translate={tSource} />
      </View>
      <Card title="Media keys">
        <MediaSessionToggle
          enabled={props.context.media.isEnabled()}
          onChange={({ checked }) => props.context.media.setEnabled(checked)}
        />
      </Card>
    </View>
  );
}

/** Overlay: the shared overlay rows. */
function OverlayPage(props: { context: SettingsHubContext }): JSX.Element {
  return (
    <View class="gap-3">
      <SettingsSectionFields section="overlay" controller={props.context.settings} scope="global" />
    </View>
  );
}

/** Mouse & gestures: the shared mouse rows. */
function MousePage(props: { context: SettingsHubContext }): JSX.Element {
  return (
    <View class="gap-3">
      <SettingsSectionFields section="mouse" controller={props.context.settings} scope="global" />
    </View>
  );
}

/** Grid & playlist saving: the shared grid rows and the template entrance. */
function GridPage(props: { context: SettingsHubContext }): JSX.Element {
  return (
    <View class="gap-3">
      <SettingsSectionFields section="grid" controller={props.context.settings} scope="global" />
      <Card title="Grid templates" note="Reusable arrangements of the cells on the canvas.">
        <View class="flex-row flex-wrap items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            testID="shell-open-templates"
            accessibilityLabel="Open Grid Templates"
            tooltip="Grid Templates…"
            onPress={() => props.context.openTemplates()}
          >
            <Icon name="layout-grid" size={16} testID="icon-shell-open-templates" />
            <Text>Grid Templates…</Text>
          </Button>
        </View>
      </Card>
    </View>
  );
}

/** Library: adding media, intake, bookmarks and the Trash action. */
function LibraryPage(props: { context: SettingsHubContext }): JSX.Element {
  return (
    <View class="gap-3">
      {/* Add media (issue #87): the three ways to open files used to sit in a
          44 pt strip under the canvas; they live here now, above the intake
          card, so nothing covers a playing video. */}
      <Card title="Add media" note="Local video and audio files only, or a GridPlayer .gpls playlist.">
        <View class="flex-row flex-wrap items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            testID="shell-add-files"
            accessibilityLabel="Add Files…"
            tooltip="Add Files…"
            onPress={() => props.context.openFiles()}
          >
            <Icon name="plus" size={14} testID="icon-shell-add-files" />
            <Text>Add Files…</Text>
          </Button>
          <Button
            variant="outline"
            size="sm"
            testID="shell-add-folder"
            accessibilityLabel="Add Folder…"
            tooltip="Add Folder…"
            onPress={() => props.context.openFolder()}
          >
            <Icon name="folder-open" size={14} testID="icon-shell-add-folder" />
            <Text>Add Folder…</Text>
          </Button>
          <Button
            variant="outline"
            size="sm"
            testID="shell-open-playlist"
            accessibilityLabel="Open Playlist"
            tooltip="Open Playlist…"
            onPress={() => props.context.openPlaylist()}
          >
            <Icon name="list-video" size={14} testID="icon-shell-open-playlist" />
            <Text>Open Playlist…</Text>
          </Button>
        </View>
      </Card>
      <IntakePanel
        onAddFiles={() => props.context.openFiles()}
        onAddFolder={() => props.context.openFolder()}
      />
      <Card
        title="Bookmarks"
        note="A bookmark marks a moment in the active video and travels with the playlist."
      >
        <View class="flex-row flex-wrap items-center gap-2">
          <Button
            variant="outline"
            size="icon"
            testID="shell-add-bookmark"
            accessibilityLabel="Add Bookmark"
            tooltip="Add Bookmark"
            onPress={() => props.context.addBookmark()}
          >
            <Icon name="bookmark" size={16} testID="icon-shell-add-bookmark" />
          </Button>
          <Button
            variant="outline"
            size="sm"
            testID="shell-open-bookmarks"
            accessibilityLabel="Open Bookmarks"
            onPress={() => props.context.openBookmarks()}
          >
            <Text>Bookmarks…</Text>
          </Button>
          <Button
            variant="outline"
            size="sm"
            testID="shell-open-bookmark-library"
            accessibilityLabel="Open Bookmark Library"
            onPress={() => props.context.openBookmarkLibrary()}
          >
            <Text>Bookmark Library…</Text>
          </Button>
        </View>
      </Card>
      <Card title="Files" note="The file goes to the macOS Trash, so it stays recoverable.">
        <View class="flex-row flex-wrap items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            testID="shell-move-to-trash"
            accessibilityLabel="Move Active File to Trash"
            disabled={!props.context.trashEnabled()}
            onPress={() => props.context.moveToTrash()}
          >
            <Text>Move to Trash</Text>
          </Button>
        </View>
      </Card>
    </View>
  );
}

/** Shortcuts: the Keymap Editor's entrance. */
function ShortcutsPage(props: { context: SettingsHubContext }): JSX.Element {
  return (
    <View class="gap-3">
      <Card
        title="Keymap"
        note="Every action the player and the grid dispatch can carry its own chord."
      >
        <View class="flex-row flex-wrap items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            testID="shell-open-shortcuts"
            accessibilityLabel="Open Keyboard Shortcuts"
            tooltip="Keyboard Shortcuts…"
            onPress={() => props.context.openShortcuts()}
          >
            <Icon name="keyboard" size={16} testID="icon-shell-open-shortcuts" />
            <Text>Keyboard Shortcuts…</Text>
          </Button>
        </View>
      </Card>
    </View>
  );
}

/** Language & updates: the interface language and the update policy. */
function LanguagePage(props: { context: SettingsHubContext }): JSX.Element {
  return (
    <View class="gap-3">
      <View class={CARD_CLASS}>
        <I18nSettingsSection
          value={props.context.languageValue()}
          onChange={({ value }) => props.context.applyLanguage(value)}
          onOpenUrl={(url) => props.context.openUrl(url)}
          testID="shell-i18n-section"
        />
      </View>
      <View class={CARD_CLASS}>
        <UpdateCenter
          controller={props.context.update}
          currentVersion={APP_VERSION}
          translate={tSource}
          showModals={false}
        />
      </View>
    </View>
  );
}

/** System: Checkup, the GridPlayer import and the translation credits. */
function SystemPage(props: { context: SettingsHubContext }): JSX.Element {
  return (
    <View class="gap-3">
      <Card title="Checkup" note="Run the support checks and copy the report.">
        <View class="flex-row flex-wrap items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            testID="shell-open-checkup"
            accessibilityLabel="Open Checkup"
            tooltip="Checkup…"
            onPress={() => props.context.openCheckup()}
          >
            <Icon name="activity" size={16} testID="icon-shell-open-checkup" />
            <Text>Checkup…</Text>
          </Button>
        </View>
      </Card>
      <Card
        title="Import from GridPlayer"
        note="Reads GridPlayer's own settings once and maps what NativePlayer supports."
      >
        <View class="flex-row flex-wrap items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            testID="shell-open-legacy-import"
            accessibilityLabel="Import Legacy Settings"
            onPress={() => props.context.openLegacyImport()}
          >
            <Text>Import from GridPlayer…</Text>
          </Button>
        </View>
      </Card>
      <Card title="Translation credits" note="The translators behind each bundled language.">
        <View class="flex-row flex-wrap items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            testID="shell-open-credits"
            accessibilityLabel="Open Translation Credits"
            onPress={() => props.context.openCredits()}
          >
            <Text>Translation Credits…</Text>
          </Button>
        </View>
      </Card>
    </View>
  );
}

/** The active page's body (read inside the JSX binding, never a snapshot). */
function pageBody(context: SettingsHubContext): JSX.Element {
  switch (activeHubPage()) {
    case "playback":
      return <PlaybackPage context={context} />;
    case "audio":
      return <AudioPage context={context} />;
    case "decoding":
      return <DecodingPage context={context} />;
    case "overlay":
      return <OverlayPage context={context} />;
    case "mouse":
      return <MousePage context={context} />;
    case "grid":
      return <GridPage context={context} />;
    case "library":
      return <LibraryPage context={context} />;
    case "shortcuts":
      return <ShortcutsPage context={context} />;
    case "language":
      return <LanguagePage context={context} />;
    case "system":
      return <SystemPage context={context} />;
    default:
      return <GeneralPage context={context} />;
  }
}

/** Change the search text and keep a visible page selected (deterministic). */
function setSearch(value: string): void {
  searchQuery.set(value);
  const matches = visiblePages();
  if (matches.length > 0 && !matches.some((page) => page.id === activeHubPage())) {
    activeHubPage.set(matches[0].id);
  }
}

/**
 * The Settings Hub: one wide dialog with the GridPlayer paged-dialog shape,
 * restyled in issue #87 as a modern macOS settings surface: a tinted index
 * rail on the left, a page header with an icon tile and a hairline rule, and a
 * stack of grouped row cards on the right. The dialog's own title/description
 * header is suppressed (`headerless`) so the page header is the one heading;
 * `title` still names the dialog for screen readers and `accessibility`.
 */
export function SettingsHubDialog(props: SettingsHubDialogProps): JSX.Element {
  return (
    <Dialog
      open={props.open}
      onOpenChange={(open) => props.onOpenChange({ open })}
      title={t("settings.title")}
      testID="settings-dialog"
      size="wide"
      headerless
      footer={
        <Button
          variant="primary"
          testID="settings-hub-done"
          accessibilityLabel="Done"
          onPress={() => props.onOpenChange({ open: false })}
        >
          <Text>Done</Text>
        </Button>
      }
    >
      <View testID="settings-hub" class="flex-row gap-4" style={{ height: 540, flexShrink: 0 }}>
        {/* The index rail: search over the pages above one icon+label row per
            page. The rail is a tinted `bg-muted` panel, so the page it points
            at reads as the content and the index as its navigation. */}
        <View
          class="gap-2.5 rounded-(--radius) bg-muted p-2.5"
          style={{ width: 232, flexShrink: 0 }}
        >
          <Field
            label="Search settings"
            value={searchQuery()}
            onChange={({ value }) => setSearch(value)}
          />
          <Scroll class="flex-1" contentClass="gap-1">
            <Each of={visiblePages()} key={(page) => page.id}>
              {(page) => (
                <Button
                  variant={activeHubPage() === page().id ? "primary" : "ghost"}
                  class="w-full flex-row items-center justify-start gap-2.5"
                  testID={`settings-nav-${page().id}`}
                  accessibilityLabel={page().title}
                  onPress={() => activeHubPage.set(page().id)}
                >
                  <Icon
                    name={page().icon}
                    size={16}
                    tone={activeHubPage() === page().id ? "primary-foreground" : "muted-foreground"}
                    testID={`icon-settings-nav-${page().id}`}
                  />
                  <Text class="text-sm font-medium">{page().title}</Text>
                </Button>
              )}
            </Each>
          </Scroll>
        </View>

        {/* The current page: an icon tile, its title and subtitle over a
            hairline rule, then its own scroll of grouped row cards. */}
        <View class="min-w-0 flex-1 gap-4 px-1 py-1">
          <View class="flex-row items-center gap-3.5 border-b border-border pb-3">
            <View class="size-10 items-center justify-center rounded-(--radius) bg-accent">
              <Icon name={currentPage().icon} size={22} tone="primary" testID="settings-page-icon" />
            </View>
            <View class="min-w-0 flex-1 gap-0.5">
              <Text testID="settings-page-title" role="header" class="text-lg font-semibold text-foreground">
                {currentPage().title}
              </Text>
              <Text testID="settings-page-subtitle" class="text-xs text-muted-foreground">
                {currentPage().subtitle}
              </Text>
            </View>
          </View>
          <Scroll testID="settings-page-scroll" class="flex-1" contentClass="gap-3 pr-2 pb-2">
            {pageBody(props.context)}
          </Scroll>
        </View>
      </View>
    </Dialog>
  );
}
