import { type Bounds, effect, signal, untracked, View, type ViewRef } from "nsh";
import { SEAT } from "./motion";

/**
 * One ground for all of a few things, which slides to the one that is chosen. `Seat` goes before them, in the view they
 * are all in, and each tells where it lies: `onLayout={lay(key)}`.
 */
export function useSeat<K>(chosen: () => K) {
  const places = signal<ReadonlyMap<K, Bounds>>(new Map());
  let seat: ViewRef | undefined;
  effect(() => {
    chosen();
    // When the things get another size it is where they are at once: nobody chose anything.
    untracked(() => seat?.animateLayout({ type: "spring", ...SEAT }));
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
