import { Image } from "nsh";
import { icons, type IconName } from "./icons";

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
