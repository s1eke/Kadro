// After a film the next one: its picture, out of focus, over all of the window, and a ring that runs out.
import { Canvas, computed, createAnimatedValue, effect, Image, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { samePlace, stillOf } from "../store/library";
import { Button } from "../ui/button";
import { appear, FADE_AWAY, moves, useStay } from "../ui/motion";
import { Still } from "../ui/picture";
import { bottom, kept, TOP } from "./edges";
import { current, following, type Item } from "./queue";
import { COUNTDOWN, type Session } from "./session";

/** Points. So much that nothing of the next film is given away but its colours. */
const BLUR = 28;
const SECOND = 1000;

/** Clears as the next film begins. */
export function Countdown(props: { session: Session }) {
  const there = useStay(() => props.session.countdown() !== null);
  return (
    <If when={there()}>
      <Next {...props} />
    </If>
  );
}

function Next(props: { session: Session }) {
  const { session } = props;
  const counts = () => session.countdown() !== null;
  // The queue goes on an instant before the session does. From then on the one that follows is another.
  const here = () => {
    const [listed, on] = [current(), session.item()];
    return counts() && !!listed && !!on && samePlace(listed.place, on.place);
  };
  const film = computed<Item | null>((before) => (here() || !before ? following() : before));
  const left = computed<number>((before) => session.countdown() ?? before ?? 0);
  const title = () => film()?.title ?? "";
  const still = () => (film() ? stillOf(film()!) : null);
  return (
    <View class={`absolute inset-0 ${FADE_AWAY} ${counts() ? "" : "pointer-events-none opacity-0"}`}>
      <View class="flex-1 overflow-hidden bg-black" style={appear()}>
        <If when={still()} else={<Still src={null} title={title()} plain class="absolute inset-0" />}>
          {(src) => <Image src={src()} blurRadius={BLUR} fadeDuration={0} class="absolute inset-0 object-cover" />}
        </If>
        <View
          class="flex-1 items-center justify-center gap-6 bg-black/55 px-6"
          style={{ paddingTop: TOP + kept().top, paddingBottom: bottom() + kept().bottom }}
        >
          <Ring left={left()} />
          <View
            class="max-w-[560px] items-center gap-1"
            accessible
            accessibilityLiveRegion="polite"
            accessibilityLabel={t("player.upNext", { title: title() })}
          >
            <Text class="text-center text-label text-white/75">{t("command.next")}</Text>
            <Text class="line-clamp-2 text-center text-title font-semibold text-white">{title()}</Text>
          </View>
          <View class="flex-row flex-wrap justify-center gap-2.5">
            <Button kind="white" size="lg" icon="play" text={t("player.playNow")} onPress={session.play} />
            <Button kind="veil" size="lg" text={t("player.stay")} onPress={session.stay} />
          </View>
        </View>
      </View>
    </View>
  );
}

/** The seconds that are left. Each takes its part of the ring. */
function Ring(props: { left: number }) {
  const part = createAnimatedValue(1);
  effect(() => {
    const left = props.left;
    if (moves()) void part.timing(Math.max(0, left - 1) / COUNTDOWN, { duration: SECOND, easing: "linear" });
    else part.set(left / COUNTDOWN);
  });
  return (
    <View class="size-24 items-center justify-center">
      <Canvas
        class="absolute inset-0"
        draw={(cx, { width }) => {
          const middle = width / 2;
          const ring = (colour: string, end: Parameters<typeof cx.arc>[4]) => {
            cx.strokeStyle = colour;
            cx.beginPath();
            cx.arc(middle, middle, middle - 2, -Math.PI / 2, end);
            cx.stroke();
          };
          cx.lineWidth = 4;
          cx.lineCap = "round";
          ring("rgba(255,255,255,0.25)", 1.5 * Math.PI);
          ring("#ffffff", part.mul(2 * Math.PI).sub(Math.PI / 2));
        }}
      />
      <Text class="font-mono text-display font-medium text-white" allowFontScaling={false}>
        {props.left}
      </Text>
    </View>
  );
}
