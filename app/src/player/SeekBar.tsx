// The seek bar: a thin line through the whole video. Amber was seen, blue is here already. Pointed at, the line gets
// thicker, with a knob on it, the times beneath, and above the pointer the picture of that moment.
import { Canvas, computed, signal, View } from "nsh";
import { t } from "nsh/i18n";
import { touch } from "../nav";
import { clock } from "../store/format";
import { SWAP } from "../ui/motion";
import { Preview } from "./SeekPreview";
import type { Session } from "./session";
import type { Stage } from "./stage";

/** From the edges of the bar to the ends of the line: the knob needs room. */
const PAD = 10;
/** Where the line lies, and how high the bar is. It takes the pointer all over, so that the line is easy to hit. */
const LINE = touch ? 18 : 12;
const HEIGHT = touch ? 48 : 36;

/** While somebody points at the bar, holds it, or has come to it with the keyboard. */
const pointed = (...classes: string[]) =>
  ["group-hover:", "group-focus-visible:", "group-active:"].flatMap((when) => classes.map((name) => when + name)).join(" ");
const THICKER = `${SWAP} ${pointed("scale-y-150")}`;
/** With a finger there is no pointing: the knob is always there, and grows under the finger. */
const KNOB = `${SWAP} ${touch ? "" : `scale-0 ${pointed("scale-100")}`} motion-safe:group-active:scale-125`;
const RISES = `${SWAP} translate-y-1 opacity-0 ${pointed("translate-y-0", "opacity-100")}`;

export function SeekBar(props: { session: Session; stage: Stage }) {
  const { session, stage } = props;
  const width = signal(0);
  /** Where the pointer is, in points from the bar's left. */
  const pointer = signal<number | null>(null);

  const total = session.duration;
  const reach = () => Math.max(1, width() - PAD * 2);
  const timeAt = (x: number) => Math.min(1, Math.max(0, (x - PAD) / reach())) * total();
  /** How far along the line a moment is, 0 to 1. */
  const part = (time: number) => (total() > 0 ? Math.min(1, Math.max(0, time / total())) : 0);
  const now = () => part(session.scrub() ?? session.time());
  /** The seconds nobody can point at more exactly than. */
  const slack = () => (total() / reach()) * (touch ? 4 : 2);
  const scrubTo = (x: number) => session.scrubTo(timeAt(x), slack());
  /** The moment pointed at. */
  const moment = computed(() => {
    if (total() <= 0) return null;
    const x = pointer();
    return session.scrub() ?? (x === null ? null : timeAt(x));
  });

  return (
    <View
      testID="seek"
      role="adjustable"
      accessible
      focusable={total() > 0}
      accessibilityLabel={t("player.position")}
      accessibilityValue={{
        min: 0,
        max: Math.round(total()),
        now: Math.round(session.time()),
        text: clock(session.time(), total()),
      }}
      accessibilityActions={[{ name: "increment" }, { name: "decrement" }]}
      onAccessibilityAction={(event) => session.seekBy(event.actionName === "increment" ? 10 : -10)}
      class="group cursor-pointer outline-none"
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
      {/* Before the line, which its shadow would darken. */}
      <If when={moment() !== null}>
        <View class="pointer-events-none absolute inset-y-0" style={{ left: PAD, right: PAD }}>
          <Preview
            session={session}
            time={moment() ?? 0}
            slack={slack()}
            x={part(moment() ?? 0) * reach()}
            room={reach()}
            above={HEIGHT - LINE + 18}
          />
        </View>
      </If>
      <View
        class={`pointer-events-none absolute h-1 overflow-hidden rounded-full bg-white/25 ${total() > 0 ? THICKER : ""}`}
        style={{ top: LINE - 2, left: PAD, right: PAD }}
      >
        <Each of={total() > 0 ? (session.net()?.buffered ?? []) : []}>
          {(here) => (
            <View
              class="absolute inset-y-0 min-w-px bg-cloud/60"
              style={{ left: `${part(here().start) * 100}%`, width: `${(part(here().end) - part(here().start)) * 100}%` }}
            />
          )}
        </Each>
        {/* It slides in from the left: nothing has to be laid out as the film goes on. */}
        <View class="absolute inset-0 rounded-full bg-seen" style={{ translate: [`${(now() - 1) * 100}%`, 0] }} />
      </View>
      <If when={total() > 0}>
        <Scale length={total()} class={RISES} />
        <If when={session.loop()}>
          {(loop) => (
            <>
              <Bracket x={PAD + part(loop().start) * reach()} />
              <If when={loop().end !== null}>
                <Bracket closing x={PAD + part(loop().end!) * reach()} />
              </If>
            </>
          )}
        </If>
        <View
          class="pointer-events-none absolute size-4"
          style={{ top: LINE - 8, left: PAD - 8, translate: [now() * reach(), 0] }}
        >
          <View
            class={`size-full rounded-full bg-white shadow-[0_1px_6px_rgba(0,0,0,0.5)] outline-offset-2 group-focus-visible:outline-2 group-focus-visible:outline-white ${KNOB}`}
          />
        </View>
      </If>
    </View>
  );
}

/** Seconds between two numbers on the scale, and between two marks. */
const SCALES = [
  [1, 0.2], [2, 0.5], [5, 1], [10, 2], [15, 5], [30, 5], [60, 10], [120, 30], [300, 60], [600, 120], [900, 300],
  [1800, 300], [3600, 600], [7200, 1800],
] as const;

/** The times beneath the line. */
function Scale(props: { length: number; class: string }) {
  return (
    <Canvas
      class={`pointer-events-none absolute inset-0 ${props.class}`}
      draw={(cx, { width }) => {
        const { length } = props;
        const span = width - PAD * 2;
        const x = (time: number) => PAD + Math.min(1, time / length) * span;
        const [major, minor] = SCALES.find(([every]) => (every / length) * span >= (touch ? 72 : 88)) ?? SCALES.at(-1)!;
        cx.strokeStyle = "rgba(255,255,255,0.6)";
        cx.fillStyle = "#ffffff";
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
          cx.moveTo(at, LINE + 5.5);
          cx.lineTo(at, LINE + (long ? 9.5 : 7.5));
          if (long && n > 0 && x(length) - at > 24) cx.fillText(clock(n * minor), at, LINE + 11.5);
        }
        cx.stroke();
      }}
    />
  );
}

/** Where the part that repeats begins, and where it ends. */
function Bracket(props: { x: number; closing?: boolean }) {
  return (
    <View
      class={`pointer-events-none absolute h-4 w-[5px] border-y-2 border-white ${props.closing ? "-ml-[5px] border-r-2" : "border-l-2"}`}
      style={{ top: LINE - 8, left: props.x }}
    />
  );
}
