// The ends of a list in a panel, where that is of one colour (`Scrolls` in page.tsx has the same for pages).
import { type AnimatedValue, platform, View } from "nsh";
import { FADED } from "./page";

/** Whether NSH 0.12.0 draws all of a list aside for its `fadingEdgeLength`, in every frame. */
export const ASIDE = platform.os === "linux";

/** The panel once more, over the ends of its list: from point to point it lets through more of that. */
export function Ends(props: {
  /** How far the list is scrolled. */
  scrolled: AnimatedValue;
  /** How far it can be. */
  far: number;
}) {
  const shade = "pointer-events-none absolute inset-x-0 from-popover to-popover/0";
  return (
    <If when={props.far > 0}>
      <View
        testID="above"
        class={`top-0 bg-gradient-to-b ${shade}`}
        style={{
          height: FADED,
          opacity: props.scrolled.interpolate({ inputRange: [0, FADED], outputRange: [0, 1] }),
        }}
      />
      <View
        testID="below"
        class={`bottom-0 bg-gradient-to-t ${shade}`}
        style={{
          height: FADED,
          opacity: props.scrolled.interpolate({ inputRange: [props.far - FADED, props.far], outputRange: [1, 0] }),
        }}
      />
    </If>
  );
}
