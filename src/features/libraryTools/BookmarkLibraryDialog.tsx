// The cross-file bookmark library manager (P3.5, issue #29).
//
// Upstream's `dialogs/bookmarks.py` grown into the library manager Issue #29
// asks for, over P2.5's rows (`BookmarkRow`): the four scopes, a search over
// labels and file names, three sorts and a direction, a virtualized `List` with
// the selection kept **outside** the recycled rows (a `Set` of row keys at the
// dialog's top), rename through P2.5's name dialog, single and bulk/scoped
// delete behind the app's own confirmation, and the `FileBookmarks` backup
// pair.
//
// Three deliberate choices:
//
// - **no per-row signal**: a row draws from the data and the selection set it
//   is given, which is what NSH's recycled `List` cells require;
// - **the confirmation is injected** (`confirmDelete`), so a headless test
//   answers it with the real `showAlert` and `app.onDialog`, and a unit test
//   with a fake. The dialog never deletes anything itself;
// - **the count is said**: a bulk delete names how many bookmarks and which
//   scope, never "Delete?" alone.

import { signal, Text, View, type Accessor } from "nsh";
import { List } from "nsh";

import { Button, Dialog, Field, Select, Switch } from "../../ui";
import { BookmarkNameDialog } from "../bookmarks";
import type { BookmarkRow } from "../bookmarks";
import {
  deleteConfirmRequest,
  deleteTargets,
  LIBRARY_SCOPES,
  LIBRARY_SORTS,
  rowsForScope,
  rowKey,
  rowTestId,
  scopeTitle,
  visibleLibraryRows,
  type DeleteConfirmRequest,
  type LibraryScope,
  type LibrarySort,
  type ScopeContext,
  type SortDirection,
} from "./libraryRows";

/** What the manager needs. */
export interface BookmarkLibraryDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Every bookmark the playlist's registry holds (an accessor: a rename or a
   * delete shows at once, and a cell opening changes the scopes). */
  rows: Accessor<readonly BookmarkRow[]>;
  /** The files the scopes are about. */
  context: Accessor<ScopeContext>;
  /** A time label (`03:27.412`), from P2.5's format port. */
  timeLabel: (timeMs: number) => string;
  /** Go to a bookmark: its cell's exact seek, or the file opened. */
  onGoTo: (row: BookmarkRow) => void;
  /** Save a row's name (`null` for none). */
  onRename: (row: BookmarkRow, name: string | null) => void;
  /** Delete the rows the viewer confirmed. */
  onDelete: (rows: BookmarkRow[]) => void;
  /** Ask the app's alert; answers whether the viewer confirmed. */
  confirmDelete: (request: DeleteConfirmRequest) => Promise<boolean>;
  /** Write the backup with the rows in scope. */
  onExport: (rows: BookmarkRow[]) => void;
  /** Read a backup (the shell asks for a file, then hands it here). */
  onImport: () => void;
  /** A corrupt library's warning, shown once at the top. */
  warning?: string | null;
  testID?: string;
}

