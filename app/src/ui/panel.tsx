// A panel of controls: next to its button on desktops, a sheet on phones.
import { type JSX, Text, View } from "nsh";
import { Popover, Sheet } from "nsh/base";
import { touch } from "../nav";
import { aboveBar, popup, SURFACE } from "./menu";

export function Panel(props: {
  open: boolean;
  onChange: (open: boolean) => void;
  title: string;
  /** What opens it: a `Trigger`. */
  trigger: JSX.Element;
  align?: "start" | "center" | "end";
  placement?: "top" | "bottom";
  /** Its width beside the button. */
  class?: string;
  children: JSX.Element;
}) {
  if (touch) {
    return (
      <>
        <View accessible role="button" accessibilityLabel={props.title} onPress={() => props.onChange(!props.open)}>
          {props.trigger}
        </View>
        <Sheet
          open={props.open}
          closeOnSwipe
          grabber
          grabberClass="mt-2 h-1 w-9 self-center rounded-full bg-input"
          accessibilityLabel={props.title}
          backdropClass="bg-scrim"
          popupClass="max-h-[85%] rounded-t-panel bg-popover px-4"
          popupStyle={aboveBar(16)}
          onOpenChange={(event) => props.onChange(event.open)}
        >
          <Text class="pb-3 pt-2 text-heading font-semibold text-popover-foreground">{props.title}</Text>
          {props.children}
        </Sheet>
      </>
    );
  }
  return (
    <Popover
      open={props.open}
      onOpenChange={(event) => props.onChange(event.open)}
      trigger={props.trigger}
      placement={props.placement ?? "bottom"}
      align={props.align ?? "center"}
      offset={8}
      margin={8}
      popupClass={`rounded-panel p-4 ${SURFACE} transition duration-150 ease-settle ${props.class ?? "w-80"}`}
      popupStartingClass="translate-y-1 opacity-0"
      popupEndingClass={popup.popupEndingClass}
    >
      <View role="dialog" accessibilityLabel={props.title}>
        {props.children}
      </View>
    </Popover>
  );
}
