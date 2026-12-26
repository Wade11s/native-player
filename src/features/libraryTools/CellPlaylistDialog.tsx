// The per-cell playlist view (P3.5, issue #29).
//
// Upstream's `dialogs/media_list.py` / `list_info.py`, rebuilt around NSH's
// virtualized `List`: a 5,000-item folder list must stay smooth, so the rows
// are drawn from a data array with a stable `keyExtractor` (never an `Each`
// over the items), each row calls its `item()` accessor, and no row keeps a
// signal of its own.
//
// What a row says: its **original** number (a search or a sort does not
// renumber it), its name, its length or a `Missing` badge, and whether it is
// the one playing. What can be done: play the selected item, take items off
// the list (**not** off the disk — the caption says so), reveal a file in the
// Finder, and put the list in upstream's orders.

import { signal, Text, View, type Accessor } from "nsh";
import { List } from "nsh";

import { Button, Dialog, Field, Select, Switch } from "../../ui";
import {
  buildPlaylistRows,
  formatDuration,
  ORDER_CHOICES,
  PLAY_SELECTED_LABEL,
  REMOVE_FROM_LIST_CAPTION,
  REMOVE_FROM_LIST_LABEL,
  REVEAL_IN_FINDER_LABEL,
  type CellPlaylistController,
  type PlaylistItem,
} from "./cellPlaylist";

/** What the view needs. */
export interface CellPlaylistDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  controller: CellPlaylistController;
  /** The item the cell is playing, so the view can mark it (an accessor, so a
   * press that starts playback updates the marker). */
  currentKey: Accessor<string | null>;
  /** How many items the whole list holds (before the search). */
  totalCount: Accessor<number>;
  testID?: string;
}

/** A row's selector-safe test id. */
export function playlistRowTestId(item: PlaylistItem): string {
  return `playlist-item-${item.key}`.replace(/[^A-Za-z0-9._-]/g, "_");
}

/** The view. */
export function CellPlaylistDialog(props: CellPlaylistDialogProps) {
  const query = signal("");
  const controller = props.controller;

  const rows = (): ReturnType<typeof buildPlaylistRows> =>
    buildPlaylistRows(controller.items(), query());

  const removeSelected = (): void => {
    controller.removeSelected();
  };

  return (
    <Dialog
      open={props.open}
      onOpenChange={props.onOpenChange}
      title="Cell Playlist"
      description={`${props.totalCount()} items in this cell's list, in the order it plays them.`}
      testID={props.testID ?? "cell-playlist-dialog"}
      footer={
        <>
          <Button
            variant="outline"
            size="md"
            testID="playlist-restore-original"
            onPress={() => controller.setOrder("original")}
          >
            Original Order
          </Button>
          <Button variant="primary" size="md" testID="playlist-done" onPress={() => props.onOpenChange(false)}>
            Done
          </Button>
        </>
      }
    >
      <View class="w-[42rem] gap-3">
        <View class="flex-row items-end gap-2">
          <View class="flex-1">
            <Field
              label="Search this list"
              value={query()}
              onChange={({ value }) => query.set(value)}
            />
          </View>
          <Select
            items={ORDER_CHOICES}
            value={controller.order()}
            accessibilityLabel="List order"
            testID="playlist-order"
            onChange={({ value }) => controller.setOrder(value ?? "original")}
          />
          <View class="flex-row items-center gap-2">
            <Switch
              checked={controller.isReversed()}
              accessibilityLabel="Reverse the list order"
              testID="playlist-reverse"
              onChange={({ checked }) => controller.setReversed(checked)}
            />
            <Text class="text-sm text-foreground">Reverse</Text>
          </View>
        </View>

        <View class="flex-row items-center gap-2">
          <Button
            variant="primary"
            size="sm"
            testID="playlist-play-selected"
            onPress={() => controller.playSelected()}
          >
            {PLAY_SELECTED_LABEL}
          </Button>
          <Button variant="outline" size="sm" testID="playlist-reveal" onPress={() => controller.revealSelected()}>
            {REVEAL_IN_FINDER_LABEL}
          </Button>
        </View>

        <View class="flex-row items-center gap-2">
          <Button variant="destructive" size="sm" testID="playlist-remove" onPress={removeSelected}>
            {REMOVE_FROM_LIST_LABEL}
          </Button>
          <Text class="text-xs text-muted-foreground" testID="playlist-remove-caption">
            {REMOVE_FROM_LIST_CAPTION}
          </Text>
        </View>

        <View class="h-px w-full bg-border" />

        <List
          each={rows()}
          testID="playlist-list"
          style={{ height: 380 }}
          keyExtractor={(row) => row.item.key}
          empty={<Text class="p-3 text-sm text-muted-foreground">No items match</Text>}
          contentClass="gap-1"
        >
          {(item) => (
            <View
              class="relative flex-row items-center gap-2 rounded-(--radius) px-2 py-1.5"
              testID={playlistRowTestId(item().item)}
              onPress={() => controller.select(item().item.key)}
            >
              <If when={controller.selectedKey() === item().item.key}>
                <View class="absolute inset-0 rounded-(--radius) bg-accent" />
              </If>
              <Text class="w-16 text-xs text-muted-foreground">
                {`#${String(item().number).padStart(4, "0")}`}
              </Text>
              <Text class="flex-1 text-sm text-foreground">
                {item().item.title ?? item().item.uri.split("/").pop() ?? item().item.uri}
              </Text>
              <Text class="w-16 text-xs text-muted-foreground">
                {item().item.isMissing ? "Missing" : formatDuration(item().item.durationMs)}
              </Text>
              <If when={props.currentKey() === item().item.key}>
                <Text class="text-xs text-primary">Playing</Text>
              </If>
            </View>
          )}
        </List>
      </View>
    </Dialog>
  );
}
