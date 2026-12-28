// Subtitles: how a line of them looks, and where the lines of the moment
// stand over the picture.
import type { Cue, CuePicture, CueSpan } from "kadro-native";
import { computed, Image, Text, View } from "nsh";
import { touch } from "../nav";
import { settings } from "../store/settings";
import { type Box, seen } from "./picture";

/** Where the copies of a text lie that make up its outline. */
const AROUND = [
  [-1, 0], [1, 0], [0, -1], [0, 1], [-0.7, -0.7], [0.7, -0.7], [-0.7, 0.7], [0.7, 0.7],
] as const;

/** How large letters are against the picture, and in points where that is too small to read. */
const LETTER = 0.052;
const LEAST = touch ? 16 : 13;

/** A subtitle as the user wants subtitles to look, over a picture `height` points high. */
export function CueText(props: {
  spans: readonly CueSpan[];
  height: number;
  align?: "left" | "center" | "right";
  class?: string;
}) {
  const size = () => Math.max(LEAST, props.height * LETTER) * settings.subtitleSize();
  const outline = () => Math.max(1, size() * 0.06);
  const look = () => ({
    fontSize: size(),
    lineHeight: Math.round(size() * 1.32),
    textAlign: props.align ?? ("center" as const),
  });

  const Words = (words: { outline?: boolean }) => (
    <Each of={props.spans}>
      {(span) => (
        <Text
          class={words.outline ? "text-cue-edge" : settings.subtitleColor() === "yellow" ? "text-cue-yellow" : "text-cue-white"}
          style={{
            color: words.outline ? undefined : (span().color ?? undefined),
            fontWeight: span().bold ? "700" : "500",
            fontStyle: span().italic ? "italic" : "normal",
            textDecorationLine: span().underline ? "underline" : "none",
            fontSize: span().scale === 1 ? undefined : size() * span().scale,
          }}
        >
          {span().text}
        </Text>
      )}
    </Each>
  );

  return (
    <View class={`items-center ${props.class ?? ""}`}>
      <View class={settings.subtitleShade() ? "rounded-frame bg-black/65 px-2.5 py-0.5" : ""}>
        <If when={!settings.subtitleShade()}>
          <Each of={AROUND}>
            {(at) => (
              <Text
                accessibilityElementsHidden
                allowFontScaling={false}
                class="absolute inset-0"
                style={{ ...look(), transform: [{ translateX: at()[0] * outline() }, { translateY: at()[1] * outline() }] }}
              >
                <Words outline />
              </Text>
            )}
          </Each>
        </If>
        <Text allowFontScaling={false} style={look()}>
          <Words />
        </Text>
      </View>
    </View>
  );
}

type Side = "left" | "center" | "right";
const SIDES: Side[] = ["left", "center", "right"];
const side = (cue: Cue) => SIDES[(cue.align - 1) % 3] ?? "center";
/** 0 at the bottom, 1 in the middle, 2 at the top. */
const height = (cue: Cue) => Math.floor((cue.align - 1) / 3);

/** How much of the window's upper and lower edge something else covers. */
export interface Covered {
  above: number;
  below: number;
}

/** The subtitles of the moment. They make way for what is `covered`. The pictures of those `coming` are made ready. */
export function CueLayer(props: {
  cues: readonly Cue[];
  coming: readonly Cue[];
  picture: Box;
  room: Box;
  covered: Covered;
}) {
  // What a picture that fills the window loses has no lines on it.
  const picture = () => seen(props.picture, props.room);
  // An upright film is high, but its lines are short.
  const scale = () => Math.min(picture().height, picture().width * 0.75);
  const groups = computed(() => {
    const groups = new Map<number, Cue[]>();
    for (const cue of props.cues) {
      if (cue.spans.length === 0 || (cue.x !== null && cue.y !== null)) continue;
      groups.set(cue.align, [...(groups.get(cue.align) ?? []), cue]);
    }
    return [...groups].map(([align, cues]) => ({ align, cues }));
  });
  const placed = () => props.cues.filter((cue) => cue.x !== null && cue.y !== null);
  /** Pictures of texts: those in the upper half of the film, and those in the lower. */
  const painted = computed(() => {
    const halves = (cue: Cue, due: boolean) =>
      [false, true].map((lower) => ({
        name: `${cue.start} ${lower}`,
        due,
        lower,
        pictures: cue.pictures.filter(({ y, height }) => y + height / 2 > 0.5 === lower),
      }));
    const all = [...props.cues.map((cue) => halves(cue, true)), ...props.coming.map((cue) => halves(cue, false))];
    return all.flat().filter(({ pictures }) => pictures.length > 0);
  });

  const below = () => props.room.height - picture().top - picture().height * (1 - settings.subtitleHeight());
  const above = () => picture().top + picture().height * 0.05;
  /** How far those at an edge go to make way. */
  const aside = (where: number) => {
    if (where === 0) return Math.min(0, below() - props.covered.below);
    return where === 2 ? Math.max(0, props.covered.above - above()) : 0;
  };

  return (
    <View class="pointer-events-none absolute inset-0 overflow-hidden" accessibilityElementsHidden>
      <Each of={groups()} key={(group) => group.align}>
        {(group) => {
          const first = group().cues[0]!;
          const where = height(first);
          return (
            <View
              class={`absolute inset-y-0 transition-transform duration-150 ease-settle ${
                where === 0 ? "justify-end" : where === 1 ? "justify-center" : "justify-start"
              } ${side(first) === "left" ? "items-start" : side(first) === "right" ? "items-end" : "items-center"}`}
              style={{
                left: picture().left + picture().width * 0.04,
                width: picture().width * 0.92,
                paddingBottom: where === 0 ? below() : 0,
                paddingTop: where === 2 ? above() : 0,
                transform: [{ translateY: aside(where) }],
              }}
            >
              {/* The first stays where it is; the ones that come later go further in. */}
              <View class={where === 0 ? "flex-col-reverse" : ""}>
                <Each of={group().cues}>
                  {(cue) => <CueText spans={cue().spans} height={scale()} align={side(cue())} />}
                </Each>
              </View>
            </View>
          );
        }}
      </Each>
      <Each of={placed()}>{(cue) => <Placed cue={cue()} picture={props.picture} scale={scale()} />}</Each>
      <Each of={painted()} key={(half) => half.name}>
        {(half) => (
          <Painted
            due={half().due}
            pictures={half().pictures}
            lower={half().lower}
            film={props.picture}
            room={props.room}
            covered={props.covered}
          />
        )}
      </Each>
    </View>
  );
}

