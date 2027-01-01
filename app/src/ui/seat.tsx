import { type Bounds, effect, signal, untracked, View, type ViewRef } from "nsh";
import { SEAT } from "./motion";

const SLIDES = { type: "spring", ...SEAT } as const;

/**
 * The ground of the one thing that is chosen among those that share `of`: each has it in itself while it is the one.
 * It slides over the words on its way, so it is for a ground that they are seen through.
 */
export function Seat(props: { of: string; class: string }) {
  return (
    <View
      sharedElement={props.of}
      sharedTransition={SLIDES}
      class={`pointer-events-none absolute inset-0 ${props.class}`}
    />
  );
}

/**
 * The same for one that covers what is beneath it. `Seat` goes before the things, in the view they are all in, and each
 * tells where it lies: `onLayout={lay(key)}`.
 */
export function useSeat<K>(chosen: () => K) {
  const places = signal<ReadonlyMap<K, Bounds>>(new Map());
  let seat: ViewRef | undefined;
  effect(() => {
    chosen();
    // When the things get another size it is where they are at once: nobody chose anything.
    untracked(() => seat?.animateLayout(SLIDES));
  });
  const lay =
    (key: K) =>
    ({ bounds }: { bounds: Bounds }) =>
      places.set(new Map(untracked(places)).set(key, bounds));
  const Seat = (props: { class: string }) => (
    <If when={places().get(chosen())}>
      {(place) => (
        <View
          ref={(view) => (seat = view)}
          class={`pointer-events-none absolute ${props.class}`}
          style={{
            left: place().origin.x,
            top: place().origin.y,
            width: place().size.width,
            height: place().size.height,
          }}
        />
      )}
    </If>
  );
  return { Seat, lay };
}
