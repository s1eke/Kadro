// How things move: the table of DESIGN.md (动), as numbers and as classes. No component has a number of its own.
import { cleanup, createMotion, effect, LayoutAnimation, reduceMotion, signal, untracked } from "nsh";

/** Milliseconds. */
export const MS = {
  /** A ground or a colour changes. */
  tint: 120,
  /** Something gives way under a finger. */
  press: 180,
  /** Something turns into another thing, or moves aside. */
  swap: 240,
  /** Something comes. */
  come: 360,
  /** Something small goes. */
  go: 120,
  /** What was seen of a film makes way for the film. */
  clear: 200,
  /** The player's controls come, and go: slower than they came, for the eye is on the film. */
  show: 180,
  hide: 260,
  /** One film takes the place of another: the large picture and its light. */
  scene: 700,
  /** From one card that rises to the next. */
  between: 45,
  /** Light passes once over a picture that is on its way. */
  sweep: 1400,
  /** The pointer rests on a card. One that only passes changes nothing. */
  rest: 160,
  /** What is there sooner need not be waited for: until then nothing tells that it is on its way. */
  moment: 350,
} as const;

/** For what comes, and for what goes: nobody waits for that. */
export const SETTLE = [0.22, 1, 0.36, 1] as [number, number, number, number];
export const LEAVE = [0.4, 0, 1, 1] as [number, number, number, number];

/** The viewfinder goes a little too far and comes back. What slides under something chosen hardly does. */
export const FRAMING = { stiffness: 420, damping: 30, mass: 1 } as const;
export const SEAT = { stiffness: 420, damping: 36, mass: 1 } as const;

const still = "motion-reduce:transition-none";

export const TINT = `transition-colors duration-${MS.tint} ease-out`;
export const FADE = `transition-opacity duration-${MS.tint} ease-out ${still}`;
/** Pills and cards give way a little. Round buttons are small, and do so more. */
export const PRESS = `transition duration-${MS.press} ease-settle motion-safe:active:scale-97`;
export const PRESS_ROUND = `transition duration-${MS.press} ease-settle motion-safe:active:scale-94`;
/** The picture of a card, whose `group` is pressed. Without motion it gets darker. */
export const GROUP_PRESS = `transition duration-${MS.press} ease-settle motion-safe:group-active:scale-97 motion-reduce:group-active:opacity-80`;
/** A picture comes closer within its frame as the `group` around it is pointed at. */
export const CLOSER = `transition-transform duration-${MS.scene} ease-settle motion-safe:group-hover:scale-104`;
/** Those behind the first of a stack come out a little further as the `group` around it is looked at, the last one most. */
export const PEEKS = ["-translate-y-[3px]", "-translate-y-1.5"].map(
  (out) =>
    `transition-transform duration-${MS.swap} ease-settle motion-safe:group-hover:${out} motion-safe:group-focus-visible:${out}`,
);
/** What is for the pointer alone comes with it, and goes with it. */
export const WITH_POINTER = `transition duration-${MS.press} ease-settle ${still}`;
/** For what is taken away once it is out of sight. */
export const FADE_AWAY = `transition-opacity duration-${MS.go} ease-leave ${still}`;
/** For what was seen of a film, as the film itself is there. */
export const CLEARS = `transition-opacity duration-${MS.clear} ${still}`;
export const SWAP = `transition duration-${MS.swap} ease-settle ${still}`;
export const COME = `transition duration-${MS.come} ease-settle ${still}`;
/** What pops up starts a little smaller, and is out of the way before it is small again. */
export const SMALLER = "scale-96 opacity-0";
export const GONE = `scale-98 opacity-0 duration-${MS.go} ease-leave`;
export const ON_FRAMING = `transition ease-spring-[${FRAMING.stiffness},${FRAMING.damping}] ${still}`;
/** A viewfinder closes in on what the `group` around it is, and is gone sooner than it came. */
export const FRAMED = [
  `scale-106 opacity-0 transition duration-${MS.go} ease-leave ${still}`,
  ...["group-hover:", "group-focus-visible:"].map(
    (when) => `${when}scale-100 ${when}opacity-100 ${when}ease-spring-[${FRAMING.stiffness},${FRAMING.damping}]`,
  ),
].join(" ");

/** What stands on a film comes and goes. The controls do so with a short `way` from their edge: `-translate-y-2`. */
export const onFilm = (shown: boolean, way = "") =>
  `transition ${still} ${
    shown ? `duration-${MS.show} ease-settle` : `pointer-events-none opacity-0 ${way} duration-${MS.hide} ease-leave`
  }`;

/**
 * Lines make way as the controls come. They go back slowly, or they would stand on what is not gone yet. (Not after a
 * delay: on Android they jump to the end of their way, and begin it when the delay is over.)
 */
export const stepAside = (away: boolean) =>
  `transition-transform ${still} ${away ? `duration-${MS.show} ease-settle` : `duration-${MS.come} ease-in-out`}`;

/** Whether to move at all: some ask their system for less. Motions and `animateLayout` ask by themselves. */
export const moves = () => !reduceMotion();

/** From how far below its place a card rises. */
export const RISE = 18;

/** Something rises into its place, `index` steps after the first. To be made in the component that shows it. */
export const come = (index = 0) =>
  createMotion({
    enter: { keyframes: { opacity: [0, 1], translateY: [RISE, 0] }, duration: MS.come, easing: SETTLE },
    delay: Math.min(index, 10) * MS.between,
  }).style;

