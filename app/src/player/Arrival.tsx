// What is seen of a film until the film itself is there: its still, or the ground of one that there is no picture of.
import { batch, cleanup, computed, effect, signal, untracked, View } from "nsh";
import { touch } from "../nav";
import { keyOf, knownCover, knownStill, samePlace, stillOf } from "../store/library";
import { afterwards, CLEARS, MS } from "../ui/motion";
import { Still } from "../ui/picture";
import { sizeOf } from "./picture";
import { at, current, type Item, queue, setsOut } from "./queue";
import type { Session } from "./session";

/** The film that is on. While the page is made, the session has not taken it up yet. */
export const filmIn = (session: Session) => session.item() ?? current();

/** What is known of its picture. */
export function stillIn(session: Session) {
  const item = filmIn(session);
  return item ? stillOf({ ...item, media: session.opened()?.media ?? item.media }) : null;
}

/** How large its picture is. Of a film that was never open only the cover tells, which has the same shape. */
export function sizeIn(session: Session) {
  const item = filmIn(session);
  return session.size() ?? sizeOf(item?.media) ?? (stillIn(session) ? sizeOf(item && knownCover(item)) : null);
}

export type Arrival = ReturnType<typeof useArrival>;

/** When the film takes over from what is known of it. */
export function useArrival(session: Session) {
  /**
   * The still is where it belongs. A film that is in before that would be seen beside it: it is put in while the still
   * grows, so it does not grow with it. Phones move the two as one.
   */
  const flies = !touch && untracked(setsOut);
  const landed = signal(!flies);
  /**
   * The page below is out of sight, and nothing moves any more: another look for all of the app takes a frame or two,
   * and while a phone moves the picture it may cost the film its surface.
   */
  const covers = signal(false);
  const there = () =>
    batch(() => {
      landed.set(true);
      covers.set(true);
    });
  // Phones move the page by themselves, and tell when it is there.
  cleanup(afterwards(there, touch ? LATEST : flies ? MS.come : MS.swap));
  /** The film's own picture is there. */
  const seen = () => landed() && session.rolling() && session.pictured() && !session.lacking()?.picture;
  /** The film whose still is in. */
  const drawn = signal<string | null>(null);
  let another = false;
  effect(() => {
    if (session.ended()) another = false;
    else if (session.rolling()) another = true;
  });
  /** What is seen now is about the next film already: the card that it grows out of, or the countdown after another. */
  const expected = () => !another;
  return { landed, covers, there, seen, drawn, expected };
}

/** A page of a phone that does not tell that it is there is there by now, in milliseconds. */
const LATEST = 1000;

interface Arriving {
  session: Session;
  arrival: Arrival;
}

/** The film, and those beside it in the queue. */
const near = computed(() => {
  const all = queue().slice(Math.max(0, at() - 1), at() + 2);
  return all.filter((item, n) => all.findIndex(({ place }) => samePlace(place, item.place)) === n);
});

/**
 * The stills. One goes softly, but comes in one step: the view of the film before is gone as soon as another is wanted,
 * and between two bright films there would be a moment of black. So those beside the film have theirs in already, unseen.
 */
export const Stills = (props: Arriving) => (
  <Each of={near()} key={(item) => keyOf(item.place)}>
    {(item) => <Known {...props} item={item()} />}
  </Each>
);

function Known(props: Arriving & { item: Item }) {
  const { session, arrival } = props;
  const on = () => {
    const film = filmIn(session);
    return !!film && samePlace(film.place, props.item.place);
  };
  const still = () => (on() ? stillIn(session) : knownStill(props.item));
  return (
    <View class={`absolute inset-0 ${on() ? "" : "opacity-0"}`}>
      <View class={`absolute inset-0 ${CLEARS} ${on() && arrival.seen() ? "opacity-0" : "opacity-100"}`}>
        <If when={still()}>
          <Still
            src={still()}
            title={props.item.title}
            plain
            onSettled={() => on() && arrival.drawn.set(keyOf(props.item.place))}
            class="flex-1 bg-transparent"
          />
        </If>
      </View>
    </View>
  );
}

/** The ground over all of the window. Nothing tells the shape of such a film, so it has none that would have to change. */
export const Backdrop = (props: Arriving) => (
  <Each of={[filmIn(props.session)].filter((item) => item !== null)} key={(item) => keyOf(item.place)}>
    {(item) => <Ground {...props} item={item()} />}
  </Each>
);

function Ground(props: Arriving & { item: Item }) {
  const { session, arrival } = props;
  /** Between two films it would only flash up if the next is there soon. */
  const due = signal(untracked(arrival.expected));
  const timer = setTimeout(() => due.set(true), MS.moment);
  cleanup(() => clearTimeout(timer));
  /** As long as no still is known, and then until that is in. Where one is known from the beginning, nothing comes. */
  const needed = computed<boolean>(
    (before) => !stillIn(session) || (before === true && arrival.drawn() !== keyOf(props.item.place)),
  );
  const shown = () => due() && needed() && !arrival.seen();
  return (
    <View
      testID="ground"
      class={`pointer-events-none absolute inset-0 ${CLEARS} ${shown() ? "opacity-100" : "opacity-0"}`}
    >
      {/* The title is the one that its card has, or the colour would change when its server tells another. */}
      <Still src={null} title={props.item.title} loading={shown() && !session.failure()} plain class="flex-1" />
    </View>
  );
}
