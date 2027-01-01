import type { Media } from "kadro-native";
import { cleanup, type JSX, type MouseEvent, Text, View, type ViewRef } from "nsh";
import { keyboardOn } from "../nav";
import { labelOf } from "../store/format";
import { Icon } from "./icon";
import { GROUP_PRESS, MS } from "./motion";
import { bare, Seen, Shade, Still } from "./picture";
import { broughtTo } from "./pointer";
import { outOf, Stack } from "./stack";
import { Viewfinder } from "./viewfinder";

export interface CardProps {
  /** The path of its picture. */
  still?: string | null;
  /** It is a playlist: the first films in it, in place of one picture. */
  films?: readonly Media[];
  title: string;
  /** The picture is being fetched. */
  loading?: boolean;
  /** The picture it grows into, or came from. */
  shared?: string;
  /** Which of the groups of pictures on its page it is in. */
  group?: string;
  /** Beneath the title. */
  note?: string;
  /** How long it plays. */
  length?: string;
  /** How much was seen, 0 to 1. */
  seen?: number | null;
  finished?: boolean;
  remote?: boolean;
  /** How wide it is. */
  width?: number;
  /** For screen readers, in place of title and note. */
  label?: string;
  /** What is around it has a viewfinder for all of its cards. */
  unframed?: boolean;
  /** It is the large one of a page, there from the start. */
  leads?: boolean;
  ref?: (view: ViewRef) => void;
  /** The pointer rests on it, or the keyboard came to it. */
  onRest?: () => void;
  /** The keyboard came to it. */
  onFocus?: () => void;
  onPress?: () => void;
}

/** How high the picture is on a card of that width. */
export const pictureHeight = (width: number) => Math.round((width * 9) / 16);
/** The same of a large card. Its words lie on the picture, and want some room. */
export const largeHeight = (width: number) => Math.round(width * 0.68);

/** The room above the first of a stack for those behind it, once they are out as far as they come. */
const STACKED = 21;

/** What every card is: one button, which says when somebody looks at it. */
function Pressed(props: { card: CardProps; width: number; children: JSX.Element }) {
  const { card } = props;
  let view: ViewRef | undefined;
  let rest: ReturnType<typeof setTimeout> | undefined;
  const begin = ({ pagePosition }: MouseEvent) => {
    if (rest === undefined && broughtTo(pagePosition)) rest = setTimeout(() => card.onRest?.(), MS.rest);
  };
  const end = () => {
    clearTimeout(rest);
    rest = undefined;
  };
  cleanup(end);
  return (
    <View
      ref={(node) => {
        view = node;
        card.ref?.(node);
      }}
      class="group outline-none"
      style={{ width: props.width }}
      role="button"
      accessibilityLabel={card.label ?? labelOf(card.title, card.note)}
      onFocus={() => {
        keyboardOn(view);
        card.onFocus?.();
        card.onRest?.();
      }}
      onMouseEnter={begin}
      onMouseMove={begin}
      onMouseLeave={end}
      onPress={() => {
        keyboardOn(view);
        card.onPress?.();
      }}
    >
      {props.children}
    </View>
  );
}

/** A video: its picture, and below it what it is called. */
export function Card(props: CardProps) {
  const width = () => props.width ?? 228;
  const begun = () => (props.finished ? null : props.seen);
  const played = () => !!props.finished || !!begun();
  /** How far others look out above its picture. */
  const out = () => outOf(props.films ?? []);
  return (
    <Pressed card={props} width={width()}>
      {/* The pictures of all lists stand in one line, whether there is another behind them or not. */}
      <View style={{ height: pictureHeight(width()), marginTop: props.films ? STACKED : 0 }}>
        <View class={`flex-1 ${GROUP_PRESS}`}>
          <If
            when={props.films}
            else={
              <Still
                lively
                src={props.still}
                title={props.title}
                loading={props.loading}
                shared={props.shared}
                group={props.group}
                class="flex-1 rounded-frame"
              />
            }
          >
            {(films) => <Stack films={films()} />}
          </If>
          <View
            class={`pointer-events-none absolute inset-0 overflow-hidden rounded-frame ${bare(props.shared, props.group)}`}
          >
            <If when={begun()}>
              {(part) => (
                <>
                  <Shade of="bar" />
                  <Seen part={part()} class="absolute inset-x-2.5 bottom-2.5" />
                </>
              )}
            </If>
            <If when={!played() && (props.length || props.remote)}>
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
          <View class="pointer-events-none absolute inset-0" style={{ top: out() && -STACKED }}>
            <Viewfinder />
          </View>
        </If>
      </View>
      <Text class="line-clamp-1 pt-2.5 text-body font-medium text-foreground">{props.title}</Text>
      <If when={props.note}>
        <View class="flex-row items-center gap-1.5">
          {/* Once it was played there is no length for it to stand at. */}
          <If when={props.remote && played()}>
            <Icon name="cloud" class="size-3.5 tint-muted-foreground" />
          </If>
          <Text class="line-clamp-1 min-w-0 flex-1 text-label text-muted-foreground">{props.note}</Text>
        </View>
      </If>
    </Pressed>
  );
}

/** How much there is left of it, or how long it plays, on a large picture. A cloud says that it comes from the network. */
export function Note(props: { remote?: boolean; children: string }) {
  return (
    <View class="shrink-0 flex-row items-center gap-1.5">
      <If when={props.remote}>
        <Icon name="cloud" class="size-3.5 tint-white/85" />
      </If>
      <Text class="line-clamp-1 text-label text-white/85">{props.children}</Text>
    </View>
  );
}

/** A video on a phone, as wide as the screen has room, with all there is to say on its picture. */
export function LargeCard(props: CardProps) {
  const width = () => props.width ?? 336;
  return (
    <Pressed card={props} width={width()}>
      <View style={{ height: largeHeight(width()) }}>
        <View class={`flex-1 ${GROUP_PRESS}`}>
          <Still
            plain
            leads={props.leads}
            src={props.still}
            title={props.title}
            loading={props.loading}
            shared={props.shared}
            group={props.group}
            class="flex-1 rounded-hero"
          />
          <View
            class={`pointer-events-none absolute inset-0 overflow-hidden rounded-hero ${bare(props.shared, props.group)}`}
          >
            <Shade of="title" />
            <View class="absolute inset-x-5 bottom-5 flex-row items-end gap-4">
              <View class="min-w-0 flex-1 gap-2.5">
                <Text class="line-clamp-2 text-title font-bold tracking-tight text-white">{props.title}</Text>
                <View class="h-(--text-label--line-height) flex-row items-center gap-2.5">
                  <If when={props.seen}>{(part) => <Seen part={part()} class="min-w-12 flex-1" />}</If>
                  <Note remote={props.remote}>{props.note ?? ""}</Note>
                </View>
              </View>
              <View class="size-(--control-lg) items-center justify-center rounded-full bg-white">
                <Icon name="play" class="tint-black" />
              </View>
            </View>
          </View>
        </View>
        <If when={!props.unframed}>
          <Viewfinder of="hero" />
        </If>
      </View>
    </Pressed>
  );
}