/** The manager. */
export function BookmarkLibraryDialog(props: BookmarkLibraryDialogProps) {
  const scope = signal<LibraryScope>("all_library");
  const sort = signal<LibrarySort>("time");
  const direction = signal<SortDirection>("asc");
  const query = signal("");
  const selectedKeys = signal<ReadonlySet<string>>(new Set());
  const renaming = signal<BookmarkRow | null>(null);
  const deleting = signal(false);

  /** The rows in scope, before the search (what a scoped delete acts on). */
  const scoped = (): BookmarkRow[] => rowsForScope(props.rows(), scope(), props.context());

  /** The rows on screen. */
  const shown = (): BookmarkRow[] =>
    visibleLibraryRows(props.rows(), scope(), props.context(), query(), sort(), direction());

  const toggle = (key: string): void => {
    const next = new Set(selectedKeys());

    if (next.has(key)) {
      next.delete(key);
    } else {
      next.add(key);
    }

    selectedKeys.set(next);
  };

  const askDelete = async (): Promise<void> => {
    const targets = deleteTargets(scoped(), selectedKeys());

    if (targets.length === 0 || deleting()) return;

    deleting.set(true);

    try {
      const confirmed = await props.confirmDelete(deleteConfirmRequest(targets.length, scope()));

      if (confirmed) {
        props.onDelete(targets);
        selectedKeys.set(new Set());
      }
    } finally {
      deleting.set(false);
    }
  };

  const deleteLabel = (): string =>
    selectedKeys().size === 0
      ? `Delete Scope (${scoped().length})`
      : `Delete Selected (${selectedKeys().size})`;

  return (
    <>
      <Dialog
        open={props.open && renaming() === null}
        size="wide"
        onOpenChange={props.onOpenChange}
        title="Bookmark Library"
        description="Every bookmark this playlist holds, across its files."
        testID={props.testID ?? "bookmark-library-dialog"}
        footer={
          <>
            <Button variant="outline" size="md" testID="library-export" onPress={() => props.onExport(scoped())}>
              Export Bookmarks…
            </Button>
            <Button variant="outline" size="md" testID="library-import" onPress={() => props.onImport()}>
              Import Bookmarks…
            </Button>
            <Button
              variant="destructive"
              size="md"
              testID="library-delete"
              disabled={scoped().length === 0}
              onPress={() => void askDelete()}
            >
              {deleteLabel()}
            </Button>
            <Button variant="primary" size="md" testID="library-done" onPress={() => props.onOpenChange(false)}>
              Done
            </Button>
          </>
        }
      >
        <View class="w-full gap-3">
          <If when={props.warning !== undefined && props.warning !== null}>
            <Text class="text-xs text-destructive">{props.warning}</Text>
          </If>

          <View class="flex-row items-end gap-2">
            <View class="flex-1">
              <Field
                label="Search bookmarks"
                value={query()}
                onChange={({ value }) => query.set(value)}
              />
            </View>
            <Select
              items={LIBRARY_SCOPES}
              value={scope()}
              accessibilityLabel="Bookmark scope"
              testID="library-scope"
              onChange={({ value }) => {
                scope.set((value as LibraryScope | null) ?? "all_library");
                selectedKeys.set(new Set());
              }}
            />
            <Select
              items={LIBRARY_SORTS}
              value={sort()}
              accessibilityLabel="Sort bookmarks"
              testID="library-sort"
              onChange={({ value }) => sort.set((value as LibrarySort | null) ?? "time")}
            />
            <Button
              variant="outline"
              size="md"
              testID="library-direction"
              accessibilityLabel="Reverse the sort direction"
              onPress={() => direction.set(direction() === "asc" ? "desc" : "asc")}
            >
              <Text>{direction() === "asc" ? "Ascending" : "Descending"}</Text>
            </Button>
          </View>

          <Text class="text-xs text-muted-foreground" testID="library-scope-line">
            {`${scopeTitle(scope())} · ${shown().length} bookmarks`}
          </Text>

          <View class="h-px w-full bg-border" />

          <List
            each={shown()}
            testID="library-list"
            style={{ height: 340 }}
            keyExtractor={(row) => rowKey(row)}
            empty={<Text class="p-3 text-sm text-muted-foreground">No bookmarks in this scope</Text>}
            contentClass="gap-1"
          >
            {(item) => (
              <View class="flex-row items-center gap-2 rounded-(--radius) px-2 py-1.5">
                <Button
                  variant="ghost"
                  size="sm"
                  accessibilityLabel="Select the bookmark"
                  testID={rowTestId(item())}
                  onPress={() => toggle(rowKey(item()))}
                >
                  <If when={selectedKeys().has(rowKey(item()))}>
                    <Text class="text-xs text-primary">Selected</Text>
                  </If>
                  <If when={!selectedKeys().has(rowKey(item()))}>
                    <Text class="text-xs text-muted-foreground">Select</Text>
                  </If>
                </Button>
                <Text class="w-20 text-xs text-muted-foreground">
                  {props.timeLabel(item().timeMs)}
                </Text>
                <Text class="flex-1 text-sm text-foreground">{item().label}</Text>
                <Text class="w-40 text-xs text-muted-foreground">{item().fileName}</Text>
                <Button size="sm" onPress={() => props.onGoTo(item())}>
                  <Text>Open &amp; Play Bookmark</Text>
                </Button>
                <Button size="sm" onPress={() => renaming.set(item())}>
                  <Text>Rename</Text>
                </Button>
                <Button variant="ghost" size="sm" onPress={() => props.onDelete([item()])}>
                  <Text>Delete</Text>
                </Button>
              </View>
            )}
          </List>
        </View>
      </Dialog>

      <If when={renaming() !== null}>
        <BookmarkNameDialog
          open={true}
          initialName={renaming()?.name ?? null}
          timeLabel={renaming() === null ? "" : props.timeLabel(renaming()?.timeMs ?? 0)}
          onSave={(name) => {
            const row = renaming();
            renaming.set(null);
            if (row !== null) props.onRename(row, name);
          }}
          onCancel={() => renaming.set(null)}
        />
      </If>


    </>
  );
}
