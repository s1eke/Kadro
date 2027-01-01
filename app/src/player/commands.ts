// What the keys, the buttons and the menu of the player do: one place, so
// that all of them do the same, and say the same.
import { Player, type SubtitleFile, System } from "kadro-native";
import { signal } from "nsh";
import { t } from "nsh/i18n";
import { touch } from "../nav";
import { attempt, reveal } from "../store/actions";
import { clock, speed, timecode } from "../store/format";
import { started } from "../store/library";
import { change, settings } from "../store/settings";
import type { IconName } from "../ui/icon";
import type { Entry } from "../ui/menu";
import { say } from "../ui/toast";
import { type Command, keyFor } from "./keys";
import { at, following, jump, queue } from "./queue";
import type { Session } from "./session";
import type { SoundState } from "./sounds";
import type { Stage } from "./stage";
import { type SubtitleState, wrongWith } from "./subtitles";
import { soundName } from "./tracks";

export type Commands = ReturnType<typeof createCommands>;

/** Those of the player while it is open. */
export const inPlayer = signal<Commands | null>(null);

/** The speeds with a button of their own. */
export const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2, 3];

export function createCommands(session: Session, stage: Stage, sounds: SoundState, subtitles: SubtitleState) {
  const { tell } = stage;

  const move = (seconds: number) => () => {
    if (!session.seekBy(seconds)) return;
    tell(clock(session.time(), session.duration()), seconds < 0 ? "rewind" : "fast-forward");
  };
  const louder = (by: number) => () => {
    const volume = Math.round(Math.min(1, Math.max(0, settings.volume() + by)) * 100) / 100;
    setVolume(volume);
  };
  function setVolume(volume: number) {
    change("volume", volume);
    if (settings.muted() && volume > 0) change("muted", false);
    sayVolume(volume);
  }
  const sayVolume = (volume: number) =>
    tell(t("player.volume", { percent: Math.round(volume * 100) }), volume > 0 ? "volume-2" : "volume-x", volume);
  const step = (by: number) => () => {
    const frame = session.step(by);
    if (frame !== null) tell(`${timecode(session.time())}:${String(frame).padStart(2, "0")}`);
  };
  const go = (by: number) => () => {
    if (jump(at() + by)) stage.wake();
  };
  const setRate = (rate: number) => {
    if (session.setRate(rate)) tell(speed(session.rate()), "gauge");
  };
  const faster = (by: number) => () => setRate(Math.round((session.rate() + by) * 10) / 10);
  const later = (by: number) => () => {
    session.setDelay(by === 0 ? 0 : session.delay() + by);
    const delay = session.delay();
    tell(delay === 0 ? t("command.subtitlesInTime") : `${t("settings.subtitles")} ${delayText(delay)}`, "captions");
  };

  const run: Record<Command, () => void> = {
    toggle: () => {
      session.toggle();
      if (session.playing()) stage.wake();
    },
    restart: session.restart,
    previous: go(-1),
    next: go(1),
    back: () => move(-settings.skip())(),
    ahead: () => move(settings.skip())(),
    backMore: move(-30),
    aheadMore: move(30),
    backMost: move(-60),
    aheadMost: move(60),
    frameBack: step(-1),
    frameAhead: step(1),
    slower: faster(-0.1),
    faster: faster(0.1),
    usualSpeed: () => setRate(1),
    louder: louder(0.05),
    softer: louder(-0.05),
    mute: () => {
      change("muted", !settings.muted());
      if (settings.muted()) tell(t("command.mute"), "volume-x");
      else sayVolume(settings.volume());
    },
    sound: () => {
      const next = sounds.following();
      if (next) void chooseSound(next.number);
    },
    fullScreen: () => stage.setFull(!stage.full()),
    capture: () => void capture(),
    facts: () => stage.facts.set(!stage.facts()),
    queue: () => stage.toggle("queue"),
    loopStart: () => {
      session.loopFrom();
      tell(t("player.loopFrom", { time: clock(session.now(), session.duration()) }), "repeat");
    },
    loopEnd: () => {
      const start = session.loop()?.start ?? 0;
      const end = session.now();
      if (!session.loopTo()) return;
      const like = session.duration();
      tell(t("player.looping", { start: clock(start, like), end: clock(end, like) }), "repeat");
    },
    loopOff: () => {
      if (!session.loop()) return;
      session.loop.set(null);
      tell(t("command.loopOff"), "repeat");
    },
    subtitles: () => {
      const on = subtitles.toggle();
      tell(t(on ? "player.subtitlesOn" : "player.subtitlesOff"), on ? "captions" : "captions-off");
      if (on) void sayWrong(on);
    },
    subtitlesEarlier: later(-0.5),
    subtitlesLater: later(0.5),
    subtitlesInTime: later(0),
  };

  /** Says what is wrong with subtitles that were chosen, if anything is. The panel tells that too, but is not open when
   * a key or the menu chose them, or when they were dropped on the film. */
  async function sayWrong(chosen: Promise<string | null>) {
    const wrong = await chosen;
    if (!wrong) return;
    subtitles.failure.set(null);
    // It may still say that they are on.
    stage.note.set(null);
    say(wrongWith(wrong), { bad: true });
  }

  /** Shows the first of these files, and has the others in the list. */
  const takeSubtitles = (files: readonly SubtitleFile[]) => sayWrong(subtitles.take(files));

  async function chooseSound(number: number) {
    if (!(await sounds.choose(number))) return;
    const now = sounds.tracks().find((track) => track.on);
    if (now) tell(soundName(now), "audio-lines");
  }

  async function capture() {
    const now = session.opened();
    if (!now?.stills) return say(t("error.unavailable"), { bad: true });
    const path = await attempt(() => Player.capture(now.id, session.now()));
    if (!path) return;
    const action = touch ? undefined : { text: t("action.reveal"), run: () => reveal(path) };
    say(t("player.captured"), { icon: "camera", action });
  }

  function fill(on: boolean) {
    if (on === stage.filling()) return;
    stage.filling.set(on);
    tell(t(on ? "player.fill" : "player.whole"), "proportions");
  }

  /** Some desktops hear the user alone, in a menu of theirs. */
  async function askToPin() {
    if (!(await System.showWindowMenu())) say(t("player.pinByHand"));
  }

  const action = (command: Command, icon?: IconName) => ({
    label: t(`command.${command}`),
    icon,
    keys: keyFor(command),
    run: run[command],
  });

  /** What the button that plays and pauses is now, wherever there is one: it says what a press does. */
  const playButton = (): { icon: IconName; label: string } => {
    // The next film begins at once.
    if (session.countdown() !== null) return { icon: "play", label: t("player.playNow") };
    // This one starts over. Nobody paused it, so `playing` is still on.
    if (session.ended()) return { icon: "rotate-ccw", label: t("action.play") };
    return session.playing() ? { icon: "pause", label: t("player.pause") } : { icon: "play", label: t("action.play") };
  };

  /** Whether there is something for a command to do. */
  function can(command: Command): boolean {
    switch (command) {
      case "previous":
        return at() > 0;
      case "next":
        return !!following();
      case "queue":
        return queue().length > 1;
      case "capture":
        return !!session.opened()?.stills;
      case "sound":
        return !!sounds.following();
      case "loopEnd":
      case "loopOff":
        return !!session.loop();
      case "subtitles":
        return subtitles.files().some((file) => file.readable);
      case "subtitlesEarlier":
      case "subtitlesLater":
      case "subtitlesInTime":
        return !!subtitles.track();
      default:
        return !session.failure();
    }
  }

  const speeds = (): Entry[] =>
    SPEEDS.map((rate) => ({ label: speed(rate), checked: rate === session.rate(), run: () => setRate(rate) }));

  /** The speeds within a menu of other things. */
  const pace = (): Entry => ({ label: `${t("keys.speed")} ${speed(session.rate())}`, icon: "gauge", more: speeds });

  /** The sounds there are to choose from. */
  const voices = (): Entry[] =>
    sounds.tracks().map((track) => ({
      label: soundName(track),
      checked: track.on,
      disabled: !track.playable,
      run: () => void chooseSound(track.number),
    }));

  /** The subtitles there are to choose from. */
  const tracks = (): Entry[] => [
    { label: t("player.noSubtitles"), checked: !subtitles.track(), run: () => void subtitles.choose("") },
    ...subtitles.files().slice(0, 12).map((file) => ({
      label: subtitles.nameOf(file),
      checked: subtitles.track()?.id === file.id,
      disabled: !file.readable,
      run: () => void takeSubtitles([file]),
    })),
  ];

  /** What is on or off. */
  const toggles = (): Entry[] => [
    { label: t("player.fill"), icon: "proportions", checked: stage.filling(), run: () => fill(!stage.filling()) },
    !touch &&
      (started()?.above
        ? { label: t("player.pin"), icon: "pin", checked: stage.pinned(), run: () => stage.pinned.set(!stage.pinned()) }
        : { label: t("menu.asks", { label: t("player.pin") }), icon: "pin", run: () => void askToPin() }),
    { ...action("facts", "info"), checked: stage.facts() },
  ];

  /** What does not need a button all the time. */
  const more = (): Entry[] => [
    can("capture") && action("capture", "camera"),
    {
      label: t("player.loop"),
      icon: "repeat",
      more: () => [
        action("loopStart"),
        { ...action("loopEnd"), disabled: !can("loopEnd") },
        { ...action("loopOff"), disabled: !can("loopOff") },
      ],
    },
    ...toggles(),
  ];

  /** The menu a secondary click on the picture opens. */
  const menu = (): Entry[] => [
    { ...action("toggle"), ...playButton() },
    can("previous") && action("previous", "skip-back"),
    can("next") && action("next", "skip-forward"),
    "-",
    pace(),
    { label: t("settings.subtitles"), icon: "captions", more: tracks },
    can("sound") && { label: t("player.sounds"), icon: "audio-lines", more: voices },
    "-",
    ...more(),
    can("queue") && action("queue", "list-video"),
    !touch && action("fullScreen", stage.full() ? "minimize" : "maximize"),
  ];

  const lists = { more, menu, pace, speeds, voices, tracks, toggles };
  return { run, can, playButton, ...lists, setRate, setVolume, fill, chooseSound, takeSubtitles };
}

/** `推后 0.5 秒`, `提前 1 秒`, `原时间`. */
export function delayText(seconds: number): string {
  if (seconds === 0) return t("player.inTime");
  return t(seconds > 0 ? "player.later" : "player.earlier", { seconds: Math.abs(seconds) });
}
