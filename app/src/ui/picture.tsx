// Pictures out of videos, and what stands for one that there is none of (DESIGN.md, 没有画面的影片).
import {
  Canvas,
  cleanup,
  computed,
  createAnimatedValue,
  Image,
  type LayoutAnimationAnimation,
  signal,
  untracked,
  View,
} from "nsh";
import { isAway } from "../player/queue";
import { markOf, retake } from "../store/library";
import { oklch } from "./colour";
import { flying, isComing, usePlace } from "./flight";
import { CLOSER, FADE, moves, MS } from "./motion";

/** Since Kadro was started a page had its large picture, or turned out to have none. */
export const led = signal(false);

/** Where a picture is kept. Null: there is none. */
type Path = string | null | undefined;

/**
 * A film in the player comes back to the picture that it left. That waits as it was: what has changed about it, and what
 * lies on it (`bare`), comes when the film is there.
 */
export const useHeld = (src: () => Path, film: () => string | undefined, group: () => string | undefined) =>
  computed<Path>((before: Path) => (before !== undefined && isAway(film(), group()) ? before : src()));

/** For what lies on a picture that flies, as classes. */
export const bare = (film: string | undefined, group?: string) => `${FADE} ${isAway(film, group) ? "opacity-0" : ""}`;

/** A picture out of a video. `class` says how large it is and how round its corners are. */
export function Still(props: {
  src: Path;
  /** What the video is called, for what stands there without a picture. */
  title: string;
  /** The picture is being fetched. */
  loading?: boolean;
  /** The picture it grows into, or came from. */
  shared?: string;
  /** Which of the groups of pictures on its page it is in, where a film may be in several. */
  group?: string;
  /** It comes a little closer when the `group` around it is pointed at. */
  lively?: boolean;
  /** Words lie on it: without a picture there is only the ground, no number or character. */
  plain?: boolean;
  /** Out of focus, over so many points. */
  blur?: number;
  /** The picture is in, or cannot be read. Who wants to know has it appear: it does not fade in by itself. */
  onSettled?: () => void;
  /** It is the one that moves, all of it: how it does so. */
  flies?: LayoutAnimationAnimation;
  /** It is the large one of a page: it is there with the page, and fades in only if that takes longer. */
  leads?: boolean;
  class?: string;
}) {
  /** The picture that is in, and the one that cannot be read. */
  const there = signal<string | null>(null);
  const lost = signal<string | null>(null);
  const src = useHeld(() => props.src, () => props.shared, () => props.group);
  const none = () => !src() || lost() === src();
  const empty = () => none() || !there();
  /** The one that was in stays beneath the next until that is in too: alone it would be dark until then. */
  const pictures = computed(() => (none() ? [] : [...new Set([there() ?? src()!, src()!])]));
  /** Until a picture has come in, what stood there for it stays. Where nothing did, nothing comes for that moment. */
  const standsIn = computed<boolean>((before) => none() || (before === true && there() !== src()));
  const leads = untracked(() => props.leads);
  const waited = signal(!leads);
  const soon = leads ? setTimeout(() => waited.set(true), MS.press) : undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  cleanup(() => [soon, timer].forEach(clearTimeout));
  const settled = () => {
    if (leads) led.set(true);
    props.onSettled?.();
  };
  if (leads && untracked(none)) queueMicrotask(settled);
  const fade = () => (there() ? MS.swap : props.onSettled || !waited() ? 0 : MS.tint);
  const place = usePlace(
    () => props.shared,
    () => props.group,
    () => ({ src: src(), title: props.title, plain: props.plain, class: props.class }),
  );
  return (
    // No ground under a picture: it would show as a line along the round corners.
    <View
      ref={place}
      sharedScope={props.group}
      {...(props.flies ? { sharedElement: props.shared } : flying(props.shared))}
      sharedTransition={props.flies}
      class={`overflow-hidden ${empty() ? "bg-frame" : ""} ${isComing(props.shared, props.group) ? "opacity-0" : ""} ${props.class ?? ""}`}
    >
      <View class={`absolute inset-0 ${props.lively ? CLOSER : ""}`}>
        <If when={standsIn()}>
          <StandIn title={props.title} loading={props.loading} plain={props.plain} />
        </If>
        <Each of={pictures()} key={(path) => path}>
          {(path) => (
            <Image
              src={path()}
              blurRadius={props.blur}
              // Where height is lost, less of it goes above: faces are mostly there. But enough does for the black bar
              // that a wide film has in a picture of 16:9, or its lower edge would show as a line.
              class="absolute inset-0 object-cover object-[50%_45%]"
              fadeDuration={fade()}
              onLoad={() => {
                const now = path();
                timer = setTimeout(() => there.set(now), fade());
                settled();
              }}
              onError={() => {
                lost.set(path());
                retake(path());
                settled();
              }}
            />
          )}
        </Each>
      </View>
    </View>
  );
}

