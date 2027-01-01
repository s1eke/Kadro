// How much of the picture's edges the controls take. Subtitles, cards and messages stand clear of that.
import { safeArea } from "nsh";
import { touch } from "../nav";

const NONE = { top: 0, right: 0, bottom: 0, left: 0 };
/** What the system keeps there for itself. A window has no such edges. */
export const kept = () => (touch ? safeArea() : NONE);

/** The title's row, and the seek bar with the row of buttons, without what the system keeps. */
export const TOP = 52;
export const bottom = () => (touch ? 104 : 100);
