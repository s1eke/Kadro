// The window, whose title bar the app draws itself.
import { System } from "kadro-native";
import { cleanup, platform } from "nsh";
import { currentWindow, titleBar as area, type TitleBarOptions, Window } from "nsh/desktop";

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

/** How long the app stays at most once its window is closed, for what is still to be done, in milliseconds. */
const STAYS = 2000;

/** Goes up when the user closes the window, and when Kadro is asked for. */
let turn = 0;

/** Has something done when the user closes the window, before the app goes. The window is out of sight at once: nobody waits for it. */
export function beforeClosing(last: () => Promise<unknown>) {
  const win = currentWindow();
  win.set({ closeOnPress: false });
  win.on("closePress", async () => {
    const mine = ++turn;
    win.hide();
    const done = last().catch(() => {});
    await Promise.race([done, new Promise((late) => setTimeout(late, STAYS))]);
    if (turn === mine) win.close();
  });
  cleanup(() => win.set({ closeOnPress: true }));
}

/** Kadro is asked for: its window comes to the front, or back. */
export function show() {
  turn += 1;
  Window.get("main")?.focus();
}
