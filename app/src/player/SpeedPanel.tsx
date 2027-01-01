// How fast it plays: as a number, on a tape of all speeds, and the usual ones as buttons.
import { cleanup, keymap, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { speed } from "../store/format";
import { Button, RING } from "../ui/button";
import { Icon } from "../ui/icon";
import { useSeat } from "../ui/seat";
import { type Commands, SPEEDS } from "./commands";
import { FASTEST, type Session, SLOWEST } from "./session";
import { GAP, SpeedTape, STEP } from "./SpeedTape";

const snap = (rate: number) => Math.min(FASTEST, Math.max(SLOWEST, Math.round(rate / STEP) * STEP));

export function SpeedPanel(props: { session: Session; commands: Commands }) {
  const { session, commands } = props;
  /** Where the tape is while a finger moves it, between two marks too. */
  const loose = signal<number | null>(null);
  const at = () => loose() ?? session.rate();
  const fastest = () => (session.remote() ? (session.net()?.fastest ?? null) : null);

  // Every change of speed starts the sound anew: one at the end of a drag.
  let settling: ReturnType<typeof setTimeout> | undefined;
  const settle = (rate: number, wait: number) => {
    clearTimeout(settling);
    settling = setTimeout(() => session.setRate(snap(rate)), wait);
  };
  cleanup(() => clearTimeout(settling));

  let from = { rate: 1, x: 0 };
  const drag = (x: number) => {
    const rate = Math.min(FASTEST, Math.max(SLOWEST, from.rate - ((x - from.x) / GAP) * STEP));
    loose.set(rate);
    settle(rate, 180);
  };
  const release = () => {
    const rate = loose();
    if (rate === null) return;
    clearTimeout(settling);
    session.setRate(snap(rate));
    loose.set(null);
  };
  const nudge = (steps: number) => session.setRate(snap(session.rate() + steps * STEP));

  const { Seat, lay } = useSeat(() => session.rate());
  let rolled = 0;
  let unbind: (() => void) | undefined;
  // The tape hears of no blur when it goes with the focus on it.
  cleanup(() => unbind?.());

  return (
    <View class="gap-3">
      <Text class="text-center font-mono text-display font-medium text-popover-foreground" allowFontScaling={false}>
        {speed(snap(at()), 2)}
      </Text>
      <View
        testID="speed"
        role="adjustable"
        focusable
        accessible
        accessibilityLabel={t("keys.speed")}
        accessibilityValue={{ min: SLOWEST * 100, max: FASTEST * 100, now: Math.round(at() * 100), text: speed(snap(at())) }}
        accessibilityActions={[{ name: "increment" }, { name: "decrement" }]}
        onAccessibilityAction={(event) => nudge(event.actionName === "increment" ? 1 : -1)}
        class={`h-14 cursor-ew-resize rounded-control ${RING}`}
        onFocus={() => {
          unbind?.();
          unbind = keymap.bind(
            {
              left: () => nudge(-1),
              right: () => nudge(1),
              home: () => session.setRate(SLOWEST),
              end: () => session.setRate(FASTEST),
            },
            { forFocus: true, repeat: true },
          );
        }}
        onBlur={() => {
          unbind?.();
          unbind = undefined;
        }}
        onWheel={(event) => {
          rolled += -event.delta.y / (event.deltaMode === "lines" ? 1 : 20);
          const steps = Math.trunc(rolled);
          rolled -= steps;
          if (steps !== 0) nudge(steps);
        }}
        onStartShouldSetResponder={() => true}
        onResponderTerminationRequest={() => false}
        onResponderGrant={(event) => {
          from = { rate: session.rate(), x: event.pageX };
          loose.set(from.rate);
        }}
        onResponderMove={(event) => drag(event.pageX)}
        onResponderRelease={release}
        onResponderTerminate={release}
      >
        <SpeedTape at={at()} held={loose() !== null} able={fastest()} />
      </View>
      <View class="flex-row justify-between">
        <Seat class="rounded-full bg-accent" />
        <Each of={SPEEDS}>
          {(rate) => (
            <View onLayout={lay(rate())}>
              <Button
                kind="ghost"
                size="sm"
                text={speed(rate())}
                class="min-w-(--control-sm) bg-transparent px-1.5 font-mono text-code"
                on={session.rate() === rate()}
                onPress={() => commands.setRate(rate())}
              />
            </View>
          )}
        </Each>
      </View>
      <If when={fastest() !== null}>
        <View class="flex-row items-center justify-center gap-1.5">
          <Icon name="cloud" class="size-3.5 tint-cloud" />
          <Text class="text-label text-cloud">
            {(fastest() ?? 0) >= FASTEST
              ? t("player.smoothAll")
              : t("player.smooth", { speed: speed(Math.floor((fastest() ?? 0) * 10) / 10) })}
          </Text>
        </View>
      </If>
    </View>
  );
}
