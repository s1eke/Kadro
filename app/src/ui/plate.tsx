// A folder or a server: an icon and a name on a plate, among the cards or on its own (DESIGN.md, 牌子).
import { Text, View, type ViewRef } from "nsh";
import { keyboardOn } from "../nav";
import { labelOf } from "../store/format";
import { Icon, type IconName } from "./icon";
import { ContextMenu, type Entry } from "./menu";
import { PRESS, TINT } from "./motion";
import { isSecond } from "./pointer";
import { Viewfinder } from "./viewfinder";

export interface PlateProps {
  icon: IconName;
  title: string;
  /** Beneath the title: where it is. */
  note?: string;
  entries?: () => Entry[];
  ref?: (view: ViewRef) => void;
  onPress?: () => void;
}

export function Plate(props: PlateProps) {
  let plate: ViewRef | undefined;
  return (
    <ContextMenu entries={() => props.entries?.() ?? []} disabled={!props.entries} of={() => plate}>
      <View
        ref={(view) => {
          plate = view;
          props.ref?.(view);
        }}
        role="button"
        accessibilityLabel={labelOf(props.title, props.note)}
        class={`group min-h-14 flex-row items-center gap-3 rounded-frame border border-line bg-card px-3.5 py-[5px] outline-none ${PRESS}`}
        onFocus={() => keyboardOn(plate)}
        onPress={(event) => {
          if (isSecond(event)) return;
          keyboardOn(plate);
          props.onPress?.();
        }}
      >
        {/* Pointed at it has the viewfinder alone: on light pages a darker plate would be as grey as the page. */}
        <View class={`absolute inset-0 rounded-frame group-active:bg-press ${TINT}`} />
        <Icon name={props.icon} class={`tint-muted-foreground group-hover:tint-foreground ${TINT}`} />
        <View class="min-w-0 flex-1">
          {/* Two lines of it are as high as one and the note. */}
          <Text class={`${props.note ? "line-clamp-1" : "line-clamp-2"} text-body font-medium text-foreground`}>
            {props.title}
          </Text>
          <If when={props.note}>
            <Text class="line-clamp-1 text-label text-muted-foreground">{props.note}</Text>
          </If>
        </View>
        <Viewfinder />
      </View>
    </ContextMenu>
  );
}
