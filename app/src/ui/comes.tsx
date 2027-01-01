import { type JSX, View } from "nsh";
import { appear } from "./motion";

/** What is in it is softly there as soon as it is made. */
export function Comes(props: { class?: string; children: JSX.Element }) {
  return (
    <View class={props.class} style={appear()}>
      {props.children}
    </View>
  );
}
