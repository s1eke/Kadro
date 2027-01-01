// Whether the user brought the pointer to where it is. What comes to lie beneath one that rests, as a page comes back or
// is scrolled, or as the window opens, is not what they point at.
import type { Point, PressEvent } from "nsh";

/** How long after a move others may hear of it, in milliseconds. */
const JUST = 50;
/** As long as systems take to open a window, with some to spare. It grows, so a pointer that rests is elsewhere in it. */
export const OPENS = 500;

/** What is heard of it first tells only where it is. */
let last: Point | undefined;
let moved = 0;
let open = 0;

/** For the app, once its window begins to open. */
export const windowOpens = () => void (open = performance.now() + OPENS);

/** For what is around everything: that is where the pointer is now. */
export function pointerAt({ x, y }: Point) {
  if (last?.x === x && last.y === y) return;
  if (last) moved = performance.now();
  last = { x, y };
}

/** Whether it was moved to there just now. */
export function broughtTo({ x, y }: Point) {
  const now = performance.now();
  if (!last || now < open) return false;
  return x !== last.x || y !== last.y || (now - moved < JUST && moved > open);
}

/** As long as the second click of two may come after the first, in milliseconds. */
export const TWICE = 500;

/** Whether a press is the second of a double click. It falls on what lies there since the first: that was not meant. */
export const isSecond = ({ clickCount }: PressEvent) => clickCount > 1;
