// The film: what makes Kadro look like itself (DESIGN.md, 胶片). Pictures lie
// on a black strip whose perforations let the page show through.
import {
  Canvas,
  createAnimatedValue,
  Easing,
  effect,
  Image,
  reduceMotion,
  Text,
  token,
  View,
  type ViewRef,
  type ViewStyle,
} from "nsh";
import { keyboardOn } from "../nav";
import { labelOf } from "../store/format";
import { retake } from "../store/library";
import { Icon } from "./icon";

/** From one perforation to the next, where nothing says otherwise. */
const PITCH = 21;

/**
 * A row of perforations, or a column of them. It holds `count` over its whole
 * length, or as many as fit, counted from the edge `from`.
 */
export function Holes(props: {
  count?: number;
  from?: "start" | "end";
  vertical?: boolean;
  class?: string;
}) {
  return (
    <Canvas
      class={`${props.vertical ? "w-2" : "h-2"} ${props.class ?? ""}`}
      draw={(cx, { width, height }) => {
        const length = props.vertical ? height : width;
        const pitch = props.count ? length / props.count : PITCH;
        const count = props.count ?? Math.floor(length / pitch) + 1;
        cx.fillStyle = token("film-hole");
        cx.beginPath();
        for (let n = 0; n < count; n++) {
          const middle = pitch * (n + 0.5);
          const at = (props.from === "end" ? length - middle : middle) - 6;
          if (at <= -12 || at >= length) continue;
          if (props.vertical) cx.roundRect(0, at, width, 12, 2);
          else cx.roundRect(at, 0, 12, height, 2);
        }
        cx.fill();
      }}
    />
  );
}

/** What stands on a frame without a picture: a film's countdown leader. */
export function Leader(props: { mark: string; sweeping?: boolean; class?: string }) {
  const turn = createAnimatedValue(0);
  const angle = turn.interpolate({
    inputRange: [0, 1],
    outputRange: [-Math.PI / 2, Math.PI * 1.5],
  });
  effect(() => {
    if (props.sweeping && !reduceMotion()) {
      turn.keyframes([0, 1], { duration: 1000, easing: Easing.linear, iterations: "infinite" });
    } else {
      turn.set(0);
    }
  });
  return (
    <Canvas
      class={`bg-film-frame ${props.class ?? ""}`}
      draw={(cx, { width, height }) => {
        const x = width / 2;
        const y = height / 2;
        const ink = token("film-ink");
        if (props.sweeping) {
          cx.globalAlpha = 0.24;
          cx.fillStyle = ink;
          cx.beginPath();
          cx.moveTo(x, y);
          cx.arc(x, y, Math.hypot(x, y), -Math.PI / 2, angle);
          cx.closePath();
          cx.fill();
        }
        cx.globalAlpha = 0.45;
        cx.strokeStyle = ink;
        cx.lineWidth = 1;
        cx.beginPath();
        cx.moveTo(x, 0);
        cx.lineTo(x, height);
        cx.moveTo(0, y);
        cx.lineTo(width, y);
        cx.stroke();
        for (const part of height < 60 ? [0.38] : [0.34, 0.41]) {
          cx.beginPath();
          cx.arc(x, y, height * part, 0, Math.PI * 2);
          cx.stroke();
        }
        // A disc under the character, so that no line runs through it.
        cx.globalAlpha = 1;
        cx.fillStyle = token("film-frame");
        cx.beginPath();
        cx.arc(x, y, height * 0.25, 0, Math.PI * 2);
        cx.fill();
        cx.fillStyle = ink;
        cx.font = `600 ${Math.round(height * (props.mark.length > 2 ? 0.2 : 0.3))}px system-ui`;
        cx.textAlign = "center";
        cx.textBaseline = "middle";
        cx.fillText(props.mark, x, y);
      }}
    />
  );
}

/** A picture out of a video, or the leader while there is none. */
export function Still(props: {
  /** The path of the picture. */
  src: string | null | undefined;
  /** What the leader shows: an episode's number, or a character. */
  mark: string;
  loading?: boolean;
  /** The picture it grows into, or came from. */
  shared?: string;
  class?: string;
}) {
  return (
    <View
      sharedElement={props.shared}
      class={`overflow-hidden rounded-frame bg-film-frame ${props.class ?? ""}`}
    >
      <If
        when={props.src}
        else={<Leader mark={props.mark} sweeping={props.loading} class="absolute inset-0" />}
      >
        {(src) => (
          <Image src={src()} class="absolute inset-0 object-cover" fadeDuration={120} onError={() => retake(src())} />
        )}
      </If>
    </View>
  );
}

