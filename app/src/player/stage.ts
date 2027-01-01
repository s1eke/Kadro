// What the player's page shows over the picture, and when.
import { System } from "kadro-native";
import { cleanup, computed, effect, linkedSignal, platform, screenReaderEnabled, signal, untracked } from "nsh";
import { currentWindow, windowState } from "nsh/desktop";
import { touch } from "../nav";
import type { IconName } from "../ui/icon";
import { MS } from "../ui/motion";
import { modeBefore, onButtons, titleBar } from "../ui/window";
import type { Session } from "./session";

export type PanelName = "speed" | "subtitles" | "queue";

/** How long the controls stay after the last thing the user did. */
const REST = 2500;

/** A word on what just happened: `1.6×`, `音量 65%`. */
export interface Note {
  text: string;
  icon?: IconName;
  /** How much there is of what it tells: 1 is all. */
  level?: number;
}

/** The window stays above the others while a film is shown, this one or a later one. */
const pinned = signal(false);

export type Stage = ReturnType<typeof createStage>;

export function createStage(session: Session, isOnButtons: () => boolean | Promise<boolean> = onButtons) {
  const awake = signal(true);
  const panel = signal<PanelName | null>(null);
  /** The menu of one of the controls is open. */
  const menu = signal(false);
  const note = signal<Note | null>(null);
  /** The pointer is on the seek bar. */
  const pointing = signal(false);
  /** Phones: the user turned the picture on its side, however they hold the phone. */
  const turned = signal(false);
  /** The picture covers the whole window, and loses its edges for that. */
  const filling = signal(false);
  /** What the film is stands on the picture, until it is told to go. */
  const facts = signal(false);

  /** A film that stands still keeps the controls, until a tap puts them away to look at the picture. */
  const still = linkedSignal(() => !session.playing());

  const shown = computed(
    () =>
      awake() || pointing() || panel() !== null || menu() || still() || session.ended() || session.scrub() !== null ||
      // Nothing is behind them, and the way back is among them.
      session.failure() !== null ||
      // Who hears the screen instead of seeing it finds nothing there without them.
      screenReaderEnabled(),
  );

  let rest: ReturnType<typeof setTimeout> | undefined;
  /** Goes up with all that the user does. */
  let turn = 0;
  function begin() {
    clearTimeout(rest);
    return ++turn;
  }
  /** The user did something: the controls are there for a while. */
  function wake() {
    begin();
    awake.set(true);
    still.set(!untracked(session.playing));
    rest = setTimeout(left, REST);
  }
  function sleep() {
    begin();
    awake.set(false);
  }
  /** The pointer left, or rests. On the window's buttons it can only press one while they are there. */
  async function left() {
    const mine = begin();
    const there = await isOnButtons();
    if (turn !== mine) return;
    if (!there) return sleep();
    awake.set(true);
    rest = setTimeout(left, 200);
  }
  /** Phones: a tap on the picture while they show. */
  function putAway() {
    sleep();
    still.set(false);
  }
  wake();

  let last = { x: -1, y: -1 };
  /** The pointer moved. Showing and hiding things under one that rests is told as a move too. */
  function moved(at: { x: number; y: number }) {
    if (Math.abs(at.x - last.x) + Math.abs(at.y - last.y) < 2) return;
    last = at;
    wake();
  }

  let fading: ReturnType<typeof setTimeout> | undefined;
  function tell(text: string, icon?: IconName, level?: number) {
    clearTimeout(fading);
    note.set({ text, icon, level });
    fading = setTimeout(() => note.set(null), 900);
  }

  const win = touch ? null : currentWindow();
  const full = () => windowState()?.mode === "fullScreen";
  function setFull(on: boolean) {
    if (win && on !== full()) win.setMode(on ? "fullScreen" : modeBefore());
  }

  // GTK leaves that to the desktop.
  const above = (on: boolean) =>
    platform.os === "linux" ? System.keepAbove(on) : win?.set({ level: on ? "floating" : "normal" });
  effect(() => {
    if (!pinned()) return;
    above(true);
    return () => above(false);
  });

  // The window's own buttons come and go with the controls.
  const buttons = (on: boolean) => win?.set({ titleBar: titleBar(on) });
  effect(() => {
    if (!win) return;
    if (shown()) {
      buttons(true);
      return;
    }
    const timer = setTimeout(() => buttons(false), MS.hide);
    return () => clearTimeout(timer);
  });

  cleanup(() => {
    begin();
    clearTimeout(fading);
    buttons(true);
  });

  return {
    panel, menu, note, pointing, turned, filling, facts, pinned, shown, wake, left, putAway, moved, tell, full, setFull,
    toggle: (name: PanelName) => panel.set(panel() === name ? null : name),
  };
}
