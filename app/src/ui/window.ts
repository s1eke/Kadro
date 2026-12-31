// The window, whose title bar the app draws itself.
import { System } from "kadro-native";
import { cleanup, effect, platform, Storage } from "nsh";
import { currentWindow, titleBar as area, type TitleBarOptions, Window, type WindowPlacement } from "nsh/desktop";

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

/**
 * The window opens where it was last time. The screen may have less room by now, with everything on it made larger, or
 * be another one: the window would reach under the taskbar then, and the player's buttons with it. NSH only sees to it
 * that its title bar can be taken. Linux' desktops leave no window like that.
 */
export function fitScreen() {
  if (platform.os !== "windows") return;
  const win = currentWindow();
  let done = false;
  effect(() => {
    const now = win.state();
    if (done || !now?.display || now.mode !== "normal") return;
    done = true;
    const { origin, size } = now.bounds;
    const room = now.display.visibleBounds;
    const width = Math.min(size.width, room.size.width);
    const height = Math.min(size.height, room.size.height);
    if (width === size.width && height === size.height) return;
    const x = Math.max(room.origin.x, Math.min(origin.x, room.origin.x + room.size.width - width));
    const y = Math.max(room.origin.y, Math.min(origin.y, room.origin.y + room.size.height - height));
    queueMicrotask(() => win.setBounds({ origin: { x, y }, size: { width, height } }));
  });
}

/** Where NSH keeps how the window is, for `restoreBounds`. */
const KEPT = "nsh.window:main";
/** Where Kadro does, as long as the window does not fill the screen. */
const BEFORE = "window.before";

/**
 * Kadro may be closed while a film fills the screen, or go down with the computer. Its window would fill the screen the
 * next time too, with the library in it and without its buttons. So it opens as it was before that. This is to be done
 * before it opens: nobody sees anything of it then.
 */
export async function leaveFullScreen() {
  const kept = await Storage.getItem(KEPT);
  if (!kept || JSON.parse(kept).mode !== "fullScreen") return;
  const last = await Storage.getItem(BEFORE);
  await (last ? Storage.setItem(KEPT, last) : Storage.removeItem(KEPT));
}

/** How the window was when it last did not fill the screen. */
let before: WindowPlacement | null = null;

/** Keeps that, for the next time that Kadro starts as well. */
export function keepPlace() {
  if (!platform.desktop) return;
  const win = currentWindow();
  effect(() => {
    const now = win.state()?.placement;
    if (!now || now.mode === "fullScreen") return;
    before = now;
    void Storage.setItem(BEFORE, JSON.stringify(now)).catch(() => {});
  });
}

/** What the window goes back to when it fills the screen no longer. The player does not know: F11 is NSH's own key. */
export const modeBefore = () => before?.mode ?? "normal";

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