/** Pictures of texts in one half of the film: where their disc has them, as far as that is in the window. */
function Painted(props: {
  /** Whether they are to be seen, not only to be loaded. */
  due: boolean;
  pictures: readonly CuePicture[];
  lower: boolean;
  film: Box;
  room: Box;
  covered: Covered;
}) {
  /** The disc's canvas. The film is in its middle, as large as it can be there. */
  const canvas = () => {
    const { left, top, width, height } = props.film;
    const ratio = props.pictures[0]!.canvas;
    const wide = Math.max(width, height * ratio);
    return { left: left + (width - wide) / 2, top: top + (height - wide / ratio) / 2, width: wide, height: wide / ratio };
  };
  /** What they take up of it together. They grow and shrink as one. */
  const share = () => {
    const [left, top] = [Math.min(...props.pictures.map(({ x }) => x)), Math.min(...props.pictures.map(({ y }) => y))];
    const right = Math.max(...props.pictures.map(({ x, width }) => x + width));
    const bottom = Math.max(...props.pictures.map(({ y, height }) => y + height));
    return { left, top, width: right - left, height: bottom - top };
  };
  const box = computed(() => {
    const [all, part] = [canvas(), share()];
    // As large as other subtitles, but a line stays whole.
    const wanted = Math.max(1, LEAST / (all.height * LETTER)) * settings.subtitleSize();
    const most = (props.room.width * 0.96) / (part.width * all.width);
    const size = Math.min(wanted, Math.max(1, most));
    const [width, height] = [part.width * all.width * size, part.height * all.height * size];
    const top = all.top + part.top * all.height - (props.lower ? height - part.height * all.height : 0);
    const left = all.left + (part.left + part.width / 2) * all.width - width / 2;
    const within = (at: number, room: number) => Math.max(0, Math.min(at, room));
    return {
      left: within(left, props.room.width - width),
      top: within(top, props.room.height - height),
      width,
      height,
    };
  });
  const aside = () => {
    const { top, height } = box();
    if (props.lower) return Math.min(0, props.room.height - top - height - props.covered.below);
    return Math.max(0, props.covered.above - top);
  };
  return (
    <View
      testID={props.due ? "painted" : undefined}
      class="absolute transition-transform duration-150 ease-settle"
      style={{ ...box(), opacity: props.due ? 1 : 0, transform: [{ translateY: aside() }] }}
    >
      <Each of={props.pictures} key={(picture) => picture.path}>
        {(picture) => (
          <Image
            src={picture().path}
            fadeDuration={0}
            class="absolute object-fill"
            style={{
              left: ((picture().x - share().left) / share().width) * box().width,
              top: ((picture().y - share().top) / share().height) * box().height,
              width: (picture().width / share().width) * box().width,
              height: (picture().height / share().height) * box().height,
            }}
          />
        )}
      </Each>
    </View>
  );
}

/** One with a place of its own: a sign on a wall, a line of a song. */
function Placed(props: { cue: Cue; picture: Box; scale: number }) {
  const x = () => props.picture.left + props.picture.width * (props.cue.x ?? 0);
  const y = () => props.picture.top + props.picture.height * (props.cue.y ?? 0);
  // The anchor is a point: a box as wide as there is room on both its sides holds the text to it.
  const wide = () => props.picture.width;
  const left = () => {
    const at = side(props.cue);
    return at === "left" ? x() : at === "right" ? x() - wide() : x() - wide() / 2;
  };
  const where = () => height(props.cue);
  return (
    <View
      class={`absolute ${where() === 0 ? "justify-end" : where() === 1 ? "justify-center" : "justify-start"} ${
        side(props.cue) === "left" ? "items-start" : side(props.cue) === "right" ? "items-end" : "items-center"
      }`}
      style={{
        left: left(),
        width: wide(),
        top: where() === 0 ? y() - props.picture.height : where() === 1 ? y() - props.picture.height / 2 : y(),
        height: props.picture.height,
      }}
    >
      <CueText spans={props.cue.spans} height={props.scale} align={side(props.cue)} />
    </View>
  );
}
