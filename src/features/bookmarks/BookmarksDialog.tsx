// The bookmarks manager (P2.5, issue #20).
//
// Upstream's `dialogs/bookmarks.py`: every bookmark the playlist holds, one to a
// row, with where it is, what it is called, the file it is in, its colour, and
// what can be done with it — Go To, Rename, Delete. The full cross-file manager
// (lists, clipboard, multi-select) is P3.5's; this is its solid core.
//
// The dialog is prop-controlled and takes only data and callbacks, so a
// headless test mounts it over plain arrays and presses its buttons. Three
// things it deliberately does **not** do:
//
// - **no native alert panel**: the confirmation for changing how bookmarks are
//   kept is this app's own `Dialog` with its own buttons, which is what makes
//   it testable and what keeps a modal `NSAlert` off this Mac;
// - **no state of its own except the view**: search, sort, the row being
//   renamed and the pending share question are the dialog's, everything else is
//   the controller's;
// - **no per-row local `signal`**: a row is drawn from the data it is given, as
//   NSH's `List` requires (its cells are recycled).

import { signal, Text, View } from "nsh";
import { List } from "nsh";

import { Button, Dialog, Field, Select, Switch } from "../../ui";
import { BookmarkNameDialog } from "./BookmarkNameDialog";
import type { BookmarkFormat, BookmarkRow, SharePrompt } from "./types";

/** A row's stable, selector-safe test id (`fileKey:timeMs` is not). */
export function rowTestId(row: BookmarkRow): string {
  return `${row.fileKey}-${row.timeMs}`.replace(/[^A-Za-z0-9._-]/g, "_");
}

export type BookmarkSort = "time" | "file";

export interface BookmarksDialogProps {
  /** Open (controlled): the app owns it and keeps it in step. */
  open: boolean;
  /** The dialog asked to close. */
  onOpenChange: (open: boolean) => void;
  /** Whether the playlist shares bookmarks between cells. */
  isShared: boolean;
  /** Every bookmark the playlist holds. */
  rows: readonly BookmarkRow[];
  /** The time labels, from the one Rust implementation. */
  format: BookmarkFormat;
  /** A bookmark is opened: its cell's exact seek, or a file opened. */
  onGoTo: (row: BookmarkRow) => void;
  /** A row's name was saved (`null` for none). */
  onRename: (row: BookmarkRow, name: string | null) => void;
  /** A row was deleted. */
  onDelete: (row: BookmarkRow) => void;
  /** The last delete was undone. */
  onUndo: () => void;
  /** What Undo would put back, `null` when there is nothing. */
  undoLabel: string | null;
  /** Ask what changing how bookmarks are kept would mean, or `null`. */
  onShareRequest: (isShared: boolean) => SharePrompt | null;
  /** Go on with the change (after the question, or with none). */
  onShareApply: (isShared: boolean) => void;
  /** A corrupt library's warning, shown once at the top. */
  warning?: string | null;
  /** A stable id for tests. */
  testID?: string;
}

/** The rows of one file, first to last. */
function byTime(left: BookmarkRow, right: BookmarkRow): number {
  if (left.fileKey !== right.fileKey) return left.fileKey < right.fileKey ? -1 : 1;
  return left.timeMs - right.timeMs;
}

/** The rows in the chosen order. */
export function sortRows(rows: readonly BookmarkRow[], sort: BookmarkSort): BookmarkRow[] {
  const sorted = [...rows];

  if (sort === "file") {
    sorted.sort((left, right) => {
      if (left.fileName !== right.fileName) return left.fileName < right.fileName ? -1 : 1;
      return byTime(left, right);
    });
    return sorted;
  }

  // By time: the whole list first to last across the files.
  return sorted.sort((left, right) => left.timeMs - right.timeMs || byTime(left, right));
}

/** The rows a search keeps: the label or the file name, case-insensitively. */
export function filterRows(rows: readonly BookmarkRow[], query: string): BookmarkRow[] {
  const needle = query.trim().toLowerCase();
  if (needle === "") return [...rows];

  return rows.filter(
    (row) =>
      row.label.toLowerCase().includes(needle) ||
      row.fileName.toLowerCase().includes(needle),
  );
}

/**
 * The manager.
 *
 * Rows are found by their own data (`fileKey:timeMs`), never by their label, so
 * two bookmarks called the same thing are two rows and each button acts on its
 * own bookmark.
 */
