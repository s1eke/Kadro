import { createMotion, Image, untracked, View } from "nsh";
import { icons, type IconName } from "./icons";
import { MS, SETTLE, SWAP, useTurns } from "./motion";

export type { IconName };

/**
 * One of the app's icons, in the colour of the text around it. It is as large
 * as the theme says; `class` may give another size (`size-5`) or colour
 * (`tint-mark`).
 */
export function Icon(props: { name: IconName; class?: string }) {
  return (
    <Image
      src={icons[props.name]}
      fadeDuration={0}
      class={`size-(--icon) shrink-0 tint-current ${props.class ?? ""}`}
    />
  );
}

/** An icon that changes with what it stands for, such as play and pause: the old one shrinks away, the new one grows. */
export function TurningIcon(props: { name: IconName; class?: string }) {
  const layers = useTurns(() => props.name, MS.swap);
  return (
    <View class={`size-(--icon) shrink-0 ${props.class ?? ""}`}>
      <Each of={layers()} key={(one) => one.turn}>
        {(one, index) => (
          <Layer name={one().it} class={props.class} grows={one().turn > 0} gone={index() < layers().length - 1} />
        )}
      </Each>
    </View>
  );
}

function Layer(props: { name: IconName; class?: string; grows: boolean; gone: boolean }) {
  const growing = untracked(() => props.grows)
    ? createMotion({ enter: { keyframes: { opacity: [0, 1], scale: [0.5, 1] }, duration: MS.swap, easing: SETTLE } }).style
    : undefined;
  return (
    <View class={`absolute inset-0 ${SWAP} ${props.gone ? "scale-50 opacity-0" : ""}`}>
      <View style={growing}>
        <Icon name={props.name} class={props.class} />
      </View>
    </View>
  );
}
