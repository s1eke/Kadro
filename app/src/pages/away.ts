// What a page does while one of its films flies into the player, is there, and comes back.
import { computed, effect, signal, untracked } from "nsh";
import { current, origin, playerShown } from "../player/queue";
import { keyOf } from "../store/library";

/** How long a film is on its way from here into the player, with some to spare, in milliseconds. */
const FLIGHT = 500;

/**
 * Has what is on a page stay as it is while a film flies out of it. The history knows of the film by then, and would put
 * what it was pressed in to another place, where all can still see it.
 */
export function useCalm() {
  const flying = signal(false);
  effect(() => {
    if (!playerShown()) return;
    queueMicrotask(() => flying.set(true));
    const timer = setTimeout(() => flying.set(false), FLIGHT);
    return () => {
      clearTimeout(timer);
      queueMicrotask(() => flying.set(false));
    };
  });
  return <T extends object>(now: () => T) => computed<T>((before?: T) => (flying() && before ? before : now()));
}

/** What was in the player last. That changes while the player covers the page, or when it is gone again before. */
export function useLast() {
  const last = signal(untracked(current));
  effect(() => {
    const film = current();
    const timer = setTimeout(() => last.set(film), playerShown() ? FLIGHT : 0);
    return () => clearTimeout(timer);
  });
  return last;
}

/**
 * For a page with a film in several `groups` of pictures. The one that is on may be another by now, or be in the group
 * that it flew out of no longer: it flies back into one that has it.
 */
export function useWayBack<G extends string>(groups: readonly G[], has: (group: G, film: string) => boolean) {
  effect(() => {
    const film = playerShown() ? current() : null;
    const from = untracked(origin) as G;
    if (!film || !groups.includes(from) || has(from, keyOf(film.place))) return;
    const other = groups.find((group) => has(group, keyOf(film.place)));
    if (other) queueMicrotask(() => origin.set(other));
  });
}
