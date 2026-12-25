// The Parameters window's content (P2.2, issue #17): the scope bar, the
// Copy/Paste pair and the four tabs, with Audio and Subtitles complete and
// Playback/View labelled for P2.3.
//
// It takes the controller and reads its one view signal, so a test mounts it
// directly inside the app's root window — no second native `Window`, no panel,
// no modal — and every control is reachable by its label or `testID`.

import { Scroll, Text, View, type Accessor } from "nsh";
import { Button } from "../../ui";
import { AudioTab } from "./AudioTab";
import { PARAMETERS_LABELS as L } from "./labels";
import type { ParametersController } from "./parametersController";
import { SubtitlesTab } from "./SubtitlesTab";
import type { ParametersViewState, TabId } from "./types";

/** The four tabs, in the order the window shows them. */
const TABS: { id: TabId; label: string }[] = [
  { id: "playback", label: L.tabs.playback },
  { id: "audio", label: L.tabs.audio },
  { id: "subtitles", label: L.tabs.subtitles },
  { id: "view", label: L.tabs.view },
];

/** A tab strip as a labelled row of `src/ui` buttons (the layer has no Tabs
 * wrapper, and `src/ui` is owned elsewhere; ADR `0013` records the choice). */
function TabStrip(props: { controller: ParametersController; view: Accessor<ParametersViewState> }) {
  return (
    <View class="flex-row items-center gap-1">
      <Each of={TABS} key={(tab) => tab.id}>
        {(tab) => (
          <Button
            testID={`parameters-tab-${tab().id}`}
            accessibilityLabel={`Show ${tab().label} tab`}
            variant={props.view().tab === tab().id ? "primary" : "ghost"}
            onPress={() => props.controller.setTab(tab().id)}
          >
            <Text>{tab().label}</Text>
          </Button>
        )}
      </Each>
    </View>
  );
}

/** The scope and Copy/Paste header. */
function Header(props: { controller: ParametersController; view: Accessor<ParametersViewState> }) {
  return (
    <View class="gap-2">
      <View class="flex-row items-center justify-between gap-3">
        <Text role="header" class="text-base font-semibold text-foreground">
          {L.title}
        </Text>
        <Text testID="parameters-scope" class="text-xs text-muted-foreground">
          {`${L.scope} ${props.view().scope === "all" ? L.scopeAll : L.scopeCell}`}
        </Text>
      </View>
      <View class="flex-row flex-wrap items-center gap-2">
        <Button
          testID="parameters-scope-cell"
          accessibilityLabel={`${L.scope} ${L.scopeCell}`}
          variant={props.view().scope === "cell" ? "primary" : "outline"}
          onPress={() => props.controller.setScope("cell")}
        >
          <Text>{L.scopeCell}</Text>
        </Button>
        <Button
          testID="parameters-scope-all"
          accessibilityLabel={`${L.scope} ${L.scopeAll}`}
          variant={props.view().scope === "all" ? "primary" : "outline"}
          onPress={() => props.controller.setScope("all")}
        >
          <Text>{L.scopeAll}</Text>
        </Button>
        <Button
          testID="parameters-copy-audio"
          accessibilityLabel={L.copyAudio}
          onPress={() => props.controller.copyAudio()}
        >
          <Text>{L.copyAudio}</Text>
        </Button>
        <Button
          testID="parameters-copy-subtitles"
          accessibilityLabel={L.copySubtitles}
          onPress={() => props.controller.copySubtitles()}
        >
          <Text>{L.copySubtitles}</Text>
        </Button>
        <Button
          testID="parameters-paste"
          accessibilityLabel={L.paste}
          disabled={!props.view().copied.audio && !props.view().copied.subtitles}
          onPress={() => props.controller.paste()}
        >
          <Text>{L.paste}</Text>
        </Button>
      </View>
      <If when={props.view().notice !== null}>
        <Text testID="parameters-notice" class="text-xs text-muted-foreground">
          {props.view().notice ?? ""}
        </Text>
      </If>
    </View>
  );
}

/** The Parameters panel's content. */
export function ParametersPanelContent(props: { controller: ParametersController }) {
  const view = props.controller.view;
  return (
    <View class="flex-1 gap-3 bg-card p-4">
      <Header controller={props.controller} view={view} />
      <TabStrip controller={props.controller} view={view} />
      <Scroll testID="parameters-scroll" class="flex-1 border-t border-border" contentClass="gap-3 pt-3">
        <If when={view().tab === "audio"}>
          <AudioTab controller={props.controller} view={view} />
        </If>
        <If when={view().tab === "subtitles"}>
          <SubtitlesTab controller={props.controller} view={view} />
        </If>
        <If when={view().tab === "playback"}>
          <View class="gap-2 p-2">
            <Text testID="parameters-playback-placeholder" class="text-sm text-muted-foreground">
              {L.placeholders.playback}
            </Text>
          </View>
        </If>
        <If when={view().tab === "view"}>
          <View class="gap-2 p-2">
            <Text testID="parameters-view-placeholder" class="text-sm text-muted-foreground">
              {L.placeholders.view}
            </Text>
          </View>
        </If>
      </Scroll>
    </View>
  );
}