/** The marks in a viewfinder's corners. They come with the pointer or the focus on the `group` around them. */
export function Corners(props: { shown?: boolean }) {
  const place = () =>
    `pointer-events-none absolute inset-2 transition duration-150 ease-settle motion-reduce:transition-opacity ${
      props.shown
        ? "opacity-100"
        : "scale-104 opacity-0 group-hover:scale-100 group-hover:opacity-100 group-focus-visible:scale-100 group-focus-visible:opacity-100"
    }`;
  const mark = "absolute size-4 border-white group-focus-visible:border-print";
  return (
    <View class={place()}>
      <View class={`${mark} left-0 top-0 border-l-2 border-t-2`} />
      <View class={`${mark} right-0 top-0 border-r-2 border-t-2`} />
      <View class={`${mark} bottom-0 left-0 border-b-2 border-l-2`} />
      <View class={`${mark} bottom-0 right-0 border-b-2 border-r-2`} />
    </View>
  );
}

/** How much of a video was seen, along the lower edge of its picture. */
export function Seen(props: { part: number; class?: string }) {
  return (
    <View class={`h-[3px] flex-row bg-black/55 ${props.class ?? ""}`}>
      <View class="bg-print" style={{ width: `${Math.min(100, Math.max(0, props.part * 100))}%` }} />
    </View>
  );
}

export interface FrameProps {
  still: string | null | undefined;
  mark: string;
  loading?: boolean;
  shared?: string;
  title: string;
  /** Beneath the title. */
  note?: string;
  /** The edge print: where it was left, and its length. */
  time?: string;
  length?: string;
  /** How much was seen, 0 to 1. */
  seen?: number | null;
  finished?: boolean;
  remote?: boolean;
  /** Its length on the film, the margins beside the picture included. */
  width?: number;
  /** For screen readers, in place of title and note. */
  label?: string;
  ref?: (view: ViewRef) => void;
  onPress?: () => void;
}

/** A length of film with one picture on it, and its title below. Side by side they make a strip. */
export function Frame(props: FrameProps) {
  const width = () => props.width ?? 252;
  const holes = () => Math.round(width() / PITCH);
  let frame: ViewRef | undefined;
  return (
    <View
      ref={(view) => {
        frame = view;
        props.ref?.(view);
      }}
      class="group"
      style={{ width: width() }}
      role="button"
      accessibilityLabel={props.label ?? labelOf(props.title, props.note)}
      onFocus={() => keyboardOn(frame)}
      onPress={() => {
        keyboardOn(frame);
        props.onPress?.();
      }}
    >
      <View class="gap-[5px] bg-film pb-1 pt-[5px]">
        <Holes count={holes()} />
        <View
          class="mx-1.5 group-active:opacity-80"
          style={{ height: Math.round(((width() - 12) * 9) / 16) }}
        >
          <Still
            src={props.still}
            mark={props.mark}
            loading={props.loading}
            shared={props.shared}
            class="flex-1"
          />
          <Corners />
          <View class="absolute inset-x-0 bottom-0 overflow-hidden rounded-b-frame">
            <If when={props.finished}>
              <View class="m-1.5 size-5 items-center justify-center self-end rounded-full bg-print">
                <Icon name="check" class="size-3 tint-film" />
              </View>
            </If>
            <If when={props.finished ? null : props.seen}>{(part) => <Seen part={part()} />}</If>
          </View>
        </View>
        <Holes count={holes()} />
        <View class="-mt-0.5 h-3 flex-row items-center gap-2 px-1.5">
          <Print>{props.time}</Print>
          <View class="flex-1" />
          <If when={props.remote}>
            <Icon name="cloud" class="size-2.5 tint-film-ink" />
          </If>
          <If when={props.length}>
            <Print dim>{props.length}</Print>
          </If>
        </View>
      </View>
      <View class="px-1.5 pt-2">
        <Text class="line-clamp-1 text-body font-medium text-foreground">{props.title}</Text>
        <If when={props.note}>
          <Text class="line-clamp-1 text-label text-muted-foreground">{props.note}</Text>
        </If>
      </View>
    </View>
  );
}

/** What the maker of the film printed along its edge. All of it stands in the text below too. */
function Print(props: { dim?: boolean; children?: string }) {
  return (
    <Text
      class={`line-clamp-1 font-mono text-edge ${props.dim ? "text-film-ink" : "text-print"}`}
      allowFontScaling={false}
    >
      {props.children ?? ""}
    </Text>
  );
}

/** Film without pictures: what is before the first and after the last. */
export function Blank(props: { from?: "start" | "end"; class?: string; style?: ViewStyle }) {
  return (
    <View class={`justify-between bg-film pb-[19px] pt-[5px] ${props.class ?? ""}`} style={props.style}>
      <Holes from={props.from} />
      <Holes from={props.from} />
    </View>
  );
}
