import { type JSX, Text, View, type ViewRef } from "nsh";
import { Button as Base, Tooltip } from "nsh/base";
import { keyboardOn } from "../nav";
import { Icon, type IconName } from "./icon";
import { Keys } from "./keys";

export type ButtonKind = "primary" | "secondary" | "ghost" | "danger";
export type ButtonSize = "sm" | "md" | "lg";

const KINDS: Record<ButtonKind, string> = {
  primary: "bg-primary text-primary-foreground hover:bg-primary-hover active:bg-primary-press",
  secondary:
    "bg-secondary text-secondary-foreground hover:bg-secondary-hover active:bg-secondary-press aria-expanded:bg-secondary-press",
  ghost: "text-foreground hover:bg-hover active:bg-press aria-expanded:bg-press",
  danger: "bg-danger-tint text-destructive hover:bg-danger-press active:bg-danger-press",
};

/** A focus ring outside of a control's edge. */
export const RING = "outline-offset-2 focus-visible:outline-2 focus-visible:outline-ring";

export interface ButtonLook {
  kind?: ButtonKind;
  size?: ButtonSize;
  icon?: IconName;
  /** What it says. Without it the button is a square with its icon. */
  text?: string;
  /** What an icon does, for its tooltip and screen readers. */
  label?: string;
  /** Its shortcut, as `keymap` spells it. */
  keys?: string;
  /** On, for a button that switches something. */
  on?: boolean;
  class?: string;
  testID?: string;
}

const SIZES: Record<ButtonSize, { box: string; words: string }> = {
  sm: { box: "size-(--control-sm)", words: "h-(--control-sm) px-2.5 text-label font-medium" },
  md: { box: "size-(--control)", words: "h-(--control) px-3 text-body font-medium" },
  lg: { box: "size-10", words: "h-10 px-4 text-heading font-medium" },
};

function look(props: ButtonLook): string {
  const size = SIZES[props.size ?? "md"];
  return [
    "shrink-0 flex-row items-center justify-center gap-1.5 rounded-control transition duration-100 active:scale-97 disabled:opacity-45",
    RING,
    props.text ? size.words : size.box,
    KINDS[props.kind ?? "secondary"],
    props.on ? "bg-accent" : "",
    props.class ?? "",
  ].join(" ");
}

function Face(props: ButtonLook) {
  return (
    <>
      <If when={props.icon}>
        {(name) => <Icon name={name()} class={props.size === "lg" ? "size-5" : ""} />}
      </If>
      <If when={props.text}>
        <Text class="line-clamp-1">{props.text}</Text>
      </If>
    </>
  );
}

function hint(props: ButtonLook): JSX.Element {
  return props.label && !props.text ? <Tip text={props.label} keys={props.keys} /> : undefined;
}

export interface ButtonProps extends ButtonLook {
  disabled?: boolean;
  /** It leads to another page. The keyboard comes back to it from there. */
  leads?: boolean;
  ref?: (view: ViewRef) => void;
  onPress?: () => void;
}

export function Button(props: ButtonProps) {
  let button: ViewRef | undefined;
  const here = () => props.leads && keyboardOn(button);
  return (
    <Base
      ref={(view) => {
        button = view;
        props.ref?.(view);
      }}
      testID={props.testID}
      class={look(props)}
      disabled={props.disabled}
      accessibilityLabel={props.label ?? props.text}
      accessibilityState={props.on === undefined ? undefined : { pressed: props.on }}
      tooltip={hint(props)}
      onFocusIn={here}
      onPress={() => {
        here();
        props.onPress?.();
      }}
    >
      <Face {...props} />
    </Base>
  );
}

/** What looks like a button and opens a menu or a panel: their `trigger`. */
export function Trigger(props: ButtonLook) {
  return (
    <View
      testID={props.testID}
      role="button"
      class={look(props)}
      accessibilityLabel={props.label ?? props.text}
      tooltip={hint(props)}
    >
      <Face {...props} />
    </View>
  );
}

/** The bubble that names a control. */
export function Tip(props: { text: string; keys?: string; placement?: "top" | "bottom" | "right" }) {
  return (
    <Tooltip
      placement={props.placement ?? "bottom"}
      offset={6}
      class="flex-row items-center gap-2 rounded-control border border-border bg-popover px-2 py-1 shadow-md transition-opacity duration-100"
      startingClass="opacity-0"
      endingClass="opacity-0"
    >
      <Text class="text-label text-popover-foreground">{props.text}</Text>
      <If when={props.keys}>{(keys) => <Keys keys={keys()} />}</If>
    </Tooltip>
  );
}
