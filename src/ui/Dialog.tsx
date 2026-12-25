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
}

/**
 * The app's dialog: a `nsh/base` `Dialog` with a title, description, body
 * and footer of actions, styled from tokens. Escape and a backdrop press
 * close it (the base defaults); `open` must be kept in sync in
 * `onOpenChange`.
 */
export function Dialog(props: DialogProps) {
  return (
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
      class={`m-auto w-96 max-w-full gap-4 rounded-(--radius) border border-border bg-popover p-5 shadow-lg transition-colors duration-[${motion.fast}ms] ease-out motion-reduce:transition-none`}
    >
      <View class="gap-1.5">
        <Text role="header" class="text-base font-semibold text-popover-foreground">
          {props.title}
        </Text>
        <If when={props.description}>
          <Text class="text-sm text-muted-foreground">{props.description}</Text>
        </If>
      </View>
      {props.children}
      <View class="flex-row justify-end gap-2">{props.footer}</View>
    </BaseDialog>
  );
}
