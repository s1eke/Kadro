// The seek bar: a ruler of the whole video. Amber was seen, blue is here
// already, and above the pointer stands the picture of that moment.
import { Player } from "kadro-native";
import { Canvas, computed, effect, Image, signal, Text, token, untracked, View } from "nsh";
import { t } from "nsh/i18n";
import { touch } from "../nav";
import { clock, timecode } from "../store/format";
import type { Session } from "./session";
import type { Stage } from "./stage";

/** From the edges of the bar to the ends of the ruler: the playhead needs room. */
const PAD = 10;
/** Where the line lies, and how high the bar is. */
const LINE = touch ? 18 : 12;
const HEIGHT = touch ? 48 : 36;
/** The preview's picture. */
const WIDTH = touch ? 136 : 176;

/** Seconds between two numbers on the ruler, and between two marks. */
const SCALES = [
  [1, 0.2], [2, 0.5], [5, 1], [10, 2], [15, 5], [30, 5], [60, 10], [120, 30], [300, 60], [600, 120], [900, 300],
  [1800, 300], [3600, 600], [7200, 1800],
] as const;

export function SeekBar(props: { session: Session; stage: Stage }) {
  const { session, stage } = props;
  const width = signal(0);
  /** Where the pointer is, in points from the bar's left. */
  const pointer = signal<number | null>(null);

  const total = session.duration;
  const reach = () => Math.max(1, width() - PAD * 2);
  const timeAt = (x: number) => Math.min(1, Math.max(0, (x - PAD) / reach())) * total();
  /** The seconds nobody can point at more exactly than. */
  const slack = () => (total() / reach()) * (touch ? 4 : 2);
  const scrubTo = (x: number) => session.scrubTo(timeAt(x), slack());
  const placeOf = (time: number) => PAD + (total() > 0 ? Math.min(1, time / total()) : 0) * reach();
  const held = () => session.scrub() !== null;
  /** The moment pointed at. */
  const pointed = computed(() => {
    if (total() <= 0) return null;
    const x = pointer();
    return session.scrub() ?? (x === null ? null : timeAt(x));
  });

  const step = (by: number) => session.seekBy(by);

  return (
    <View
      testID="seek"
      role="adjustable"
      accessible
      accessibilityLabel={t("player.position")}
      accessibilityValue={{
        min: 0,
        max: Math.round(total()),
        now: Math.round(session.time()),
        text: clock(session.time(), total()),
      }}
      accessibilityActions={[{ name: "increment" }, { name: "decrement" }]}
      onAccessibilityAction={(event) => step(event.actionName === "increment" ? 10 : -10)}
      class="cursor-pointer"
      style={{ height: HEIGHT, marginHorizontal: -PAD }}
      hitSlop={touch ? { top: 10, bottom: 4 } : undefined}
      onLayout={({ bounds }) => width.set(bounds.size.width)}
      onMouseMove={(event) => {
        pointer.set(event.position.x);
        stage.pointing.set(true);
      }}
      onMouseLeave={() => {
        pointer.set(null);
        stage.pointing.set(false);
        stage.wake();
      }}
      onStartShouldSetResponder={() => session.loaded() && total() > 0}
      onResponderTerminationRequest={() => false}
      onResponderGrant={(event) => scrubTo(event.locationX)}
      onResponderMove={(event) => scrubTo(event.locationX)}
      onResponderRelease={() => {
        session.scrubEnd();
        stage.wake();
      }}
      onResponderTerminate={() => session.scrubEnd(false)}
    >
      <Canvas
        class="pointer-events-none absolute inset-0"
        draw={(cx, { width: w }) => {
          const length = total();
          const now = session.scrub() ?? session.time();
          const active = held() || pointer() !== null;
          const thick = active ? 6 : 4;
          const top = LINE - thick / 2;
          const span = w - PAD * 2;
          const x = (time: number) => PAD + (length > 0 ? Math.min(1, Math.max(0, time / length)) : 0) * span;

          cx.fillStyle = token("track");
          cx.fillRect(PAD, top, span, thick);
          if (length <= 0) return;

          const buffered = session.net()?.buffered;
          if (buffered) {
            cx.fillStyle = token("cloud");
            cx.globalAlpha = 0.6;
            for (const part of buffered) {
              cx.fillRect(x(part.start), top, Math.max(1, x(part.end) - x(part.start)), thick);
            }
            cx.globalAlpha = 1;
          }
          cx.fillStyle = token("print");
          cx.fillRect(PAD, top, x(now) - PAD, thick);

          // The scale
          const [major, minor] = SCALES.find(([every]) => (every / length) * span >= (touch ? 72 : 88)) ?? SCALES.at(-1)!;
          const ink = token("film-ink");
          cx.strokeStyle = ink;
          cx.fillStyle = ink;
          cx.lineWidth = 1;
          cx.font = '400 9.5px "Martian Mono"';
          cx.textAlign = "center";
          cx.textBaseline = "top";
          cx.beginPath();
          const marks = Math.floor(length / minor + 1e-6);
          const per = Math.round(major / minor);
          for (let n = 0; n <= marks; n++) {
            const at = Math.round(x(n * minor)) + 0.5;
            const long = n % per === 0;
            cx.moveTo(at, LINE + 6);
            cx.lineTo(at, LINE + (long ? 11 : 8.5));
            if (long && n > 0 && x(length) - at > 24) cx.fillText(clock(n * minor), at, LINE + 13);
          }
          cx.globalAlpha = 0.6;
          cx.stroke();
          cx.globalAlpha = 1;

          // The part that repeats, between its two flags
          const part = session.loop();
          if (part) {
            const from = x(part.start);
            const to = part.end === null ? x(now) : x(part.end);
            cx.fillStyle = token("foreground");
            cx.fillRect(from, LINE - 8, 2, 16);
            cx.fillRect(from, LINE - 8, 5, 2);
            if (part.end !== null) {
              cx.fillRect(to - 2, LINE - 8, 2, 16);
              cx.fillRect(to - 5, LINE - 8, 5, 2);
            }
          }

          if (!held() && pointer() !== null) {
            const at = Math.min(w - PAD, Math.max(PAD, pointer()!));
            cx.fillStyle = token("foreground");
            cx.globalAlpha = 0.7;
            cx.fillRect(at - 0.5, LINE - 7, 1, 14);
            cx.globalAlpha = 1;
          }

          // The playhead
          const at = x(now);
          const grown = active || touch ? 1 : 0;
          cx.fillStyle = token("print");
          cx.fillRect(at - 1, LINE - 9 - grown, 2, 18 + grown);
          cx.beginPath();
          cx.moveTo(at - 5 - grown, LINE - 10 - grown);
          cx.lineTo(at + 5 + grown, LINE - 10 - grown);
          cx.lineTo(at, LINE - 3);
          cx.closePath();
          cx.fill();
        }}
      />
      <If when={pointed() !== null}>
        <Preview session={session} time={pointed() ?? 0} slack={slack()} x={placeOf(pointed() ?? 0)} room={width()} />
      </If>
    </View>
  );
}

