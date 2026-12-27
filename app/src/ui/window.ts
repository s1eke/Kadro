// The window, whose title bar the app draws itself.
import { platform } from "nsh";
import type { TitleBarOptions } from "nsh/desktop";

/** The title bar, with the window's own buttons in it or without them. `nsh.json` has the same for the first moment. */
export const titleBar = (buttons = true): TitleBarOptions => ({
  style: "hidden",
  height: 52,
  controls: buttons ? "system" : "app",
  // As far from a Mac's window's side as from its top. Elsewhere they stand well by themselves.
  controlsOffset: platform.os === "macos" ? { x: 19, y: 19 } : undefined,
});
