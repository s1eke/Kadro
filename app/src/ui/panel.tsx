// A panel of controls: next to its button where there is room, a sheet on phones.
import { type JSX, Text, View } from "nsh";
import { Popover, Sheet } from "nsh/base";
import { roomy } from "../nav";
import { aboveBar, POPUP, SHEET, SURFACE, useCorner } from "./menu";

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
  const placement = () => props.placement ?? "bottom";
  const align = () => props.align ?? "center";
  const { corner, onPosition } = useCorner(() => ({ placement: placement(), align: align() }));
  return (
    <If
      when={roomy()}
      else={
        // In one view: on Android the sheet takes a place beside the button, closed too.
        <View>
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
            popupClass={`max-h-[85%] px-4 ${SHEET}`}
            popupStyle={aboveBar(16)}
            onOpenChange={(event) => props.onChange(event.open)}
          >
            <Text class="pb-3 pt-2 text-heading font-semibold text-popover-foreground">{props.title}</Text>
            {/* A phone on its side is low: what can scroll in there gives way. */}
            <View class="min-h-0 shrink">{props.children}</View>
          </Sheet>
        </View>
      }
    >
      <Popover
        open={props.open}
        onOpenChange={(event) => props.onChange(event.open)}
        trigger={props.trigger}
        {...POPUP}
        placement={placement()}
        align={align()}
        offset={8}
        popupClass={`p-4 ${SURFACE} ${corner()} ${props.class ?? "w-80"}`}
        onPosition={onPosition}
      >
        <View role="dialog" accessibilityLabel={props.title}>
          {props.children}
        </View>
      </Popover>
    </If>
  );
}
