// A list to choose one of: the subtitles of a video, or its sounds.
import { type Bounds, Scroll, type ScrollRef, Text, View } from "nsh";
import { RING } from "../ui/button";
import { Icon } from "../ui/icon";
import { TINT } from "../ui/motion";
import { FADED } from "../ui/page";

export interface TrackRow {
  key: string | number;
  text: string;
  note?: string;
  on: boolean;
  /** It is there, and cannot be chosen. */
  disabled?: boolean;
  run: () => void;
}

export function TrackList(props: { label: string; rows: readonly TrackRow[] }) {
  let list: ScrollRef | undefined;
  /** How high the list is, and where in it the chosen one is. */
  let room = 0;
  let chosen: Bounds | undefined;
  let brought = false;
  /** When the panel opens the chosen one is in view. After that the list stays where it is. */
  const bring = () => {
    if (brought || !chosen || room === 0) return;
    brought = true;
    const { origin, size } = chosen;
    if (origin.y + size.height > room) list?.scrollTo({ y: origin.y - (room - size.height) / 2, animated: false });
  };
  return (
    <Scroll
      ref={(node) => (list = node)}
      class="max-h-52 min-h-20 shrink grow-0"
      fadingEdgeLength={FADED}
      onLayout={({ bounds }) => {
        room = bounds.size.height;
        bring();
      }}
    >
      <View role="radiogroup" accessibilityLabel={props.label} class="gap-0.5">
        <Each of={props.rows} key={(row) => row.key}>
          {(row) => (
            <Row
              row={row()}
              onPlace={(bounds) => {
                chosen = bounds;
                bring();
              }}
            />
          )}
        </Each>
      </View>
    </Scroll>
  );
}

function Row(props: { row: TrackRow; onPlace: (bounds: Bounds) => void }) {
  return (
    <View
      onLayout={({ bounds }) => {
        if (props.row.on) props.onPlace(bounds);
      }}
      role="radio"
      accessibilityLabel={props.row.text}
      accessibilityState={{ checked: props.row.on }}
      disabled={props.row.disabled}
      class={`min-h-(--control) flex-row items-center gap-2 rounded-control px-2 py-1 hover:bg-hover active:bg-press disabled:opacity-45 ${TINT} ${RING}`}
      onPress={() => props.row.run()}
    >
      <View class="w-4">
        <If when={props.row.on}>
          <Icon name="check" class="size-4" />
        </If>
      </View>
      <View class="min-w-0 flex-1">
        <Text class={`line-clamp-1 text-body text-popover-foreground ${props.row.on ? "font-medium" : ""}`}>
          {props.row.text}
        </Text>
        <If when={props.row.note}>
          <Text class="line-clamp-1 text-label text-muted-foreground">{props.row.note}</Text>
        </If>
      </View>
    </View>
  );
}
