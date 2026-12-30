// The template manager (P3.2, issue #26).
//
// Upstream's Fixed Grid menu, as a dialog: the six presets, the templates the
// user saved, applying one, saving the current grid as one, renaming and
// deleting them. Nothing here computes a grid: every button calls the
// controller, which calls `player-core`, which answers.
//
// Three deliberate choices, all recorded in ADR `0025`:
//
// - **the name field is where a bad name stops.** Upstream's manager takes the
//   name it is handed, an empty string included (its own oracle records that);
//   the field refuses a blank, a name over `MAX_TEMPLATE_NAME_LEN`, and — for a
//   rename — a name another template already has. Saving over an existing name
//   is not a mistake: it is a replacement, and the module asks before it does.
// - **no per-row local signal.** The own-template list is drawn from the state
//   it is given, as NSH's `List` requires (its cells are recycled), and the one
//   row being renamed is the dialog's own signal by identity, not by position.
// - **`showAlert` is not called from here.** The confirmation (replace, delete,
//   close videos) belongs to the controller, which knows whether there is
//   anything to ask; the dialog only reports the intent.

import { signal, Text, View } from "nsh";
import { List } from "nsh";

import { Button, Dialog, Field } from "../../ui";
import { MAX_TEMPLATE_NAME_LEN, templateSummary, validateTemplateName } from "./gridStructure";
import type { BuiltInTemplate, GridStateView, OwnTemplate } from "./types";

/** A row of the own-template list, and what its buttons do. */
export interface OwnTemplateRow extends OwnTemplate {
  /** Where it is in the store. */
  index: number;
}

export interface GridTemplateManagerDialogProps {
  /** Open (controlled): the shell owns it and keeps it in step. */
  open: boolean;
  /** The dialog asked to close. */
  onOpenChange: (open: boolean) => void;
  /** What the grid is (`player-core`'s snapshot). */
  view: GridStateView;
  /** The six presets, in upstream's order. */
  builtIns: readonly BuiltInTemplate[];
  /** The name `Save as Template…` would suggest, `null` when the grid is no
   * template at all (not a Fixed grid). */
  suggestedName: string | null;
  /** A preset, or an own template, was chosen: apply it. */
  onApplyBuiltIn: (name: string) => void;
  onApplyOwn: (index: number) => void;
  /** The current grid was saved under this name. */
  onSave: (name: string) => void;
  /** A template was renamed in place. */
  onRename: (index: number, name: string) => void;
  /** A template was deleted (the controller asks first). */
  onDelete: (index: number) => void;
  /** Every template of the user's was deleted (the controller asks first). */
  onDeleteAll: () => void;
  /** A stable id for tests. */
  testID?: string;
  /** The failure the controller last reported, shown above the list. */
  error?: string | null;
}

/** The own templates as rows, with their store index. */
export function ownRows(view: GridStateView): OwnTemplateRow[] {
  return view.own.map((own, position) => ({ ...own, index: own.index ?? position }));
}