/** The picture of a moment, on a piece of film, with its time printed below. */
function Preview(props: { session: Session; time: number; slack: number; x: number; room: number }) {
  const { session } = props;
  const picture = signal<string | null>(null);
  /** As far apart as makes a difference to see. */
  const moment = computed(() => {
    const step = Math.max(0.5, session.duration() / Math.max(200, props.room / 3));
    return Math.min(Math.round(props.time / step) * step, Math.max(0, session.duration() - 0.5));
  });
  /** From some servers a moment comes only after all before it: this one has, or will in a second. */
  const here = computed(() => {
    const now = session.opened();
    // It is looked at again as more comes in.
    if (!session.net() || !now?.cached) return true;
    return (Player.comes(now.id, session.landing(moment(), props.slack)) ?? 0) <= 1;
  });
  const able = () => !!session.opened()?.stills && here();

  effect(() => {
    const now = session.opened();
    const time = moment();
    if (!now?.stills || !here()) return;
    untracked(() => {
      // While the video itself waits for the network, it goes first.
      if (now.remote && session.waiting()) return;
      // What it shows is where it will go on.
      void Player.preview(now.id, session.landing(time, props.slack))
        .then((path) => {
          if (path && session.opened() === now) picture.set(path);
        })
        .catch(() => {});
    });
  });

  const box = () => {
    const size = session.size() ?? { width: 16, height: 9 };
    const high = Math.min(WIDTH, Math.round((WIDTH * size.height) / size.width));
    const wide = Math.round((high * size.width) / size.height);
    return { width: wide, height: high };
  };
  const wide = () => (able() ? box().width + 8 : 72);
  const left = () => Math.min(Math.max(0, props.room - wide()), Math.max(0, props.x - wide() / 2));

  return (
    <View
      class="pointer-events-none absolute items-center rounded-control border border-border bg-film p-[3px] shadow-lg"
      style={{ bottom: HEIGHT - LINE + 16, left: left(), width: wide() }}
    >
      <If when={able()}>
        <View class="overflow-hidden rounded-frame bg-film-frame" style={box()}>
          <If when={picture()}>
            {(path) => <Image src={path()} fadeDuration={0} class="absolute inset-0 object-cover" />}
          </If>
        </View>
      </If>
      <Text allowFontScaling={false} class="py-0.5 font-mono text-code text-print">
        {session.duration() >= 3600 ? timecode(props.time) : clock(props.time, session.duration())}
      </Text>
    </View>
  );
}
