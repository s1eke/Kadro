// What of the row of controls there is room for. The button that plays stands in the middle of the window whatever is
// at its sides, so each of them has one half, and what is too much for one of them goes.

/** What may go, in this order. */
export interface Row {
  /** The volume's slider. */
  slider: boolean;
  /** Back and ahead. */
  skip: boolean;
  /** The films before and after. */
  around: boolean;
  /** The speed, and the end of a loop. The menu has them then. */
  speed: boolean;
  /** How long the film is, after the time. */
  total: boolean;
}
const ORDER = ["slider", "skip", "around", "speed", "total"] as const;

/** How far the row is from the sides of the window. */
export const edge = (width: number) => (width < 640 ? 16 : 28);

// In points, as `Controls.tsx` lays them out.
const BUTTON = 36;
const PLAY = 52;
/** The ground of the button at the end of the row reaches over the edge: its icon stands on it. */
const OVER = 8;
/** `1.25×` */
const SPEED = 56;
const SLIDER = 84;
const DIGIT = 7.2;

/** `digits`: of the film's length. */
export function fitting(width: number, film: { others: boolean; loop: boolean; digits: number }): Row {
  const row: Row = { slider: true, skip: true, around: film.others, speed: true, total: true };
  const fits = () => {
    const beside = (row.skip ? BUTTON + 8 : 0) + (row.around ? BUTTON + 8 : 0) + (row.skip || row.around ? 4 : 0);
    const half = width / 2 - edge(width) + OVER - PLAY / 2 - beside;
    const time = DIGIT * (row.total ? 2 * film.digits + 3 : film.digits);
    const left = BUTTON + (row.slider ? SLIDER + 16 : 8) + time + 12;
    const buttons = 3 + Number(film.others) + Number(film.loop && row.speed);
    const right = buttons * BUTTON + (row.speed ? SPEED + 4 * (buttons + 1) : 2 * (buttons - 1) + 4);
    return left <= half && right <= half;
  };
  for (const next of ORDER) {
    if (fits()) break;
    row[next] = false;
  }
  return row;
}
