// Controls that hold a value: a switch, a slider, a choice between a few.
import { type JSX, platform, Text, View } from "nsh";
import { Radio, RadioGroup, Slider as BaseSlider, Switch as BaseSwitch } from "nsh/base";
import { RING } from "./button";
import { SWAP, TINT } from "./motion";
import { useSeat } from "./seat";

export function Switch(props: { on: boolean; onChange: (on: boolean) => void; label: string; disabled?: boolean }) {
  return (
    <BaseSwitch
      checked={props.on}
      disabled={props.disabled}
      accessibilityLabel={props.label}
      hitSlop={platform.desktop ? 4 : 10}
      class={`rounded-full disabled:opacity-45 ${RING}`}
      trackClass={`justify-center rounded-full bg-input p-0.5 checked:bg-foreground ${TINT} ${
        platform.desktop ? "h-5 w-9" : "h-7 w-12"
      }`}
      thumbClass={`rounded-full bg-white shadow-sm checked:bg-background ${SWAP} ${
        platform.desktop ? "size-4 checked:translate-x-4" : "size-6 checked:translate-x-5"
      }`}
      onChange={(event) => props.onChange(event.checked)}
    />
  );
}

const UNSEEN = `scale-0 ${["group-hover:", "group-active:", "focus-visible:"].map((when) => `${when}scale-100`).join(" ")}`;

export function Slider(props: {
  value: number;
  min: number;
  max: number;
  step?: number;
  label: string;
  disabled?: boolean;
  /** On a film: white, and without its thumb until it is pointed at. */
  quiet?: boolean;
  class?: string;
  onChange: (value: number) => void;
  onEnd?: (value: number) => void;
}) {
  return (
    <BaseSlider
      value={props.value}
      min={props.min}
      max={props.max}
      step={props.step ?? 0}
      disabled={props.disabled}
      accessibilityLabel={props.label}
      class={`disabled:opacity-45 ${props.class ?? ""}`}
      trackClass="h-(--control-sm) justify-center"
      indicatorClass={`h-1 rounded-full ${props.quiet ? "bg-white/30" : "bg-track"}`}
      rangeClass={`rounded-full ${props.quiet ? "bg-white" : "bg-foreground"}`}
      thumbClass={`rounded-full shadow-sm motion-safe:hover:scale-115 motion-safe:active:scale-125 ${SWAP} ${RING} ${
        platform.desktop ? "size-3.5" : "size-6"
      } ${props.quiet ? `bg-white ${UNSEEN}` : "bg-foreground"}`}
      onChange={(event) => props.onChange(event.value as number)}
      onChangeEnd={(event) => props.onEnd?.(event.value as number)}
    />
  );
}

/** One of a few values, side by side. The ground of the one that is chosen slides to the next. */
export function Choice<T extends string | number>(props: {
  value: T;
  of: { value: T; text: string }[];
  label: string;
  onChange: (value: T) => void;
  class?: string;
}) {
  const { Seat, lay } = useSeat(() => props.value);
  return (
    <RadioGroup
      axis="horizontal"
      accessibilityLabel={props.label}
      class={`flex-row rounded-full bg-secondary p-0.5 ${props.class ?? ""}`}
    >
      <Seat class="rounded-full bg-chosen shadow-xs" />
      <Each of={props.of} key={(choice) => choice.value}>
        {(choice) => (
          <Radio
            checked={props.value === choice().value}
            onChange={() => props.onChange(choice().value)}
            onLayout={lay(choice().value)}
            class={`group h-[calc(var(--control)-4px)] grow items-center justify-center rounded-full px-3.5 ${RING}`}
          >
            <Text
              class={`line-clamp-1 text-body font-medium text-muted-foreground group-hover:text-foreground group-checked:text-foreground ${TINT}`}
            >
              {choice().text}
            </Text>
          </Radio>
        )}
      </Each>
    </RadioGroup>
  );
}

/** A line of a form or of the settings: what it is, and its control at the end. */
export function Line(props: {
  title: string;
  note?: string;
  children?: JSX.Element;
  stacked?: boolean;
  /** Where the control would leave too little room for the words, it goes below them. */
  wraps?: boolean;
  class?: string;
  /** Pressing the words does what the control does. */
  onPress?: () => void;
}) {
  return (
    <View
      class={`min-h-(--row) gap-x-6 gap-y-2 py-2 ${props.stacked ? "" : "flex-row items-center"} ${
        props.wraps ? "flex-wrap content-center justify-end" : ""
      } ${props.class ?? ""}`}
      focusable={props.onPress ? false : undefined}
      onPress={props.onPress && (() => props.onPress!())}
    >
      <View class={props.stacked ? "" : `flex-1 ${!props.wraps ? "min-w-0" : props.note ? "min-w-40" : "min-w-28"}`}>
        <Text class="text-body text-foreground">{props.title}</Text>
        <If when={props.note}>
          <Text class="text-label text-muted-foreground">{props.note}</Text>
        </If>
      </View>
      {props.children}
    </View>
  );
}
