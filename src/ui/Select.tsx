import type { JSX } from "nsh";
import { Text, View } from "nsh";
import { Select as BaseSelect, type SelectItem } from "nsh/base";
import { Icon } from "./Icon";
import { motion } from "./motion";

/** An item of the list, as `nsh/base` defines it: a `value`, its `title`,
 * optional `disabled` and an optional `group` heading. */
export type { SelectItem } from "nsh/base";

export interface SelectProps {
  /** The items, in order. */
  items: SelectItem[];
  /** The chosen item's `value`, `null` for none: the app owns it. */
  value: string | null;
  /** What the trigger says while nothing is chosen. */
  placeholder?: string;
  /** No presses, no keyboard focus. */
  disabled?: boolean;
  /** What screen readers call the choice (required: the trigger may hold
   * only the chosen title). */
  accessibilityLabel: string;
  /** A stable id for tests. */
  testID?: string;
  /** The caller's layout classes (width: give it `w-…`/`flex-1`). */
  class?: string;
  /** The user chose another item; the app sets `value` back. */
  onChange?: (event: { value: string | null }) => void;
}

/**
 * The app's select: a `nsh/base` `Select` with the trigger, popup, list,
 * rows and group headers styled (an unstyled select is invisible). The
 * popup grows out of its trigger and leaves the same way, faster.
 */
export function Select(props: SelectProps) {
  const chosen = () =>
    props.items.find((item) => item.value === props.value)?.title ?? null;
  return (
    <BaseSelect
      items={props.items}
      value={props.value}
      placeholder={props.placeholder}
      disabled={props.disabled}
      accessibilityLabel={props.accessibilityLabel}
      testID={props.testID}
      onChange={props.onChange}
      class={`w-44 ${props.class ?? ""}`}
      trigger={
        <View class={`h-8 w-full flex-row items-center justify-between gap-2 rounded-(--radius) border border-input bg-background px-3 transition-colors duration-[${motion.instant}ms] ease-out hover:bg-accent disabled:opacity-50 focus-visible:border-ring`}>
          <Text class="text-sm text-foreground">{chosen() ?? props.placeholder ?? ""}</Text>
          <Icon name="chevron-down" size={14} tone="muted-foreground" />
        </View>
      }
      popupClass={`rounded-(--radius) border border-border bg-popover p-1 shadow-lg transition-[opacity,transform] duration-[${motion.base}ms] ease-out motion-reduce:transition-none`}
      popupStartingClass={`origin-top opacity-0 scale-[${motion.enterScale}]`}
      popupEndingClass={`origin-top opacity-0 scale-[${motion.enterScale}]`}
      listClass="gap-0.5"
      itemClass="rounded-(--radius) px-2 py-1.5 text-sm text-popover-foreground focus:bg-accent focus:text-accent-foreground selected:bg-accent selected:text-accent-foreground disabled:opacity-50"
      groupClass="px-2 pb-0.5 pt-1.5 text-xs text-muted-foreground"
    />
  );
}
