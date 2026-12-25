import type { InputRef, ViewRef } from "nsh";
import { signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { motion } from "./motion";

export interface FieldProps {
  /** The visible label; also the input's `accessibilityLabel`. */
  label: string;
  /** The value (controlled): the app owns it. */
  value: string;
  /** The user changed the text. The base handler's one-object payload. */
  onChange: (event: { value: string }) => void;
  /** An error, shown once the app has checked the value. */
  error?: string | null;
  /** Help text under the field, shown when there is no error. */
  help?: string;
  /** More than one line (a note or a body). */
  multiline?: boolean;
  /** Masked text (a password). */
  masked?: boolean;
  /** What the return key does: focus the next field or submit. */
  returnKeyType?: "next" | "done";
  /** The return key was pressed. The base handler's one-object payload. */
  onSubmit?: (event: { text: string }) => void;
  /** Takes the input's ref. */
  ref?: (input: InputRef) => void;
}

/**
 * The app's labelled text field: a visible label above a styled `Input`,
 * its help or error line under it. Validation happens on submit in the
 * feature; the error line marks the field invalid for screen readers.
 */
export function Field(props: FieldProps) {
  const line = signal<ViewRef | undefined>(undefined);
  const message = () => props.error ?? props.help;
  return (
    <View class="gap-1.5">
      <Text class="text-sm font-medium text-foreground">{props.label}</Text>
      <Input
        ref={props.ref}
        value={props.value}
        onChange={props.onChange}
        onSubmit={props.onSubmit}
        accessibilityLabel={props.label}
        accessibilityState={{ invalid: !!props.error }}
        accessibilityDescribedBy={message() ? line() ?? null : null}
        multiline={props.multiline}
        masked={props.masked}
        returnKeyType={props.returnKeyType}
        class={`rounded-(--radius) border px-3 py-1.5 text-sm text-foreground transition-colors duration-[${motion.instant}ms] ease-out motion-reduce:transition-none ${
          props.multiline ? "min-h-24" : "h-8"
        } ${props.error ? "border-destructive" : "border-input focus-visible:border-ring"}`}
      />
      <If when={message()}>
        <Text ref={line} class={`text-xs ${props.error ? "text-destructive" : "text-muted-foreground"}`}>
          {message()}
        </Text>
      </If>
    </View>
  );
}
