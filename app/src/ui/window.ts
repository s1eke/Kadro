// The window, whose title bar the app draws itself.
import { System } from "kadro-native";
import { platform } from "nsh";
import { titleBar as area, type TitleBarOptions } from "nsh/desktop";

/** The title bar, with the window's own buttons in it or without them. `nsh.json` has the same for the first moment. */
export const titleBar = (buttons = true): TitleBarOptions => ({
  style: "hidden",
  height: 52,
  controls: buttons ? "system" : "app",
  // As far from a Mac's window's side as from its top. Elsewhere they stand well by themselves.
  controlsOffset: platform.os === "macos" ? { x: 19, y: 19 } : undefined,
});

/** The pointer is on the window's own buttons. As far as the app is told it has left the window then, on Windows and Linux. */
export const onButtons = async () =>
  (platform.os === "windows" || platform.os === "linux") &&
  (await System.isPointerOnButtons(area().right, area().height));
