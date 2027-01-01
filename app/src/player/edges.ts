// How much of the picture's edges the controls take. Subtitles, cards and messages stand clear of that.
import { safeArea, windowSize } from "nsh";
import { touch } from "../nav";

const NONE = { top: 0, right: 0, bottom: 0, left: 0 };
/** What the system keeps there for itself. A window has no such edges. */
export const kept = () => (touch ? safeArea() : NONE);

/** A phone on its side: between the buttons in the middle and the seek bar there is hardly room for two lines. */
export const low = () => touch && windowSize().height < 480;

/** The title's row, and the seek bar with the row of buttons, without what the system keeps. */
export const TOP = 52;
export const bottom = () => (touch ? (low() ? 92 : 104) : 100);

/** How far up subtitles are while the controls are there. Where it is low they come close to the seek line. */
export const cleared = () => bottom() + kept().bottom + (low() ? -4 : 12);
/** Where a card over the controls stands. */
export const above = () => bottom() + kept().bottom + 24;

/** How large the button in the middle is that plays (`src/ui/touch.ts`). */
export const PLAY = 72;
