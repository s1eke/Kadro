// Controls that hold a value: a switch, a slider, a choice between a few.
import { type JSX, platform, Text, View } from "nsh";
import { Radio, RadioGroup, Slider as BaseSlider, Switch as BaseSwitch } from "nsh/base";
import { RING } from "./button";

export function Switch(props: { on: boolean; onChange: (on: boolean) => void; label: string; disabled?: boolean }) {
  return (
    <BaseSwitch
      checked={props.on}
      disabled={props.disabled}
      accessibilityLabel={props.label}
      hitSlop={platform.desktop ? 4 : 10}
      class={`rounded-full disabled:opacity-45 ${RING}`}
      trackClass={`justify-center rounded-full bg-input p-0.5 transition-colors duration-150 checked:bg-foreground ${
        platform.desktop ? "h-5 w-9" : "h-7 w-12"
      }`}
      thumbClass={`rounded-full bg-white shadow-sm transition duration-150 ease-settle checked:bg-background ${
        platform.desktop ? "size-4 checked:translate-x-4" : "size-6 checked:translate-x-5"
      }`}
      onChange={(event) => props.onChange(event.checked)}
    />
  );
}

export function Slider(props: {
  value: number;
  min: number;
  max: number;
  step?: number;
  label: string;
  disabled?: boolean;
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
      indicatorClass="h-1 rounded-full bg-input"
      rangeClass="rounded-full bg-foreground"
      thumbClass={`rounded-full bg-foreground shadow-sm transition-transform duration-100 hover:scale-110 active:scale-110 ${RING} ${
        platform.desktop ? "size-3" : "size-5"
      }`}
      onChange={(event) => props.onChange(event.value as number)}
      onChangeEnd={(event) => props.onEnd?.(event.value as number)}
    />
  );
}

/** One of a few values, side by side. */
export function Choice<T extends string | number>(props: {
  value: T;
  of: { value: T; text: string }[];
  label: string;
  onChange: (value: T) => void;
  class?: string;
}) {
  return (
    <RadioGroup
      axis="horizontal"
      accessibilityLabel={props.label}
      class={`flex-row gap-0.5 rounded-control bg-secondary p-0.5 ${props.class ?? ""}`}
    >
      <Each of={props.of} key={(choice) => choice.value}>
        {(choice) => (
          <Radio
            checked={props.value === choice().value}
            onChange={() => props.onChange(choice().value)}
            class={`group h-[calc(var(--control)-4px)] grow items-center justify-center rounded-[5px] px-3 transition-colors duration-100 hover:bg-hover checked:bg-chosen checked:shadow-xs ${RING}`}
          >
            <Text class="line-clamp-1 text-body text-muted-foreground group-checked:font-medium group-checked:text-foreground">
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
  /** Pressing the words does what the control does. */
  onPress?: () => void;
}) {
  return (
    <View
      class={`min-h-(--row) gap-x-6 gap-y-2 py-2 ${props.stacked ? "" : "flex-row items-center"}`}
      focusable={props.onPress ? false : undefined}
      onPress={props.onPress && (() => props.onPress!())}
    >
      <View class={props.stacked ? "" : "min-w-0 flex-1"}>
        <Text class="text-body text-foreground">{props.title}</Text>
        <If when={props.note}>
          <Text class="text-label text-muted-foreground">{props.note}</Text>
        </If>
      </View>
      {props.children}
    </View>
  );
}
