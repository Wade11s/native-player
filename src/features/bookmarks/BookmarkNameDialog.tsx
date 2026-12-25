// Naming a bookmark (P2.5, issue #20).
//
// Upstream names one in its own small dialog (`dialogs/bookmark_rename_dialog.py`):
// a text field prefilled with the current name, an empty name being "no name",
// which the manager then shows as the bookmark's number. Here it is the app's
// own `Dialog` + `Field`, so it is keyboard-reachable, has visible focus and is
// driven in a headless test without a native alert panel — the owner's rule on
// this Mac, and a better dialog anyway.
//
// The field is addressed by its **label** (`Bookmark name`) rather than a
// testID: `src/ui`'s `Field` takes no testID (issue #20 must not change
// `src/ui/`), and the visible label is also the field's accessibility label,
// which is the sturdier locator.

import { signal, Text, View } from "nsh";

import { Button, Dialog, Field } from "../../ui";

export interface BookmarkNameDialogProps {
  /** Open (controlled): the app owns it. */
  open: boolean;
  /** The bookmark's current name, `null` for one without. */
  initialName: string | null;
  /** The time the bookmark is at, shown beside the field. */
  timeLabel: string;
  /** Save was pressed with this name (`null` for an empty one). */
  onSave: (name: string | null) => void;
  /** Cancel, Escape or the backdrop. */
  onCancel: () => void;
  /** A stable id for tests. */
  testID?: string;
}

/**
 * The name dialog: a `Field` prefilled with the bookmark's name, `Save` and
 * `Cancel`.
 *
 * Whitespace is what upstream's `.strip() or None` is: a name of spaces is no
 * name, and the bookmark goes back to its number.
 */
export function BookmarkNameDialog(props: BookmarkNameDialogProps) {
  const value = signal(props.initialName ?? "");

  const save = (): void => {
    const name = value().trim();
    props.onSave(name === "" ? null : name);
  };

  return (
    <Dialog
      open={props.open}
      onOpenChange={(open) => {
        if (!open) props.onCancel();
      }}
      title="Bookmark name"
      description={`Where it is: ${props.timeLabel}`}
      testID={props.testID ?? "bookmark-name-dialog"}
      footer={
        <>
          <Button size="md" testID="bookmark-name-cancel" onPress={() => props.onCancel()}>
            Cancel
          </Button>
          <Button variant="primary" size="md" testID="bookmark-name-save" onPress={save}>
            Save
          </Button>
        </>
      }
    >
      <Field
        label="Bookmark name"
        value={value()}
        onChange={({ value: next }) => value.set(next)}
        onSubmit={save}
        returnKeyType="done"
        help="Leave it empty to go back to the bookmark's number."
      />
    </Dialog>
  );
}

/** The label a bookmark shows while it has no name: its number among its
 * file's, from 1 (upstream `default_bookmark_name`). */
export function defaultNameLabel(index: number): string {
  return `Bookmark ${index + 1}`;
}

/** A time label for the dialog's description, from a formatted string. */
export function timeDescription(label: string): string {
  return label;
}

/** Kept for the dialog's own row layout: a small muted line. */
export function MutedLine(props: { text: string }) {
  return <Text class="text-xs text-muted-foreground">{props.text}</Text>;
}

/** A hairline used between the dialog's sections. */
export function SectionRule() {
  return <View class="h-px w-full bg-border" />;
}