/** The manager. */
export function GridTemplateManagerDialog(props: GridTemplateManagerDialogProps) {
  const saving = signal(false);
  const saveName = signal("");
  const renaming = signal<number | null>(null);
  const renameName = signal("");

  const close = (): void => {
    saving.set(false);
    renaming.set(null);
    props.onOpenChange(false);
  };

  const beginSave = (): void => {
    saveName.set(props.suggestedName ?? "");
    saving.set(true);
  };

  const saveError = (): string | null => {
    const check = validateTemplateName(
      saveName(),
      props.view.own.map((own) => own.name),
      { allowTaken: true },
    );
    return check.ok ? null : check.error;
  };

  const save = (): void => {
    const check = validateTemplateName(
      saveName(),
      props.view.own.map((own) => own.name),
      { allowTaken: true },
    );
    if (!check.ok) return;
    saving.set(false);
    props.onSave(check.name);
  };

  const beginRename = (row: OwnTemplateRow): void => {
    renameName.set(row.name);
    renaming.set(row.index);
  };

  const renameError = (): string | null => {
    const at = renaming();
    if (at === null) return null;
    const others = props.view.own
      .filter((own, position) => (own.index ?? position) !== at)
      .map((own) => own.name);
    const check = validateTemplateName(renameName(), others);
    return check.ok ? null : check.error;
  };

  const rename = (): void => {
    const at = renaming();
    if (at === null) return;
    const others = props.view.own
      .filter((own, position) => (own.index ?? position) !== at)
      .map((own) => own.name);
    const check = validateTemplateName(renameName(), others);
    if (!check.ok) return;
    renaming.set(null);
    props.onRename(at, check.name);
  };

  return (
    <Dialog
      open={props.open}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      title="Grid Templates"
      description={`A ${props.view.rows}×${props.view.cols} grid${props.view.isFixed ? "" : " (not a Fixed grid yet)"}`}
      testID={props.testID ?? "grid-templates-dialog"}
      footer={
        <>
          <Button size="md" testID="grid-templates-close" onPress={close}>
            <Text>Done</Text>
          </Button>
          <Button
            variant="primary"
            size="md"
            testID="grid-templates-save"
            disabled={props.suggestedName === null}
            onPress={beginSave}
          >
            <Text>Save Current Grid…</Text>
          </Button>
        </>
      }
    >
      <If when={props.error}>
        <Text class="text-sm text-destructive">{props.error}</Text>
      </If>

      <If when={saving()}>
        <View class="gap-2 rounded-(--radius) border border-border p-3">
          <Field
            label="Template name"
            value={saveName()}
            error={saveError()}
            help={`Up to ${MAX_TEMPLATE_NAME_LEN} characters.`}
            onChange={({ value }) => saveName.set(value)}
            onSubmit={save}
            returnKeyType="done"
          />
          <View class="flex-row justify-end gap-2">
            <Button size="sm" testID="grid-template-save-cancel" onPress={() => saving.set(false)}>
              <Text>Cancel</Text>
            </Button>
            <Button
              variant="primary"
              size="sm"
              testID="grid-template-save-confirm"
              disabled={saveError() !== null}
              onPress={save}
            >
              <Text>Save</Text>
            </Button>
          </View>
        </View>
      </If>

      <Text role="header" class="text-sm font-medium text-foreground">
        Presets
      </Text>
      <View class="gap-1">
        {props.builtIns.map((preset) => (
          <View class="flex-row items-center justify-between gap-2">
            <View class="gap-0.5">
              <Text class="text-sm text-foreground">{preset.name}</Text>
              <Text class="text-xs text-muted-foreground">{templateSummary(preset)}</Text>
            </View>
            <Button
              size="sm"
              testID={`grid-preset-${preset.name.replace(/ \+ /g, "-")}`}
              onPress={() => props.onApplyBuiltIn(preset.name)}
            >
              <Text>Apply</Text>
            </Button>
          </View>
        ))}
      </View>

      <Text role="header" class="text-sm font-medium text-foreground">
        Your templates
      </Text>
      <If when={props.view.own.length === 0}>
        <Text class="text-xs text-muted-foreground">
          Save the grid you have as a template and it is offered here, in every playlist.
        </Text>
      </If>

      <List
        each={ownRows(props.view)}
        style={{ height: 260 }}
        keyExtractor={(row) => String(row.index)}
        empty={null}
        contentClass="gap-1"
        testID="grid-own-template-list"
      >
        {(item) => {
          // `item()` is the live row the list holds: the store index is what
          // Apply, Rename and Delete act on, never the row's position.
          const row = item();
          return (
          <View class="gap-1.5 rounded-(--radius) border border-border p-2">
            <View class="flex-row items-center justify-between gap-2">
              <View class="gap-0.5">
                <Text class="text-sm text-foreground">{row.name}</Text>
                <Text class="text-xs text-muted-foreground">{templateSummary(row)}</Text>
              </View>
              <View class="flex-row gap-1.5">
                <Button
                  size="sm"
                  testID={`grid-own-apply-${row.index}`}
                  onPress={() => props.onApplyOwn(row.index)}
                >
                  <Text>Apply</Text>
                </Button>
                <Button
                  size="sm"
                  testID={`grid-own-rename-${row.index}`}
                  onPress={() => beginRename(row)}
                >
                  <Text>Rename</Text>
                </Button>
                <Button
                  size="sm"
                  testID={`grid-own-delete-${row.index}`}
                  onPress={() => props.onDelete(row.index)}
                >
                  <Text>Delete</Text>
                </Button>
              </View>
            </View>

            <If when={renaming() === row.index}>
              <View class="gap-2">
                <Field
                  label="New name"
                  value={renameName()}
                  error={renameError()}
                  onChange={({ value }) => renameName.set(value)}
                  onSubmit={rename}
                  returnKeyType="done"
                />
                <View class="flex-row justify-end gap-2">
                  <Button
                    size="sm"
                    testID="grid-rename-cancel"
                    onPress={() => renaming.set(null)}
                  >
                    <Text>Cancel</Text>
                  </Button>
                  <Button
                    variant="primary"
                    size="sm"
                    testID="grid-rename-confirm"
                    disabled={renameError() !== null}
                    onPress={rename}
                  >
                    <Text>Rename</Text>
                  </Button>
                </View>
              </View>
            </If>
          </View>
          );
        }}
      </List>

      <If when={props.view.own.length > 0}>
        <View class="flex-row justify-end">
          <Button size="sm" variant="destructive" testID="grid-templates-delete-all" onPress={props.onDeleteAll}>
            <Text>Delete All</Text>
          </Button>
        </View>
      </If>
    </Dialog>
  );
}
