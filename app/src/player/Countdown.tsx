// After a film the next one: its picture, out of focus, over all of the window, and a ring that runs out.
import { Canvas, computed, createAnimatedValue, effect, Text, View, windowSize } from "nsh";
import { t } from "nsh/i18n";
import { samePlace, stillOf } from "../store/library";
import { Button } from "../ui/button";
import { appear, FADE_AWAY, moves, useStay } from "../ui/motion";
import { Still } from "../ui/picture";
import { Grounds, type PlayerParts } from "./Controls";
import { bottom, kept, TOP } from "./edges";
import { current, following, type Item } from "./queue";
import { COUNTDOWN } from "./session";

/** In points. So much that nothing of the next film is given away but its colours: more in a larger window. */
const blur = () => {
  const { width, height } = windowSize();
  return Math.min(64, Math.max(28, Math.min(width, height) / 15));
};
const SECOND = 1000;

/** Clears as the next film begins. */
export function Countdown(props: PlayerParts) {
  const there = useStay(() => props.session.countdown() !== null);
  return (
    <If when={there()}>
      <Next {...props} />
    </If>
  );
}

function Next(props: PlayerParts) {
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
  const edges = () => ({ paddingTop: TOP + kept().top, paddingBottom: bottom() + kept().bottom });
  /** Between the title and the controls of a low window there is no room for all of it in one column. */
  const flat = () => windowSize().height - edges().paddingTop - edges().paddingBottom < 260;
  return (
    <View class={`absolute inset-0 ${FADE_AWAY} ${counts() ? "" : "pointer-events-none opacity-0"}`}>
      <View class="flex-1 overflow-hidden bg-black" style={appear()}>
        <Still src={film() ? stillOf(film()!) : null} title={title()} plain blur={blur()} class="absolute inset-0" />
        <View class="absolute inset-0 bg-black/55" />
        <Grounds {...props} />
        <View
          class={`flex-1 items-center justify-center px-6 ${flat() ? "flex-row gap-8" : "gap-6"}`}
          style={edges()}
        >
          <Ring left={left()} />
          <View class={`max-w-[560px] ${flat() ? "shrink gap-4" : "items-center gap-6"}`}>
            <View
              class={`gap-1 ${flat() ? "" : "items-center"}`}
              accessible
              accessibilityLiveRegion="polite"
              accessibilityLabel={t("player.upNext", { title: title() })}
            >
              <Text class="text-label text-white/75">{t("command.next")}</Text>
              <Text
                class={`text-title font-semibold text-white ${flat() ? "line-clamp-1" : "line-clamp-2 text-center"}`}
              >
                {title()}
              </Text>
            </View>
            <View class={`flex-row flex-wrap gap-2.5 ${flat() ? "" : "justify-center"}`}>
              <Button kind="white" size="lg" icon="play" text={t("player.playNow")} onPress={session.play} />
              <Button kind="veil" size="lg" text={t("player.stay")} onPress={session.stay} />
            </View>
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