/** One film comes over another, and settles into the frame. */
export const SCENE_COMES = {
  from: { opacity: 0, scale: 1.06 },
  motion: { keyframes: { opacity: [0, 1], scale: [1.06, 1] }, duration: MS.scene, easing: SETTLE },
};

/** A film's picture goes back from the player to where it is on a page. */
export const FLIES = { type: "bezier", bezier: SETTLE, duration: MS.come } as const;

/** A question rises over the page. To be made in what is made when it is asked. */
export const rise = () =>
  createMotion({
    enter: { keyframes: { translateY: [10, 0], scale: [0.96, 1] }, duration: MS.come, easing: SETTLE },
  }).transform;

/** What needs no way is softly there: a shade over the page, a small picture on a film. To be made in what is made when it comes. */
export const appear = () =>
  createMotion({ enter: { keyframes: { opacity: [0, 1] }, duration: MS.press, easing: SETTLE } }).style;

/** A panel springs in from the side of the window that it stands at, and is gone sooner than it came. */
export const fromSide = (shown: boolean) =>
  `transition ${still} ${
    shown
      ? `ease-spring-[${SEAT.stiffness},${SEAT.damping}]`
      : `pointer-events-none translate-x-8 opacity-0 duration-${MS.go} ease-leave`
  }`;

/** The bars on what plays: how high each is in turn, in how many milliseconds, and how high while nothing is heard. */
export const DANCE = [
  { steps: [0.45, 1, 0.5, 0.8, 0.45], ms: 1150, rest: 0.45 },
  { steps: [1, 0.4, 0.85, 0.3, 1], ms: 1400, rest: 0.85 },
  { steps: [0.6, 0.9, 0.35, 1, 0.6], ms: 1000, rest: 0.6 },
] as const;

/**
 * Does something once what begins to move now has done so for `ms`. That begins with the next frame, and where much
 * changes the frame takes a while. Returns what calls it off.
 */
export function afterwards(run: () => void, ms: number) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const first = requestAnimationFrame(() => (timer = setTimeout(run, ms)));
  return () => {
    cancelAnimationFrame(first);
    clearTimeout(timer);
  };
}

/**
 * Whether something is there: for as long as it is `wanted`, and then until it is out of sight. What moves for a page
 * that comes does so `after` its first frame: in that, it would jump.
 */
export function useStay(wanted: () => boolean, after = false) {
  const there = signal(untracked(wanted));
  effect(() => {
    const now = wanted();
    if (now && !after) return queueMicrotask(() => there.set(true));
    return afterwards(() => there.set(now), !now && moves() ? MS.go : 0);
  });
  return there;
}

/** A message comes in from the edge it stands at, and leaves the way it came. To be made in the component that shows it. */
export function fromEdge(leaving: () => boolean, upper: () => boolean) {
  const out = (way: number) => (upper() ? -way : way);
  const enter = untracked(() => ({ keyframes: { opacity: [0, 1], translateY: [out(32), 0] }, spring: SEAT }));
  const motion = createMotion({ enter });
  effect(() => {
    if (!leaving()) return;
    const translateY = [0, untracked(() => out(12))];
    motion.play({ keyframes: { opacity: [1, 0], translateY }, duration: MS.go, easing: LEAVE });
  });
  return motion.style;
}

/** Of a list one row goes, or takes another place: the others slide to where they are then. To be called with the change. */
export const rearrange = () =>
  LayoutAnimation.configureNext({
    duration: MS.swap,
    update: { type: "bezier", bezier: SETTLE },
    delete: { type: "easeOut", property: "opacity", duration: MS.go },
  });

/** What is in a sheet makes way for something else, and the sheet takes the height of that. To be called with the change. */
export function exchange() {
  if (!moves()) return;
  LayoutAnimation.configureNext({
    duration: MS.swap,
    create: { type: "easeOut", property: "opacity" },
    update: { type: "bezier", bezier: SETTLE },
  });
}

/** What passes others on its way there is seen once it is nearly in its place. */
export const ARRIVES = { keyframes: { opacity: [0, 0, 1] }, duration: MS.swap };

/** The lists that came since Kadro was started. */
const came = new Set<string>();

/**
 * For a list: what is there when it comes rises, one after another, behind the `after` that come before it on its page.
 * What is scrolled to later is just there. So is all of it for who comes back to it: a list comes once under its name.
 */
export function useComing(name: string, after = 0) {
  const again = came.has(name);
  came.add(name);
  let first: number | undefined;
  return (index: number) => {
    const now = performance.now();
    first ??= now;
    return again || now - first > MS.come ? undefined : come(after + index);
  };
}

export interface Turn<T> {
  it: T;
  /** Which of them it is: 0 was there from the start, and takes nobody's place. */
  turn: number;
}

/**
 * One thing after another in one place. For as long as the change `takes`, in milliseconds, both are there, the new one
 * last. Without motion that is no time at all, unless the one before `stays` all the same.
 */
export function useTurns<T>(now: () => T, takes: number, stays = moves): () => readonly Turn<T>[] {
  const shown = signal<readonly Turn<T>[]>([{ it: untracked(now), turn: 0 }]);
  let timer: ReturnType<typeof setTimeout> | undefined;
  const change = (it: T) => {
    const last = shown().at(-1)!;
    if (last.it === it) return;
    const next = { it, turn: last.turn + 1 };
    clearTimeout(timer);
    if (!stays()) return shown.set([next]);
    shown.set([...shown(), next]);
    timer = setTimeout(() => shown.set([next]), takes);
  };
  effect(() => {
    const it = now();
    queueMicrotask(() => change(it));
  });
  cleanup(() => clearTimeout(timer));
  return shown;
}
