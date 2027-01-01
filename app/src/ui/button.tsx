import { type JSX, Text, View, type ViewRef } from "nsh";
import { Button as Base, Tooltip } from "nsh/base";
import { keyboardOn, touch } from "../nav";
import { type IconName, TurningIcon } from "./icon";
import { Keys } from "./keys";
import { FADE, PRESS, PRESS_ROUND } from "./motion";

/**
 * `white`, `veil` and `bare` stand on a picture, whatever the theme: the one thing to do there, the rest, and what has
 * no ground until it is pointed at. `shade` does too, where nothing darkens the picture beneath it.
 */
export type ButtonKind =
  | "primary" | "secondary" | "ghost" | "quiet" | "danger"
  | "white" | "veil" | "bare" | "shade";
/** `xl` is the one that plays, over a film. */
export type ButtonSize = "sm" | "md" | "lg" | "xl";

const KINDS: Record<ButtonKind, string> = {
  primary: "bg-primary text-primary-foreground hover:bg-primary-hover active:bg-primary-press",
  secondary:
    "bg-secondary text-secondary-foreground hover:bg-secondary-hover active:bg-secondary-press aria-expanded:bg-secondary-press",
  ghost: "text-foreground hover:bg-hover active:bg-press aria-expanded:bg-press",
  /** A ghost beside a title that is no louder than it. */
  quiet: "text-muted-foreground hover:bg-hover hover:text-foreground active:bg-press",
  danger: "bg-danger-tint text-destructive hover:bg-danger-press active:bg-danger-press",
  white: "bg-white text-black hover:bg-white/90 active:bg-white/80",
  veil: "bg-white/20 text-white hover:bg-white/30 active:bg-white/40 aria-expanded:bg-white/40",
  bare: "text-white hover:bg-white/12 active:bg-white/20 aria-expanded:bg-white/14",
  shade: "border border-white/15 bg-shade text-white hover:bg-black active:bg-black",
};

/** A focus ring outside of a control's edge. */
const ring = (colour: string) => `outline-offset-2 focus-visible:outline-2 ${colour}`;
export const RING = ring("focus-visible:outline-ring");
const RING_ON_PICTURE = ring("focus-visible:outline-white");

export interface ButtonLook {
  kind?: ButtonKind;
  size?: ButtonSize;
  icon?: IconName;
  /** What it says. Without it the button is round, with its icon. */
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

const SIZES: Record<ButtonSize, { round: string; pill: string; icon: string }> = {
  sm: { round: "size-(--control-sm)", pill: "h-(--control-sm) px-3 text-label font-medium", icon: "" },
  md: { round: "size-(--control)", pill: "h-(--control) px-[calc(var(--control)*0.45)] text-body font-medium", icon: "" },
  lg: {
    round: "size-(--control-lg)",
    pill: "h-(--control-lg) px-[calc(var(--control-lg)*0.5)] text-body font-semibold",
    icon: "size-[calc(var(--icon)+2px)]",
  },
  xl: { round: "size-(--control-xl)", pill: "h-(--control-xl) px-8 text-heading font-semibold", icon: "size-(--icon-xl)" },
};

/** How far beside it a finger still meets it: a small one is 36 high there, and a finger wants 44. */
const reach = (props: ButtonLook) => (touch && props.size === "sm" ? 4 : undefined);

function look(props: ButtonLook): string {
  const size = SIZES[props.size ?? "md"];
  const kind = props.kind ?? "secondary";
  const onPicture = kind === "white" || kind === "veil" || kind === "bare" || kind === "shade";
  return [
    "shrink-0 flex-row items-center justify-center gap-1.5 rounded-full disabled:opacity-45",
    onPicture ? RING_ON_PICTURE : RING,
    props.text ? `${size.pill} ${PRESS}` : `${size.round} ${PRESS_ROUND}`,
    KINDS[kind],
    props.on ? (onPicture ? "bg-white/14 hover:bg-white/20" : "bg-accent") : "",
    props.class ?? "",
  ].join(" ");
}

function Face(props: ButtonLook) {
  return (
    <>
      <If when={props.icon}>{(name) => <TurningIcon name={name()} class={SIZES[props.size ?? "md"].icon} />}</If>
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
  /** For the mouse alone: the keyboard and screen readers have a way of their own. */
  aside?: boolean;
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
      hitSlop={reach(props)}
      disabled={props.disabled}
      focusable={props.aside ? false : undefined}
      accessibilityElementsHidden={props.aside}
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
      hitSlop={reach(props)}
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
      class={`flex-row items-center gap-2 rounded-control border border-border bg-popover px-2.5 py-1.5 shadow-md ${FADE}`}
      startingClass="opacity-0"
      endingClass="opacity-0"
    >
      <Text class="text-label text-popover-foreground">{props.text}</Text>
      <If when={props.keys}>{(keys) => <Keys keys={keys()} />}</If>
    </Tooltip>
  );
}
