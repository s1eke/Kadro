// All speeds in a row, on a tape that runs under a needle. It is drawn once, and then only moved.
import { Canvas, createAnimatedValue, effect, Text, token, untracked, View } from "nsh";
import { speed } from "../store/format";
import { moves, SEAT } from "../ui/motion";
import { FASTEST, SLOWEST } from "./session";

/** From one mark to the next: in speed, and in points. */
export const STEP = 0.05;
export const GAP = 8;

const MARKS = Math.round((FASTEST - SLOWEST) / STEP);
/** How far a speed is from the start of the tape. */
const way = (rate: number) => ((rate - SLOWEST) / STEP) * GAP;
/** The speeds with a number, and how wide that may be. */
const NAMED = Array.from({ length: Math.floor(FASTEST / 0.5) }, (_, n) => (n + 1) * 0.5);
const NAME = 48;
/** Half a number reaches over the last mark. */
const END = NAME / 2;

export function SpeedTape(props: {
  at: number;
  /** A finger has it: it goes where that goes, and does not slide. */
  held: boolean;
  /** The fastest that the network keeps up with. */
  able: number | null;
}) {
  const place = createAnimatedValue(-way(untracked(() => props.at)));
  effect(() => {
    const to = -way(props.at);
    if (props.held || !moves()) place.set(to);
    else void place.spring(to, SEAT);
  });
  return (
    <View class="pointer-events-none absolute inset-0 overflow-hidden rounded-control">
      <View
        class="absolute inset-y-0 left-1/2"
        style={{ width: way(FASTEST) + 2 * END, marginLeft: -END, transform: [{ translateX: place }] }}
      >
        <Canvas
          class="absolute inset-0"
          draw={(cx) => {
            const line = (to: number, colour: string) => {
              cx.fillStyle = colour;
              cx.beginPath();
              cx.roundRect(END, 5, way(to), 3, 1.5);
              cx.fill();
            };
            if (props.able !== null) {
              line(FASTEST, token("track"));
              line(Math.min(FASTEST, props.able), token("cloud"));
            }
            cx.fillStyle = token("foreground");
            for (let n = 0; n <= MARKS; n++) {
              const steps = Math.round(SLOWEST / STEP) + n;
              const [high, clear] = steps % 10 === 0 ? [14, 0.9] : steps % 5 === 0 ? [10, 0.6] : [6, 0.35];
              cx.globalAlpha = clear;
              cx.fillRect(END + n * GAP - 0.5, 14, 1, high);
            }
          }}
        />
        <Each of={NAMED}>
          {(rate) => (
            <Text
              class="absolute bottom-1 text-center font-mono text-code text-muted-foreground"
              style={{ left: way(rate()), width: NAME }}
              allowFontScaling={false}
            >
              {speed(rate())}
            </Text>
          )}
        </Each>
      </View>
      {/* The panel's own colour, as not every system can fade what is drawn. */}
      <View class="absolute inset-y-0 left-0 w-[30%] bg-gradient-to-r from-popover from-10% to-popover/0" />
      <View class="absolute inset-y-0 right-0 w-[30%] bg-gradient-to-l from-popover from-10% to-popover/0" />
      <View class="absolute left-1/2 top-0 -ml-[4px] h-[31px] w-2 items-center bg-popover">
        <View class="w-0.5 flex-1 rounded-full bg-foreground" />
      </View>
    </View>
  );
}
