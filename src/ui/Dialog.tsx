import type { JSX } from "nsh";
import { platform, Text, View } from "nsh";
import { Dialog as BaseDialog } from "nsh/base";
import { motion } from "./motion";

export interface DialogProps {
  /** Open (controlled): the app owns it and keeps it in sync in
   * `onOpenChange`. */
  open: boolean;
  /** The user (or the dialog) asked for it to close; set `open` to it. */
  onOpenChange: (open: boolean) => void;
  /** The dialog's title; what screen readers call it. */
  title: string;
  /** Its message, read after the title. */
  description?: string;
  /** The dialog's body (form fields, a list). */
  children?: JSX.Element;
  /** Its actions: the ui Buttons, Cancel first, the primary action last. */
  footer?: JSX.Element;
  /** A stable id for tests. */
  testID?: string;
  /**
   * How much of the window the dialog takes (default `"default"`, the app's
   * 384 pt form panel). `"wide"` is the GridPlayer-style paged surface that
   * needs a left index beside a right page (the Settings Hub, ADR 0032);
   * every existing caller keeps the default box unchanged.
   */
  size?: "default" | "wide";
  /**
   * Suppress the dialog's own title/description header (default `false`).
   *
   * The Settings Hub (issue #87) draws its own page header with an icon tile,
   * a title and a subtitle, and a second heading above it would be a duplicate.
   * `title` still names the dialog for screen readers and `accessibility`
   * queries, and the dialog's box, body and footer are unchanged; every other
   * caller keeps the default header.
   */
  headerless?: boolean;
}

/** The dialog box class for its size. Called inside the JSX expression so a
 * bound `size` prop restyles the box. */
function dialogClass(props: DialogProps): string {
  const box = props.size === "wide" ? "w-[880px] max-w-full" : "w-96 max-w-full";
  return `m-auto ${box} gap-4 rounded-(--radius) border border-border bg-popover p-5 shadow-lg transition-colors duration-[${motion.fast}ms] ease-out motion-reduce:transition-none`;
}

/**
 * The app's dialog: a `nsh/base` `Dialog` with a title, description, body
 * and footer of actions, styled from tokens. Escape and a backdrop press
 * close it (the base defaults); `open` must be kept in sync in
 * `onOpenChange`.
 *
 * NSH's rule for a dialog is "put it in the view to present it, leave it out to
 * dismiss it": a `Dialog` element that is merely `open={false}` still lays out
 * an empty box that takes flex space and swallows presses (ADR 0032 §4, the
 * issue #83 root-canvas measurement). So a closed dialog is not mounted at all,
 * and a window with a dozen dialogs keeps its canvas height.
 */
export function Dialog(props: DialogProps) {
  return (
    <If when={props.open}>
      <BaseDialog
        open={props.open}
        onOpenChange={(event) => props.onOpenChange(event.open)}
        accessibilityLabel={props.title}
        accessibilityDescription={props.description}
        animation="fade"
        testID={props.testID}
        // The desktops do not dim the window behind a dialog: its border and
        // shadow set it apart. Phones dim through the overlay scrim token.
        backdropClass={platform.desktop ? "bg-transparent" : "bg-overlay-surface"}
        class={dialogClass(props)}
      >
        <If when={props.headerless !== true}>
          <View class="gap-1.5">
            <Text role="header" class="text-base font-semibold text-popover-foreground">
              {props.title}
            </Text>
            <If when={props.description}>
              <Text class="text-sm text-muted-foreground">{props.description}</Text>
            </If>
          </View>
        </If>
        {props.children}
        <View class="flex-row justify-end gap-2">{props.footer}</View>
      </BaseDialog>
    </If>
  );
}
