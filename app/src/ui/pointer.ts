// Whether the user brought the pointer to where it is. What comes to lie beneath one that rests, as a page comes back or
// is scrolled, is not what they point at.
import type { Point } from "nsh";

/** How long after a move others may hear of it, in milliseconds. */
const JUST = 50;

let last: Point = { x: -1, y: -1 };
let moved = 0;

/** For what is around everything: that is where the pointer is now. */
export function pointerAt({ x, y }: Point) {
  if (x === last.x && y === last.y) return;
  last = { x, y };
  moved = performance.now();
}

/** Whether it was moved to there just now. */
export const broughtTo = ({ x, y }: Point) => x !== last.x || y !== last.y || performance.now() - moved < JUST;
