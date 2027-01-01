import { View } from "nsh";
import { FRAMED } from "./motion";

const MARK = "absolute size-[22px] border-foreground";
/** Its corners run along those of the picture. */
const ROUND = { frame: "[calc(var(--radius-frame)+6px)]", hero: "[calc(var(--radius-hero)+6px)]" };

/**
 * The marks of a viewfinder, 6 points outside of a picture, so that they cover nothing of it (DESIGN.md, 取景框). They
 * close in with the pointer or the keyboard on the `group` around them: for the keyboard they are the focus. Or they
 * stay, for what is `shown`.
 */
export function Viewfinder(props: { shown?: boolean; of?: keyof typeof ROUND; class?: string }) {
  const round = () => ROUND[props.of ?? "frame"];
  return (
    <View class={`pointer-events-none absolute -inset-1.5 ${props.shown ? "" : FRAMED} ${props.class ?? ""}`}>
      <View class={`${MARK} left-0 top-0 border-l-2 border-t-2 rounded-tl-${round()}`} />
      <View class={`${MARK} right-0 top-0 border-r-2 border-t-2 rounded-tr-${round()}`} />
      <View class={`${MARK} bottom-0 left-0 border-b-2 border-l-2 rounded-bl-${round()}`} />
      <View class={`${MARK} bottom-0 right-0 border-b-2 border-r-2 rounded-br-${round()}`} />
    </View>
  );
}
