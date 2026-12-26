// The local `.m3u` transfer's pure-headless test screen (P3.5, issue #29).
//
// The **real Rust** `MediaLists.parse_m3u_local` / `.export_m3u` behind a
// memory panel and file port: a run proves the parsing and writing rules
// through the module TSX imports, and no native panel or real file is touched.
// (The 50-file portability case is a Rust test with real temp files; here the
// point is the UI's notice and the panel's default extension.)

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { MediaLists } from "player-core";

import { Button } from "../../../ui";
import { PlaylistTransferDialog } from "../PlaylistTransferDialog";
import {
  createM3uController,
  createRustM3uListPort,
  EMPTY_IMPORT_STATE,
  importM3uDroppedPaths,
  type M3uImportState,
} from "../m3u";

const files = new Map<string, string>([
  [
    "/tmp/np-i29-transfer/mixed.m3u",
    "#EXTM3U\n#PLAYLIST:Mixed\n/tmp/np-i29-transfer/one.mp4\nhttps://one.example/v1.mp4\n/tmp/np-i29-transfer/two.mp4\nhttps://two.example/v2.mp4\n/tmp/np-i29-transfer/three.mp4\n",
  ],
  ["/tmp/np-i29-transfer/hls.m3u8", "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:9,\nseg1.ts\n"],
  [
    "/tmp/np-i29-transfer/missing.m3u",
    "#EXTM3U\n/tmp/np-i29-transfer/one.mp4\n/tmp/np-i29-transfer/gone.mp4\n",
  ],
]);

const state = signal<M3uImportState>({ ...EMPTY_IMPORT_STATE });
const notices = signal<string[]>([]);
const saved = signal<string[]>([]);
const panelCalls = signal<string[]>([]);
const dropped = signal<string[]>([]);
const dialogOpen = signal(false);

const controller = createM3uController({
  panel: {
    openM3uPath: async () => {
      panelCalls.set([...panelCalls(), "open"]);
      return "/tmp/np-i29-transfer/mixed.m3u";
    },
    saveM3uPath: async (defaultName) => {
      panelCalls.set([...panelCalls(), `save:${defaultName}`]);
      return "/tmp/np-i29-transfer/exported.m3u";
    },
  },
  files: {
    readTextFile: async (path) => {
      const text = files.get(path);
      if (text === undefined) throw new Error(`no such file: ${path}`);
      return text;
    },
    writeTextFile: async (path, text) => {
      files.set(path, text);
      saved.set([...saved(), `${path}:${text.replace(/\n/g, "⏎")}`]);
    },
  },
  lists: createRustM3uListPort(MediaLists),
  itemsFor: () => [
    { uri: "/tmp/np-i29-transfer/one.mp4", title: "One", durationMs: 1_000 },
    { uri: "/tmp/np-i29-transfer/sub/two.mp4", title: null, durationMs: null },
  ],
  listName: () => "Mixed",
  onImport: (next) => state.set(next),
  notify: (message) => notices.set([...notices(), message]),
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
export function TransferPreview() {
  return (
    <Window id="transfer-preview" title="Transfer preview" defaultSize={{ width: 960, height: 700 }}>
      <View class="flex-1 gap-3 bg-background p-4">
        <View class="flex-row flex-wrap gap-2">
          <Probe
            id="probe-import-mixed"
            label="Import mixed"
            onPress={() => void controller.importFromPath("/tmp/np-i29-transfer/mixed.m3u")}
          />
          <Probe
            id="probe-import-hls"
            label="Import HLS"
            onPress={() => void controller.importFromPath("/tmp/np-i29-transfer/hls.m3u8")}
          />
          <Probe
            id="probe-import-missing"
            label="Import with a missing file"
            onPress={() => void controller.importFromPath("/tmp/np-i29-transfer/missing.m3u")}
          />
          <Probe id="probe-import-panel" label="Import with panel" onPress={() => void controller.importWithPanel()} />
          <Probe
            id="probe-drop"
            label="Drop paths"
            onPress={() => {
              const paths = [
                "/tmp/np-i29-transfer/mixed.m3u",
                "/tmp/np-i29-transfer/clip.mp4",
                "/tmp/np-i29-transfer/notes.txt",
              ];
              const { m3uPaths, otherPaths } = importM3uDroppedPaths(paths);
              dropped.set(otherPaths);
              void controller.importDropped(m3uPaths);
            }}
          />
          <Probe
            id="probe-export"
            label="Export"
            onPress={() => void controller.exportWithPanel("cell")}
          />
          <Probe id="probe-open" label="Toggle dialog" onPress={() => dialogOpen.set(!dialogOpen())} />
        </View>

        <Line
          name="state"
          value={JSON.stringify({
            name: controller.state().name,
            items: controller.state().items.length,
            notice: controller.state().notice,
            networkSkipped: controller.state().networkSkipped,
            missing: controller.state().missingCount,
            error: controller.state().error,
          })}
        />
        <Line name="item-uris" value={JSON.stringify(controller.state().items.map((item) => item.uri))} />
        <Line name="notices" value={JSON.stringify(notices())} />
        <Line name="panel-calls" value={JSON.stringify(panelCalls())} />
        <Line name="saved" value={JSON.stringify(saved())} />
        <Line name="dropped-others" value={JSON.stringify(dropped())} />


        <PlaylistTransferDialog
          open={dialogOpen()}
          onOpenChange={(open) => dialogOpen.set(open)}
          state={() => controller.state()}
          onImport={() => void controller.importWithPanel()}
          onExport={(scope) => void controller.exportWithPanel(scope)}
        />

        <Text class="text-xs text-muted-foreground">{`default-name=Playlist.m3u`}</Text>
      </View>
    </Window>
  );
}

mount(TransferPreview);
