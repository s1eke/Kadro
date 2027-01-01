import { Text, View, type ViewRef } from "nsh";
import { keyboardOn } from "../nav";
import { labelOf } from "../store/format";
import { Icon } from "./icon";
import { GROUP_PRESS } from "./motion";
import { Seen, Shade, Still } from "./picture";
import { Viewfinder } from "./viewfinder";

export interface CardProps {
  /** The path of its picture. */
  still: string | null | undefined;
  title: string;
  /** The picture is being fetched. */
  loading?: boolean;
  /** The picture it grows into, or came from. */
  shared?: string;
  /** Beneath the title. */
  note?: string;
  /** How long it plays. */
  length?: string;
  /** How much was seen, 0 to 1. */
  seen?: number | null;
  finished?: boolean;
  remote?: boolean;
  /** How wide it is. Its picture is 16 : 9. */
  width?: number;
  /** For screen readers, in place of title and note. */
  label?: string;
  /** What is around it has a viewfinder for all of its cards. */
  unframed?: boolean;
  ref?: (view: ViewRef) => void;
  /** The pointer came, or the keyboard. */
  onPoint?: () => void;
  onPress?: () => void;
}

/** A video: its picture, and below it what it is called. */
export function Card(props: CardProps) {
  const width = () => props.width ?? 228;
  const begun = () => (props.finished ? null : props.seen);
  let card: ViewRef | undefined;
  return (
    <View
      ref={(view) => {
        card = view;
        props.ref?.(view);
      }}
      class="group outline-none"
      style={{ width: width() }}
      role="button"
      accessibilityLabel={props.label ?? labelOf(props.title, props.note)}
      onFocus={() => {
        keyboardOn(card);
        props.onPoint?.();
      }}
      onMouseEnter={() => props.onPoint?.()}
      onPress={() => {
        keyboardOn(card);
        props.onPress?.();
      }}
    >
      <View style={{ height: Math.round((width() * 9) / 16) }}>
        <View class={`flex-1 ${GROUP_PRESS}`}>
          <Still
            lively
            src={props.still}
            title={props.title}
            loading={props.loading}
            shared={props.shared}
            class="flex-1 rounded-frame"
          />
          <View class="pointer-events-none absolute inset-0 overflow-hidden rounded-frame">
            <If when={begun()}>
              {(part) => (
                <>
                  <Shade of="bar" />
                  <Seen part={part()} class="absolute inset-x-2.5 bottom-2.5" />
                </>
              )}
            </If>
            <If when={!props.finished && !begun() && (props.length || props.remote)}>
              <Shade of="words" />
              <View class="absolute bottom-2 right-2.5 flex-row items-center gap-1.5">
                <If when={props.remote}>
                  <Icon name="cloud" class="size-3.5 tint-white" />
                </If>
                <Text allowFontScaling={false} class="font-mono text-code text-white">
                  {props.length ?? ""}
                </Text>
              </View>
            </If>
            <If when={props.finished}>
              <View class="absolute right-2 top-2 size-5 items-center justify-center rounded-full bg-seen">
                <Icon name="check" class="size-3 tint-black" />
              </View>
            </If>
          </View>
        </View>
        <If when={!props.unframed}>
          <Viewfinder />
        </If>
      </View>
      <Text class="line-clamp-1 pt-2.5 text-body font-medium text-foreground">{props.title}</Text>
      <If when={props.note}>
        <Text class="line-clamp-1 text-label text-muted-foreground">{props.note}</Text>
      </If>
    </View>
  );
}
