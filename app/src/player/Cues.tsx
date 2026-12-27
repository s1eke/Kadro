// Subtitles: how a line of them looks, and where the lines of the moment
// stand over the picture.
import type { Cue, CueSpan } from "kadro-native";
import { computed, Text, View } from "nsh";
import { touch } from "../nav";
import { settings } from "../store/settings";
import { type Box, seen } from "./picture";

/** Where the copies of a text lie that make up its outline. */
const AROUND = [
  [-1, 0], [1, 0], [0, -1], [0, 1], [-0.7, -0.7], [0.7, -0.7], [-0.7, 0.7], [0.7, 0.7],
] as const;

/** A subtitle as the user wants subtitles to look, over a picture `height` points high. */
export function CueText(props: {
  spans: readonly CueSpan[];
  height: number;
  align?: "left" | "center" | "right";
  class?: string;
}) {
  const size = () => Math.max(touch ? 16 : 13, props.height * 0.052) * settings.subtitleSize();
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

/** The subtitles of the moment. `clear` is how much of the lower edge something else covers. */
export function CueLayer(props: { cues: readonly Cue[]; picture: Box; room: Box; clear: number }) {
  // What a picture that fills the window loses has no lines on it.
  const picture = () => seen(props.picture, props.room);
  // An upright film is high, but its lines are short.
  const scale = () => Math.min(picture().height, picture().width * 0.75);
  const groups = computed(() => {
    const groups = new Map<number, Cue[]>();
    for (const cue of props.cues) {
      if (cue.x !== null && cue.y !== null) continue;
      groups.set(cue.align, [...(groups.get(cue.align) ?? []), cue]);
    }
    return [...groups].map(([align, cues]) => ({ align, cues }));
  });
  const placed = () => props.cues.filter((cue) => cue.x !== null && cue.y !== null);

  const below = () => props.room.height - picture().top - picture().height * (1 - settings.subtitleHeight());
  const above = () => picture().top + picture().height * 0.05;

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
                transform: [{ translateY: where === 0 ? Math.min(0, below() - props.clear) : 0 }],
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