export function BookmarksDialog(props: BookmarksDialogProps) {
  const search = signal("");
  const sort = signal<BookmarkSort>("time");
  const renaming = signal<BookmarkRow | null>(null);
  const pendingShare = signal<{ prompt: SharePrompt; target: boolean } | null>(null);

  /** The rows on screen: filtered, then sorted. */
  const shown = (): BookmarkRow[] =>
    sortRows(filterRows(props.rows, search()), sort());

  /** Ask before changing how bookmarks are kept, or just change it. */
  const requestShare = (target: boolean): void => {
    const prompt = props.onShareRequest(target);
    if (prompt === null) {
      props.onShareApply(target);
      return;
    }
    pendingShare.set({ prompt, target });
  };

  const answerShare = (goAhead: boolean): void => {
    const pending = pendingShare();
    pendingShare.set(null);
    if (goAhead && pending !== null) props.onShareApply(pending.target);
  };

  const timeOf = (row: BookmarkRow): string =>
    props.format.msTimeTxt(row.timeMs, null, true, 3);

  const timeOfRow = (row: BookmarkRow | null): string =>
    row === null ? "" : timeOf(row);

  return (
    <>
      <Dialog
        open={props.open}
        onOpenChange={props.onOpenChange}
        title="Bookmarks"
        description={
          props.isShared
            ? "Shared between the cells playing a file."
            : "Each cell keeps its own bookmarks for its file."
        }
        testID={props.testID ?? "bookmarks-dialog"}
        footer={
          <>
            <If when={props.undoLabel !== null}>
              <Button
                variant="outline"
                size="md"
                testID="bookmarks-undo"
                onPress={() => props.onUndo()}
              >
                <Text>Undo</Text>
              </Button>
            </If>
            <Button variant="primary" size="md" testID="bookmarks-done" onPress={() => props.onOpenChange(false)}>
              <Text>Done</Text>
            </Button>
          </>
        }
      >
        <View class="w-[34rem] gap-3">
          <If when={props.warning !== undefined && props.warning !== null}>
            <Text class="text-xs text-destructive">{props.warning}</Text>
          </If>

          <View class="flex-row items-center gap-3">
            <View class="flex-1">
              <Field
                label="Search bookmarks"
                value={search()}
                onChange={({ value }) => search.set(value)}
              />
            </View>
            <Select
              items={[
                { value: "time", title: "By time" },
                { value: "file", title: "By file" },
              ]}
              value={sort()}
              accessibilityLabel="Sort bookmarks"
              testID="bookmarks-sort"
              onChange={({ value }) =>
                sort.set(value === "file" ? "file" : "time")
              }
            />
          </View>

          <View class="flex-row items-center justify-between gap-3">
            <Text class="text-sm text-foreground">Share bookmarks</Text>
            <Switch
              checked={props.isShared}
              accessibilityLabel="Share bookmarks between cells with the same file"
              testID="bookmarks-shared-switch"
              onChange={({ checked }) => requestShare(checked)}
            />
          </View>

          <View class="h-px w-full bg-border" />

          <List
            each={shown()}
            testID="bookmarks-list"
            style={{ height: 300 }}
            keyExtractor={(row) => row.id}
            empty={<Text class="p-3 text-sm text-muted-foreground">No bookmarks</Text>}
            contentClass="gap-1"
          >
            {(item) => {
              // The testID names the bookmark's own place (its file and time),
              // which a rename does not change. Everything shown and every
              // action reads `item()` — the live row the list holds — so a
              // rename or a colour change is what the next press acts on.
              const id = rowTestId(item());
              return (
                <View class="flex-row items-center gap-2 rounded-(--radius) px-2 py-1.5">
                  <Text class="w-20 text-xs text-muted-foreground">
                    {props.format.msTimeTxt(item().timeMs, null, true, 3)}
                  </Text>
                  <If when={item().color !== null}>
                    <View
                      class="size-3 rounded-full border border-border"
                      style={{ backgroundColor: item().color ?? undefined }}
                      testID={`bookmark-color-${id}`}
                    />
                  </If>
                  <Text class="flex-1 text-sm text-foreground">{item().label}</Text>
                  <Text class="w-28 text-xs text-muted-foreground">{item().fileName}</Text>
                  <Button size="sm" testID={`bookmarks-go-${id}`} onPress={() => props.onGoTo(item())}>
                    <Text>Go To</Text>
                  </Button>
                  <Button
                    size="sm"
                    testID={`bookmarks-rename-${id}`}
                    onPress={() => renaming.set(item())}
                  >
                    <Text>Rename</Text>
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    testID={`bookmarks-delete-${id}`}
                    onPress={() => props.onDelete(item())}
                  >
                    <Text>Delete</Text>
                  </Button>
                </View>
              );
            }}
          </List>
        </View>
      </Dialog>

      {/* The name dialog is mounted only while renaming, so its field starts
          from the row's own name every time. */}
      <If when={renaming() !== null}>
        <BookmarkNameDialog
          open={true}
          initialName={renaming()?.name ?? null}
          timeLabel={timeOfRow(renaming())}
          onSave={(name) => {
            const row = renaming();
            renaming.set(null);
            if (row !== null) props.onRename(row, name);
          }}
          onCancel={() => renaming.set(null)}
        />
      </If>

      {/* The share question, in this app's own dialog: no `NSAlert`, so a
          headless test presses its buttons like any other. */}
      <If when={pendingShare() !== null}>
        <Dialog
          open={true}
          onOpenChange={(open) => {
            if (!open) answerShare(false);
          }}
          title={pendingShare()?.prompt.title ?? "Bookmarks"}
          description={pendingShare()?.prompt.text ?? ""}
          testID="bookmarks-share-confirm-dialog"
          footer={
            <>
              <Button size="md" testID="bookmarks-share-cancel" onPress={() => answerShare(false)}>
                <Text>{pendingShare()?.prompt.cancel ?? "Cancel"}</Text>
              </Button>
              <Button
                variant="primary"
                size="md"
                testID="bookmarks-share-confirm"
                onPress={() => answerShare(true)}
              >
                <Text>{pendingShare()?.prompt.confirm ?? "OK"}</Text>
              </Button>
            </>
          }
        >
          <View class="gap-2">
            <Text class="text-sm text-muted-foreground">{pendingShare()?.prompt.info ?? ""}</Text>
            <Each of={pendingShare()?.prompt.files ?? []}>
              {(file) => (
                <View class="flex-row justify-between gap-3">
                  <Text class="text-sm text-foreground">{file().name}</Text>
                  <Text class="text-xs text-muted-foreground">{file().cells}</Text>
                </View>
              )}
            </Each>
            <If when={(pendingShare()?.prompt.more ?? null) !== null}>
              <Text class="text-xs text-muted-foreground">
                {`and ${pendingShare()?.prompt.more ?? 0} more`}
              </Text>
            </If>
          </View>
        </Dialog>
      </If>
    </>
  );
}
