// The per-cell playlist view's pure-headless test screen (P3.5, issue #29).
//
// Proves two things a unit test cannot: NSH's `List` really keeps 5,000 items
// virtualized (only a window of rows is in the tree), and the view's presses go
// where they say — Play Selected on item #4999 loads that exact URI, Remove
// from List takes it off the list only, and Reveal goes through the injected
// callback (no `open -R` here, ever).

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { Button } from "../../../ui";
import { CellPlaylistDialog } from "../CellPlaylistDialog";
import {
  createCellPlaylistController,
  itemsFromUris,
  type PlaylistItem,
} from "../cellPlaylist";

const COUNT_SMALL = 3;
const COUNT_LARGE = 5_000;

const count = signal(COUNT_SMALL);
const played = signal<string[]>([]);
const revealed = signal<string[]>([]);
const notices = signal<string[]>([]);
const orderCalls = signal<string[]>([]);
const dialogOpen = signal(false);
const playingKey = signal<string | null>(null);

function itemsOf(count: number): PlaylistItem[] {
  const uris = Array.from({ length: count }, (_, index) => `/tmp/np-i29-playlist/clip ${index + 1}.mp4`);

  return itemsFromUris(uris);
}

const controller = createCellPlaylistController({
  cellId: "cell-1",
  items: itemsOf(COUNT_SMALL),
  currentKey: null,
  playItemAt: (cellId, index, item) => {
    played.set([...played(), `${cellId}@${index}@${item.uri}`]);
    playingKey.set(item.key);
  },
  revealInFinder: (path) => {
    revealed.set([...revealed(), path]);
  },
  onItemsChanged: (_next, removedIndices) => {
    notices.set([...notices(), `removed:${removedIndices.join(",")}`]);
  },
  orderIndices: (list, sort, isReversed) => {
    orderCalls.set([...orderCalls(), `${sort}:${String(isReversed)}`]);
    const indices = list.map((_, index) => index);

    if (sort === "name") {
      indices.reverse();
    } else if (sort === "shuffle") {
      // A deterministic "shuffle" for the harness: the test only needs the
      // controls to reach the order port, not Python's permutation.
      indices.reverse();
    }

    return isReversed ? indices.reverse() : indices;
  },
});

function Probe(props: { id: string; label: string; onPress: () => void }) {
  return (
    <Button size="sm" testID={props.id} onPress={() => props.onPress()}>
      {props.label}
    </Button>
  );
}

function Line(props: { name: string; value: string }) {
  return <Text class="text-xs text-muted-foreground">{`${props.name}=${props.value}`}</Text>;
}

/** The preview screen. */
export function CellPlaylistPreview() {

  return (
    <Window id="cell-playlist-preview" title="Cell playlist preview" defaultSize={{ width: 1_000, height: 860 }}>
      <View class="flex-1 gap-3 bg-background p-4">
        <View class="flex-row flex-wrap gap-2">
          <Probe
            id="probe-small"
            label="Load small list"
            onPress={() => {
              count.set(COUNT_SMALL);
              controller.load(itemsOf(COUNT_SMALL), null);
              playingKey.set(null);
            }}
          />
          <Probe
            id="probe-large"
            label="Load 5000"
            onPress={() => {
              count.set(COUNT_LARGE);
              controller.load(itemsOf(COUNT_LARGE), null);
              playingKey.set(null);
            }}
          />
          <Probe
            id="probe-select-last"
            label="Select last"
            onPress={() => controller.selectIndex(controller.items().length - 1)}
          />
          <Probe id="probe-play" label="Play" onPress={() => controller.playSelected()} />
          <Probe id="probe-reveal" label="Reveal" onPress={() => controller.revealSelected()} />
          <Probe id="probe-remove" label="Remove" onPress={() => controller.removeSelected()} />
          <Probe id="probe-open" label="Toggle dialog" onPress={() => dialogOpen.set(!dialogOpen())} />
        </View>

        <Line name="count" value={String(controller.items().length)} />
        <Line name="playing" value={playingKey() ?? ""} />
        <Line name="selected" value={controller.selectedKey() ?? ""} />
        <Line name="first" value={controller.items()[0]?.uri ?? ""} />
        <Line
          name="last"
          value={controller.items()[controller.items().length - 1]?.uri ?? ""}
        />
        <Line name="played" value={JSON.stringify(played())} />
        <Line name="revealed" value={JSON.stringify(revealed())} />
        <Line name="notices" value={JSON.stringify(notices())} />
        <Line name="order-calls" value={JSON.stringify(orderCalls())} />
        <Line name="order" value={controller.order()} />

        <CellPlaylistDialog
          open={dialogOpen()}
          onOpenChange={(open) => dialogOpen.set(open)}
          controller={controller}
          currentKey={() => playingKey()}
          totalCount={() => controller.items().length}
        />

        <Text class="text-xs text-muted-foreground">{`requested=${count()}`}</Text>
      </View>
    </Window>
  );
}

mount(CellPlaylistPreview);
