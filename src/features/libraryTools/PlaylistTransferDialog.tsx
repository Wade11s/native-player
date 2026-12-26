// Local `.m3u` import/export, and the labels that keep it apart from `.gpls`
// (P3.5, issue #29).
//
// Two formats, two promises, said plainly where the viewer chooses:
//
// - a `.m3u` holds **paths and order** — what other players read — and nothing
//   about this app's layout, loops, volume, aspect or bookmarks;
// - a `.gpls` holds everything this app knows.
//
// The import side reports what it kept and what it left out: `N network URLs
// skipped` for links (out of scope), and the count of local entries whose file
// is not on disk right now (kept, flagged, never stripped).

import { Text, View, type Accessor } from "nsh";

import { Button, Dialog } from "../../ui";
import {
  GPLS_EXPORT_NOTE,
  M3U_EXPORT_LABEL,
  M3U_EXPORT_NOTE,
  M3U_IMPORT_LABEL,
  type M3uImportState,
} from "./m3u";

/** What the transfer dialog needs. */
export interface PlaylistTransferDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** The last import, or the empty state (an accessor, so the notice and the
   * summary appear as soon as the import answers). */
  state: Accessor<M3uImportState>;
  /** Ask for a file and import it. */
  onImport: () => void;
  /** Export the cell's list (or the open videos') as a `.m3u`. */
  onExport: (scope: "cell" | "open_videos") => void;
  testID?: string;
}

/** The import/export dialog. */
export function PlaylistTransferDialog(props: PlaylistTransferDialogProps) {
  return (
    <Dialog
      open={props.open}
      onOpenChange={props.onOpenChange}
      title="Local Playlist Files"
      description="Import and export .m3u lists of local files, or save the whole playlist as .gpls."
      testID={props.testID ?? "playlist-transfer-dialog"}
      footer={
        <>
          <Button variant="outline" size="md" testID="transfer-import" onPress={() => props.onImport()}>
            {M3U_IMPORT_LABEL}
          </Button>
          <Button
            variant="outline"
            size="md"
            testID="transfer-export-cell"
            onPress={() => props.onExport("cell")}
          >
            {M3U_EXPORT_LABEL}
          </Button>
          <Button
            variant="outline"
            size="md"
            testID="transfer-export-open"
            onPress={() => props.onExport("open_videos")}
          >
            {"Export Open Videos .m3u…"}
          </Button>
          <Button variant="primary" size="md" testID="transfer-done" onPress={() => props.onOpenChange(false)}>
            Done
          </Button>
        </>
      }
    >
      <View class="w-[36rem] gap-3">
        <Text class="text-sm text-foreground" testID="transfer-m3u-note">
          {M3U_EXPORT_NOTE}
        </Text>
        <Text class="text-xs text-muted-foreground" testID="transfer-gpls-note">
          {GPLS_EXPORT_NOTE}
        </Text>

        <View class="h-px w-full bg-border" />

        <If when={props.state().notice !== ""}>
          <Text class="text-sm text-foreground" testID="transfer-notice">
            {props.state().notice}
          </Text>
        </If>
        <If when={props.state().error !== null}>
          <Text class="text-sm text-destructive" testID="transfer-error">
            {props.state().error}
          </Text>
        </If>
        <If when={props.state().items.length > 0}>
          <Text class="text-sm text-foreground" testID="transfer-summary">
            {`${props.state().name ?? "Imported list"} · ${props.state().items.length} local items`}
          </Text>
        </If>
        <If when={props.state().missingCount > 0}>
          <Text class="text-xs text-muted-foreground" testID="transfer-missing">
            {`${props.state().missingCount} missing local files kept`}
          </Text>
        </If>
      </View>
    </Dialog>
  );
}
