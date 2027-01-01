import { createAnimatedValue, effect, View } from "nsh";
import { DANCE, moves, MS } from "./motion";

/** Three bars on the picture of what plays. They dance with it, and stand still with it. `class` is their colour. */
export function Bars(props: { dance: boolean; class?: string }) {
  return (
    <View accessibilityElementsHidden class="h-4 flex-row items-end gap-[3px]">
      <Each of={DANCE}>
        {(bar) => {
          const high = createAnimatedValue(bar().rest);
          effect(() => {
            const { steps, ms: duration, rest } = bar();
            // So small a motion looks the same at half the rate, and lets the screen rest in between.
            if (props.dance && moves()) void high.keyframes([...steps], { duration, easing: "easeInOut", iterations: "infinite", frameRate: 30 });
            else void high.timing(rest, { duration: moves() ? MS.swap : 0 });
          });
          return <View class={`h-full w-[3px] origin-bottom rounded-full ${props.class ?? "bg-white"}`} style={{ transform: [{ scaleY: high }] }} />;
        }}
      </Each>
    </View>
  );
}
