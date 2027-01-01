// The light that the picture on a page throws on the walls around it (DESIGN.md, 画面的光).
import { Library } from "kadro-native";
import {
  type AnimatedNode,
  type AnimatedValue,
  cleanup,
  colorScheme,
  computed,
  createAnimatedValue,
  effect,
  signal,
  untracked,
  View,
  windowSize,
} from "nsh";
import { useCovered } from "../nav";
import { oklch, strengthOf } from "./colour";
import { moves, MS } from "./motion";

/** One light. NSH does not blend the colours of a gradient: one goes out while the next comes on. */
interface Lamp {
  turn: number;
  /** Of the left, the middle and the right third of the picture. */
  colours: readonly string[];
  on: AnimatedValue;
  /** How bright it is: as far as it is on, and less where its page was scrolled. */
  brightness: AnimatedNode;
}

/** Those that are on, or still going out. All that is lit shows the same ones, so that no edge is seen between. */
const lamps = signal<readonly Lamp[]>([]);
/** Whether any light falls on the pages. */
export const isLit = computed(() => lamps().length > 0);
/** The one that is on, and the page that it is of. */
let lit: { lamp: Lamp; page: object } | undefined;
let turns = 0;

const turn = ({ on }: Lamp, to: 0 | 1) =>
  moves() ? on.timing(to, { duration: MS.scene, easing: "easeInOut" }) : Promise.resolve(on.set(to));

/** Puts out what is lit, for these colours or for none. */
function shine(page: object, colours: readonly string[] | null, dim?: AnimatedNode) {
  const before = lit?.lamp;
  lit = undefined;
  if (colours) {
    const on = createAnimatedValue(0);
    const lamp = { turn: ++turns, colours, on, brightness: dim ? on.mul(dim) : on };
    lit = { lamp, page };
    lamps.set([...untracked(lamps), lamp]);
    void turn(lamp, 1);
  }
  if (before) void turn(before, 0).then(() => lamps.set(untracked(lamps).filter((lamp) => lamp !== before)));
}

const known = new Map<string, Promise<readonly string[] | null>>();

/** The colours of a picture. They are worked out once: another picture has another path. */
function coloursOf(path: string) {
  const before = known.get(path);
  if (before) return before;
  const colours = Library.light(path).catch(() => null);
  known.set(path, colours);
  return colours;
}

/** How far a page is scrolled when its light is at its weakest, and how much of it is left then. */
const FAR = 360;
const LEFT = 0.3;

/**
 * Has a picture throw its light, for as long as the page that asks is the one that is seen. No picture, no light. One
 * that is on its way leaves things as they are. `scrolled` is how far that page was scrolled.
 */
export function useLight(picture: () => string | null | undefined, scrolled?: AnimatedValue) {
  const covered = useCovered();
  const page = {};
  const dim = scrolled?.interpolate({ inputRange: [0, FAR], outputRange: [1, LEFT] });
  const out = () => void (lit?.page === page && shine(page, null));
  const wants = computed(() => (covered() ? null : picture()));
  effect(() => {
    const path = wants();
    if (path === undefined) return;
    if (path === null) return queueMicrotask(out);
    let wanted = true;
    cleanup(() => (wanted = false));
    void coloursOf(path).then((colours) => {
      if (!wanted) return;
      if (colours) shine(page, colours, dim);
      else out();
    });
  });
  cleanup(() => queueMicrotask(out));
}

/** Where the three lights hang: their middles, and how far they reach, as parts of the window. */
const PLACES = [
  { x: 0.2, y: 0.24, rx: 0.42, ry: 0.72 },
  { x: 0.58, y: 0.1, rx: 0.5, ry: 0.78 },
  { x: 0.98, y: 0.28, rx: 0.42, ry: 0.74 },
];
const percent = (part: number) => `${part * 100}%` as const;

/** Only the hue is the picture's. How light and how strong it is, the theme says: words have to be read on it. */
function glow(colour: string) {
  const dark = colorScheme() === "dark";
  const { chroma, hue } = strengthOf(colour);
  // Between yellow and green, a pale light looks ill.
  const ill = Math.max(0, 1 - Math.abs(hue - 118) / 45);
  const strength = Math.min(dark ? 0.09 : 0.055, chroma * 1.7) * (1 - ill / 2);
  const at = (alpha: number) => oklch(dark ? 0.42 : 0.88, strength, hue, alpha);
  const [middle, half] = dark ? [0.46, 0.2] : [0.6, 0.26];
  return `radial-gradient(closest-side, ${at(middle)}, ${at(half)} 52%, ${at(0)})`;
}

/** The light as it falls on what it lies in, which begins at `left` and `top` in the window. */
export function Light(props: { left?: number; top?: number }) {
  return (
    <View class="pointer-events-none absolute inset-0 overflow-hidden">
      <View
        class="absolute"
        style={{ left: -(props.left ?? 0), top: -(props.top ?? 0), width: windowSize().width, height: windowSize().height }}
      >
        <Each of={lamps()} key={(lamp) => lamp.turn}>
          {(lamp) => (
            <Each of={PLACES}>
              {(place, index) => (
                <View
                  class="absolute"
                  style={{
                    left: percent(place().x - place().rx),
                    top: percent(place().y - place().ry),
                    width: percent(2 * place().rx),
                    height: percent(2 * place().ry),
                    backgroundImage: glow(lamp().colours[index()]!),
                    // Each by itself: with one around the three, NSH 0.11.1 draws a whole window aside on Linux, in every
                    // frame of a page that is scrolled.
                    opacity: lamp().brightness,
                  }}
                />
              )}
            </Each>
          )}
        </Each>
      </View>
    </View>
  );
}