/** The hue of a title: always the same, and one for a whole series, as nothing counts from its first number on. */
function hueOf(title: string): number {
  let hash = 7;
  for (const letter of /^\D+/.exec(title)?.[0].trim() || title) hash = (hash * 31 + letter.codePointAt(0)!) % 360007;
  return hash % 360;
}

/** A dark ground in the quiet colour of its title, with the number of the episode on it, or the first character. */
function StandIn(props: { title: string; loading?: boolean; plain?: boolean }) {
  const hue = () => hueOf(props.title);
  return (
    <View
      class="absolute inset-0"
      style={{
        backgroundImage: `linear-gradient(215deg, ${oklch(0.38, 0.05, hue())}, ${oklch(0.2, 0.03, hue() + 30)} 85%)`,
      }}
    >
      <If when={!props.plain}>
        <Canvas
          class="absolute inset-0"
          draw={(cx, { height }) => {
            const mark = markOf(props.title);
            cx.fillStyle = oklch(0.85, 0.045, hue(), 0.5);
            cx.font = `700 ${Math.round(height * (mark.length > 2 ? 0.34 : 0.44))}px system-ui`;
            cx.textBaseline = "alphabetic";
            // Above the bar that tells how much was seen, in a small picture too.
            cx.fillText(mark, height * 0.11, Math.min(height * 0.78, height - 11));
          }}
        />
      </If>
      <If when={props.loading && moves()}>
        <Sweep />
      </If>
    </View>
  );
}

/**
 * Light passes over what is on its way. It is a view that moves, and no `Canvas`: NSH takes a drawing that moves as a
 * whole for a map, and keeps 512 points more of it on every side. That was 18 MB for each card.
 */
function Sweep() {
  const width = signal(0);
  const way = createAnimatedValue(-1);
  way.keyframes([-1, 1], { duration: MS.sweep, easing: "easeInOut", iterations: "infinite" });
  return (
    <View class="absolute inset-0" onLayout={({ bounds }) => width.set(bounds.size.width)}>
      <If when={width() > 0}>
        <View
          class="absolute inset-0"
          style={{
            // It leans a little. Nearer to the ends its edges would be seen in the corners.
            backgroundImage:
              "linear-gradient(109deg, rgba(255,255,255,0) 20%, rgba(255,255,255,0.13) 50%, rgba(255,255,255,0) 80%)",
            translate: [way.mul(width()), 0],
          }}
        />
      </If>
    </View>
  );
}

/** How dark it is from the lower edge of a picture upwards: enough for white words on white, or only for a bar. No edge is to be seen. */
const SHADES = {
  /** Half of the picture is under words. */
  title: { height: "100%", stops: "rgba(0,0,0,0.82), rgba(0,0,0,0.62) 40%, rgba(0,0,0,0.16) 72%, rgba(0,0,0,0)" },
  words: { height: 60, stops: "rgba(0,0,0,0.64), rgba(0,0,0,0.56) 24px, rgba(0,0,0,0.32) 36px, rgba(0,0,0,0.1) 48px, rgba(0,0,0,0) 60px" },
  bar: { height: 40, stops: "rgba(0,0,0,0.5), rgba(0,0,0,0.36) 14px, rgba(0,0,0,0.12) 28px, rgba(0,0,0,0) 40px" },
  smallBar: { height: 18, stops: "rgba(0,0,0,0.5), rgba(0,0,0,0.32) 8px, rgba(0,0,0,0)" },
} as const;

/** Beneath what stands on a picture at its lower edge. */
export function Shade(props: { of: keyof typeof SHADES }) {
  const shade = () => SHADES[props.of];
  return (
    <View
      class="pointer-events-none absolute inset-x-0 bottom-0"
      style={{ height: shade().height, backgroundImage: `linear-gradient(0deg, ${shade().stops})` }}
    />
  );
}

/** How much of a video was seen: on a picture, or on a page. */
export function Seen(props: { part: number; onPage?: boolean; class?: string }) {
  return (
    <View class={`h-1 flex-row overflow-hidden rounded-full ${props.onPage ? "bg-track" : "bg-white/35"} ${props.class ?? ""}`}>
      <View class="min-w-1 rounded-full bg-seen" style={{ width: `${Math.min(100, Math.max(0, props.part * 100))}%` }} />
    </View>
  );
}
