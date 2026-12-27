// How fast it plays: a tape of all speeds that runs under a needle, and the
// usual ones as buttons.
import { Canvas, cleanup, keymap, signal, Text, token, View } from "nsh";
import { t } from "nsh/i18n";
import { speed } from "../store/format";
import { Button, RING } from "../ui/button";
import { Icon } from "../ui/icon";
import { type Commands, SPEEDS } from "./commands";
import { FASTEST, type Session, SLOWEST } from "./session";

const STEP = 0.05;
/** Points from one mark to the next. */
const GAP = 8;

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

  let rolled = 0;
  let unbind: (() => void) | undefined;

  return (
    <View class="gap-3">
      <Text class="text-center font-mono text-title font-semibold text-popover-foreground" allowFontScaling={false}>
        {`${snap(at()).toFixed(2)}×`}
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
        class={`h-16 cursor-ew-resize overflow-hidden rounded-control bg-film-frame ${RING}`}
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
        <Canvas
          class="pointer-events-none absolute inset-0"
          draw={(cx, { width, height }) => {
            const middle = width / 2;
            const x = (rate: number) => middle + ((rate - at()) / STEP) * GAP;
            const top = 14;
            const paint = (low: number, high: number, color: string) => {
              const left = Math.max(0, x(low));
              const right = Math.min(width, x(high));
              if (right <= left) return;
              cx.fillStyle = color;
              cx.fillRect(left, top, right - left, 3);
            };
            paint(SLOWEST, FASTEST, token("track"));
            const able = fastest();
            if (able !== null) paint(SLOWEST, Math.min(FASTEST, able), token("cloud"));

            cx.font = '400 11px "Martian Mono"';
            cx.textAlign = "center";
            cx.textBaseline = "bottom";
            for (let n = Math.round(SLOWEST / STEP); n <= Math.round(FASTEST / STEP); n++) {
              const place = x(n * STEP);
              if (place < -20 || place > width + 20) continue;
              const whole = n % 10 === 0;
              const near = Math.abs(place - middle) < 4;
              cx.fillStyle = token(whole || near ? "foreground" : "film-ink");
              cx.globalAlpha = whole ? 1 : 0.7;
              cx.fillRect(Math.round(place), top + 7, 1, whole ? 12 : n % 5 === 0 ? 9 : 5);
              if (whole) cx.fillText(speed(n * STEP), place, height - 6);
            }
            cx.globalAlpha = 1;
            // The needle
            cx.fillStyle = token("foreground");
            cx.fillRect(middle - 0.5, 0, 2, top + 22);
            cx.beginPath();
            cx.moveTo(middle - 5, 0);
            cx.lineTo(middle + 6, 0);
            cx.lineTo(middle + 0.5, 7);
            cx.closePath();
            cx.fill();
          }}
        />
      </View>
      <View class="flex-row justify-between">
        <Each of={SPEEDS}>
          {(rate) => (
            <Button
              kind="ghost"
              size="sm"
              text={speed(rate())}
              class="px-1.5 font-mono text-code"
              on={session.rate() === rate()}
              onPress={() => commands.setRate(rate())}
            />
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
