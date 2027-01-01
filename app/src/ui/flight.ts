// The way of a picture out of the player, back to where its film is on the page below (DESIGN.md, 动). In a list it would
// be cut off on its way: the shell shows it once more, over all of the page and in the very same place.
import { effect, signal, type ViewRef, windowSize } from "nsh";
import { sideWidth, touch } from "../nav";
import { moves, MS } from "./motion";

/**
 * The name of what flies, as props. Phones move it by themselves when the user goes back, and would show the whole film
 * with its black edges until it is there: so they blend it into the picture that it goes to.
 */
export const flying = (film: string | undefined) => (touch ? { sharedBounds: film } : { sharedElement: film });

/** How a picture looks where it is: what `Still` takes. */
export interface Look {
  src: string | null | undefined;
  title: string;
  plain?: boolean;
  class?: string;
}

interface Place {
  view: () => ViewRef | undefined;
  look: () => Look;
}

/** Where films are on the pages. Of several pictures of one the last is on the page on top. */
const places = new Map<string, readonly Place[]>();

/** A film may be in several groups of pictures on one page. */
const nameOf = (film: string, group: string | undefined) => `${group ?? ""}\n${film}`;

/** For a picture that flies: tells where it is, for its way back. Returns its `ref`. */
export function usePlace(film: () => string | undefined, group: () => string | undefined, look: () => Look) {
  let view: ViewRef | undefined;
  const place: Place = { view: () => view, look };
  effect(() => {
    const of = film();
    if (!of) return;
    const name = nameOf(of, group());
    places.set(name, [...(places.get(name) ?? []), place]);
    return () => {
      const left = places.get(name)!.filter((other) => other !== place);
      if (left.length > 0) places.set(name, left);
      else places.delete(name);
    };
  });
  return (node: ViewRef) => void (view = node);
}

/** Whether a page below has a picture of that film, at which its way into the player starts. */
export const hasPlace = (film: string | undefined, group: string | undefined) =>
  !!film && moves() && places.has(nameOf(film, group));

/** The picture on its way back. */
export interface Homing {
  film: string;
  /** The group of pictures that it goes to. */
  group: string | undefined;
  look: () => Look;
  box: { left: number; top: number; width: number; height: number };
  /** It is there, and makes way for the one on the page. */
  landed: boolean;
}

export const homing = signal<Homing | null>(null);
/** The group that it alone is in. */
export const HOME = "home";

/** Whether that film is on its way back to this group of pictures. Until it is there, its place is empty. */
export function isComing(film: string | undefined, group: string | undefined) {
  const way = homing();
  return !!way && !way.landed && way.film === film && way.group === group;
}

/** Puts the picture of a film where it is to land. False if it is nowhere to be seen on the page below. */
export async function goHome(film: string, group: string | undefined): Promise<boolean> {
  const place = moves() ? places.get(nameOf(film, group))?.at(-1) : undefined;
  const found = await place?.view()?.measure();
  if (!place || !found) return false;
  const { x: left, y: top } = found.pagePosition;
  const { width, height } = found.bounds.size;
  const [x, y] = [left + width / 2, top + height / 2];
  // Scrolled out of sight, or nearly so, it is nowhere to fly to.
  if (x < sideWidth() || x > windowSize().width || y < BAR || y > windowSize().height) return false;
  const way: Homing = { film, group, look: place.look, box: { left, top, width, height }, landed: false };
  homing.set(way);
  setTimeout(() => {
    if (homing() !== way) return;
    homing.set({ ...way, landed: true });
    setTimeout(() => homing()?.look === way.look && homing.set(null), MS.go);
  }, MS.come + MS.between);
  return true;
}

/** How high the title is that a page scrolls beneath. */
const BAR = 52;
