// What stands in the middle of the film: the round buttons for thumbs, and the arc around them while it waits.
import { effect, type JSX, View, type ViewRef } from "nsh";
import { MS, SETTLE } from "../ui/motion";
import type { PlayerParts } from "./Controls";

/** Whether the round buttons are there. They leave the picture to a finger that looks for a place in the film. */
export const thumbs = ({ session, stage }: PlayerParts) => stage.shown() && session.scrub() === null;

/** `up` is how far above the middle it is all the same. It glides when that changes. */
export function Middle(props: { up: number; class: string; children?: JSX.Element }) {
  let view: ViewRef | undefined;
  effect(() => {
    props.up;
    view?.animateLayout({ type: "bezier", bezier: SETTLE, duration: MS.swap });
  });
  return (
    <View
      ref={(node) => (view = node)}
      class={`absolute inset-x-0 ${props.class}`}
      style={{ top: -props.up, bottom: props.up }}
    >
      {props.children}
    </View>
  );
}
