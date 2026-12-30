// One video playing: where it stands, and what can be done to it. NSH's
// `Video` plays it; the page shows what is told here.
import { type Held, type Lacks, Library, type Opened, Player, type Progress, System } from "kadro-native";
import { batch, cleanup, computed, effect, lifecycle, platform, signal, untracked, type VideoRef } from "nsh";
import { touch } from "../nav";
import { known } from "../store/actions";
import { isLocal, samePlace } from "../store/library";
import { settings } from "../store/settings";
import { codeOf } from "../store/words";
import { at, beginning, current, following, type Item, jump, taste, turn } from "./queue";

export const SLOWEST = 0.25;
export const FASTEST = 4;

/** On Linux `Video` plays through Kadro's own media backend, which is told what `Video` cannot be: the speed. */
export const playerIsOurs = platform.os === "linux";

/** A part that plays over and over. Without an end it is not chosen yet. */
export interface Loop {
  start: number;
  end: number | null;
}

/** What Android says when its media service fell over. All players on the device share it, and one broken film is enough. It is back in a moment. */
const FELL_OVER = /^media error 100\b/;

/** Seconds the countdown leader runs before the next video. */
const COUNTDOWN = 3;

/** Frames a second, where the video does not say. */
const USUAL_FRAMES = 24;

/** After how many seconds of playing it is asked what is missing, and how often from then on. */
const LOOKED = [3, 6];
const LOOKS = 10;

export type Session = ReturnType<typeof createSession>;

/** Plays what `turn` calls for, until `shown` says that the page goes. */
export function createSession(shown: () => boolean) {
  const item = signal<Item | null>(null);
  const opened = signal<Opened | null>(null);
  /** The user wants it to play. */
  const playing = signal(true);
  /** Its length and the size of its picture are known. */
  const loaded = signal(false);
  /** It has begun: its own picture is on the screen. */
  const rolling = signal(false);
  const ended = signal(false);
  const time = signal(0);
  const duration = signal(0);
  const size = signal<{ width: number; height: number } | null>(null);
  const rate = signal(1);
  /** A finger holds the picture, for another speed as long. */
  const held = signal(false);
  /** The code of why it does not play. */
  const failure = signal<string | null>(null);
  /** Its formats that this device cannot play: it plays on without, or failed for that. */
  const lacking = signal<Lacks | null>(null);
  /** There is a picture in it. */
  const pictured = signal(true);
  /** How it comes in, when it is not from this device. */
  const net = signal<Progress | null>(null);
  /** What is to pause until there is enough to go on, where the player cannot tell. */
  const short = signal<() => Held>(() => ({ videos: [] }));
  void Player.held().then((videos) => short.set(videos));
  const buffering = signal(false);
  /** Its clock does not go on. */
  const still = signal(false);
  const loop = signal<Loop | null>(null);
  /** The place the seek bar is held at. */
  const scrub = signal<number | null>(null);
  /** The subtitles the user chose, as `Media.subtitle`. */
  const subtitle = signal<string | null>(null);
  /** Seconds they come later. */
  const delay = signal(0);
  /** The number of the sound the user chose, as `Media.sound`. */
  const sound = signal<number | null>(null);
  /** Which of its sounds it is to begin with is being settled. */
  const tuning = signal(false);
  /** Seconds until the next video begins. */
  const countdown = signal<number | null>(null);
  /** Where it went on by itself, and not from the start. */
  const resumed = signal<number | null>(null);

  const speed = computed(() => (held() ? settings.heldSpeed() : rate()));
  const remote = () => opened()?.remote ?? (!!item() && !isLocal(item()!.place));
  /** The picture follows the seek bar while it is held: only where that costs nothing. */
  const follows = () => scrub() !== null && !remote();
  const dry = computed(() => !!opened() && short()().videos.includes(opened()!.id));
  const paused = () => !playing() || follows() || dry() || tuning();
  /** It should play, and does not yet. Data may be late for the player and not for the viewer: it has some in hand. */
  const starved = () => dry() || buffering() || (still() && !!net()?.waiting);
  const waiting = computed(
    () => playing() && !ended() && !failure() && !follows() && (!rolling() || starved()),
  );
  const running = computed(() => rolling() && !paused() && !ended() && !failure() && !waiting());
  /** Since when. */
  const since = computed(() => (running() ? performance.now() : 0));

  let video: VideoRef | undefined;
  /** Where the player said it is, and when. */
  let told = { time: 0, at: 0 };
  /** Where it was sent, and where it was or was on its way to. It may still tell of those. */
  let sent: { to: number; was: number[]; until: number } | null = null;
  /** The last place it told, and how often in a row. */
  let last = { time: -1, times: 0 };
  let start = 0;
  /** Whether what is opened next begins to play. */
  let plays = true;
  let frames = USUAL_FRAMES;
  /** Seconds it has played. */
  let played = 0;

  const tell = (now: number) => {
    told = { time: now, at: performance.now() };
    time.set(now);
  };

  /** Where it is at this moment, between two reports too. */
  function now(): number {
    if (!running()) return time();
    // It may have waited for data after the last one.
    const gone = ((performance.now() - Math.max(told.at, since())) / 1000) * speed();
    return Math.min(told.time + Math.max(0, gone), duration() || Infinity);
  }

  // Opening and closing

  effect(() => {
    turn();
    const next = untracked(current);
    const from = untracked(beginning);
    if (next) queueMicrotask(() => void open(next, from));
  });
  effect(() => {
    if (!shown()) queueMicrotask(close);
  });
  cleanup(close);

  let closed = false;

  async function open(next: Item, from: number | null) {
    if (closed) return;
    const mine = turn();
    const before = item();
    if (before && samePlace(before.place, next.place) && loaded() && !failure()) {
      // It is on already.
      playing.set(true);
      seek(from ?? 0);
      return;
    }
    leave();
    frames = USUAL_FRAMES;
    played = 0;
    start = from ?? (settings.resume() ? (next.media?.resume ?? 0) : 0);
    batch(() => {
      item.set(next);
      playing.set(plays);
      loaded.set(false);
      rolling.set(false);
      ended.set(false);
      buffering.set(false);
      still.set(false);
      failure.set(null);
      lacking.set(null);
      pictured.set(true);
      net.set(null);
      loop.set(null);
      scrub.set(null);
      countdown.set(null);
      resumed.set(null);
      subtitle.set(next.media?.subtitle ?? null);
      delay.set(next.media?.subtitleDelay ?? 0);
      sound.set(next.media?.sound ?? null);
      tuning.set(false);
      rate.set(settings.keepSpeed() ? (next.media?.rate ?? 1) : 1);
      duration.set(next.media?.duration ?? next.duration ?? 0);
      size.set(sizeOf(next.media));
      tell(start);
    });
    plays = true;
    try {
      const ready = await Player.open(known(next));
      const { media } = ready;
      const wanted = () => !closed && mine === turn();
      const left = from ?? (settings.resume() ? (media.resume ?? 0) : 0);
      const place = wanted() && ready.cached && left > 0 ? await Player.resume(ready.id, left) : left;
      if (!wanted()) {
        Player.close(ready.id, 0, 0);
        return;
      }
      start = place;
      const usual = settings.keepSpeed() ? (media.rate ?? 1) : 1;
      if (ready.cached) Player.go(ready.id, start, usual, media.duration ?? duration());
      if (playerIsOurs) Player.setRate(ready.src, usual);
      // Kadro's own backend can be told before it opens it, and takes no sound that nothing decodes. Android's
      // player tries the first, whatever it is, and has none at all if that fails.
      const told = playerIsOurs && media.sound !== null;
      if (told) void Player.chooseSound(ready.id, ready.src, media.sound!);
      batch(() => {
        subtitle.set(media.subtitle);
        delay.set(media.subtitleDelay);
        sound.set(media.sound);
        tuning.set(!told && (platform.os === "android" || media.sound !== null || !!taste.sound));
        rate.set(usual);
        if (media.duration) duration.set(media.duration);
        size.set(sizeOf(media) ?? size());
        tell(start);
        resumed.set(from === null && start > 0 ? start : null);
        opened.set(ready);
      });
      void Player.frameRate(ready.id).then((rate) => {
        if (rate && opened() === ready) frames = rate;
      });
    } catch (error) {
      if (!closed && mine === turn()) failure.set(codeOf(error) ?? "other");
    }
  }

  /** Remembers where the video was left, and frees what played it. */
  function leave() {
    const before = opened();
    if (!before) return;
    const left = now();
    choose.flush();
    // It takes the picture that is there now, and `Video` goes with `opened`.
    Player.close(before.id, left, loaded() ? duration() : 0);
    if (playerIsOurs) Player.release(before.src);
    video = undefined;
    sent = null;
    opened.set(null);
  }

  function close() {
    if (closed) return;
    playing.set(false);
    leave();
    closed = true;
  }

  // What `Video` tells

  function attach(node: VideoRef) {
    video = node;
    // It goes there as soon as it can.
    if (start > 0) {
      node.seek(start);
      sent = { to: start, was: [0], until: Infinity };
    }
  }

  function onLoad(event: { duration: number; size: { width: number; height: number } }) {
    const now = opened();
    if (!now) return;
    batch(() => {
      loaded.set(true);
      buffering.set(false);
      if (Number.isFinite(event.duration) && event.duration > 0) duration.set(event.duration);
      if (event.size.width > 0 && event.size.height > 0) size.set(event.size);
      else pictured.set(false);
    });
    if (event.size.width > 0) {
      void Library.savePictureSize(now.media.id, event.size.width, event.size.height).catch(() => {});
    }
    tellCore();
    // Kadro's own backend knows as soon as it has opened it.
    if (playerIsOurs) void look(now);
  }

  /** What this device cannot play of it: the system's players leave that out without a word. */
  async function lacksOf(video: Opened): Promise<Lacks | null> {
    const lacks = await Player.lacks(video.id, video.src).catch(() => null);
    return lacks?.picture || lacks?.sound ? lacks : null;
  }

  async function look(video: Opened) {
    const lacks = await lacksOf(video);
    if (opened() === video && !failure()) lacking.set(lacks);
  }

  function onProgress(event: { currentTime: number; duration: number }) {
    if (!opened() || ended()) return;
    const { currentTime } = event;
    if (sent) {
      const there = Math.abs(currentTime - sent.to) < 0.75 + 0.5 * speed();
      // One that plays on where it was did not go, and one that is elsewhere landed there.
      const gone = sent.was.map((place) => currentTime - place);
      const before = gone.some((seconds) => seconds > -0.5 && seconds < 3 * speed());
      if (!there && before && performance.now() < sent.until) return;
      sent = null;
      if (opened()!.cached) Player.aim(opened()!.id, null);
    }
    last = { time: currentTime, times: currentTime === last.time ? last.times + 1 : 0 };
    // Windows' player takes the end of the picture for that of the film, once it is there. The sound may go on.
    const cut = platform.os === "windows" && event.duration < duration();
    batch(() => {
      still.set(last.times > 1);
      if (event.duration > 0 && Number.isFinite(event.duration) && !cut) duration.set(event.duration);
      if (!rolling() && currentTime > start + 0.02) rolling.set(true);
      if (scrub() === null) tell(currentTime);
    });
    repeat(currentTime);
  }

  /** Why it does not come any further, if that is so. */
  const lost = (video: Opened) => (video.cached ? (Player.progress(video.id, time())?.failed ?? null) : null);

  function onEnd() {
    const now = opened();
    if (!now || ended()) return;
    // Android's player takes a film that cannot be read any further for one that is over.
    const broken = lost(now);
    if (broken) return failure.set(broken);
    const part = loop();
    if (part?.end) return seek(part.start);
    batch(() => {
      ended.set(true);
      rolling.set(true);
      time.set(duration());
    });
    keep();
    if (settings.playNext() && following()) count(COUNTDOWN);
  }

  /** When the player last fell over. */
  let fell = -Infinity;

  async function onError({ message }: { message: string }) {
    const now = opened();
    if (!now) return;
    if (FELL_OVER.test(message) && performance.now() - fell > 10_000) {
      fell = performance.now();
      return again(playing());
    }
    const broken = lost(now);
    if (!broken && !loaded() && now.spare) {
      // It cannot open the film this way.
      opened.set({ ...now, src: now.spare, spare: null });
      return;
    }
    // What it would take is said with it, if that is known soon.
    const soon = new Promise<null>((done) => setTimeout(() => done(null), 1000));
    const lacks = broken ? null : await Promise.race([lacksOf(now), soon]);
    if (opened() !== now) return;
    batch(() => {
      lacking.set(lacks);
      failure.set(broken ?? "unplayable");
    });
  }

  // The part that repeats. Reports come four times a second: the last stretch is timed.
  let turning: ReturnType<typeof setTimeout> | undefined;
  function repeat(currentTime: number) {
    clearTimeout(turning);
    const part = loop();
    if (!part?.end) return;
    const left = (part.end - currentTime) / speed();
    if (left <= 0) seek(part.start);
    else if (left < 0.4) turning = setTimeout(() => running() && loop() === part && seek(part.start), left * 1000);
  }

  // The next one
  let counting: ReturnType<typeof setTimeout> | undefined;
  function count(left: number) {
    clearTimeout(counting);
    if (closed) return;
    if (left <= 0) {
      jump(at() + 1);
      return;
    }
    countdown.set(left);
    counting = setTimeout(() => count(left - 1), 1000);
  }
  function stay() {
    clearTimeout(counting);
    countdown.set(null);
  }

  // Telling the core

  function tellCore() {
    const now_ = opened();
    if (now_) Player.playing(now_.id, now(), speed(), duration());
  }

  function keep() {
    const now_ = opened();
    if (now_ && loaded()) void Library.savePosition(now_.media.id, now(), duration()).catch(() => {});
  }

  /** With a picture of where it is, for the library: what is on the screen, as long as it is there. */
  function keepAll() {
    const now_ = opened();
    if (now_ && loaded()) void Player.keep(now_.id, now(), duration()).catch(() => {});
  }

  const every = (ms: number, work: () => void) => {
    const timer = setInterval(work, ms);
    cleanup(() => clearInterval(timer));
  };
  every(1000, () => {
    if (loaded()) tellCore();
    // Out of sight, there is no picture for want of a screen.
    if (!running() || lifecycle() !== "active") return;
    played += 1;
    if (LOOKED.includes(played) || played % LOOKS === 0) void look(opened()!);
  });
  every(10_000, () => {
    if (running()) keep();
  });
  every(400, () => {
    const now_ = opened();
    if (!now_?.cached) return;
    const seen = Player.progress(now_.id, scrub() ?? now());
    batch(() => {
      net.set(seen);
      // What is here already still plays.
      if (seen?.failed && (seen.waiting || dry() || !rolling())) failure.set(seen.failed);
    });
  });
  effect(() => {
    const now_ = opened();
    const wanted = speed();
    if (!now_) return;
    if (playerIsOurs) Player.setRate(now_.src, wanted);
    // Before it has opened the film, the player is nowhere.
    untracked(() => loaded() && tellCore());
  });
  effect(() => System.keepAwake(playing() && !ended() && !failure()));
  effect(() => {
    // The system may end an app that is not in front without a word.
    const state = lifecycle();
    if (state !== "active") untracked(() => (touch && pictured() ? keepAll() : keep()));
  });
  cleanup(() => {
    System.keepAwake(false);
    clearTimeout(turning);
    clearTimeout(counting);
  });

  /** Remembers how this video is to be played, once the user is done choosing. */
  const choose = (() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const save = () => {
      timer = undefined;
      const now_ = opened();
      if (!now_) return;
      const speed = settings.keepSpeed() ? (rate() === 1 ? null : rate()) : now_.media.rate;
      const choices = { rate: speed, subtitle: subtitle(), subtitleDelay: delay(), sound: sound() };
      void Library.saveChoices(now_.media.id, choices).catch(() => {});
    };
    return Object.assign(
      () => {
        clearTimeout(timer);
        timer = setTimeout(save, 600);
      },
      {
        flush() {
          if (timer === undefined) return;
          clearTimeout(timer);
          save();
        },
      },
    );
  })();

  // What the user does

  /** Where a wish leads: within the video, and never quite to its end. */
  const within = (to: number) => Math.max(0, duration() > 0 ? Math.min(to, duration() - 0.2) : to);

  function seek(to: number) {
    const now_ = opened();
    if (!now_) return;
    stay();
    const target = within(to);
    const was = [...(sent?.was ?? []), now()];
    batch(() => {
      ended.set(false);
      still.set(true);
      tell(target);
    });
    sent = { to: target, was, until: performance.now() + (now_.remote ? 30_000 : 3000) };
    if (now_.cached) Player.go(now_.id, target, speed(), duration());
    video?.seek(target);
  }

  function seekBy(seconds: number) {
    if (loaded()) seek(now() + seconds);
  }

  function play() {
    if (countdown() !== null) {
      stay();
      jump(at() + 1);
      return;
    }
    if (ended()) seek(0);
    else told = { time: time(), at: performance.now() };
    playing.set(true);
  }

  function pause() {
    stay();
    const where = now();
    playing.set(false);
    tell(where);
    keep();
  }

  const toggle = () => (playing() && !ended() ? pause() : play());

  function setRate(to: number) {
    const next = Math.round(Math.min(FASTEST, Math.max(SLOWEST, to)) * 100) / 100;
    if (next === rate()) return;
    const where = now();
    batch(() => {
      told = { time: where, at: performance.now() };
      rate.set(next);
    });
    choose();
  }

  function hold(on: boolean) {
    if (on === held() || (on && !running())) return;
    const where = now();
    batch(() => {
      told = { time: where, at: performance.now() };
      held.set(on);
    });
  }

  /** A frame on or back. It pauses for that. Tells the frame it goes to, counted within its second. */
  function step(by: number): number | null {
    const now_ = opened();
    if (!now_ || !loaded()) return null;
    if (playing()) pause();
    // The middle of a frame is safely that frame's.
    const frame = Math.max(0, Math.floor(time() * frames + 0.01) + by);
    seek((frame + 0.5) / frames);
    return Math.floor((time() % 1) * frames);
  }

  // The seek bar, held
  let aimed = 0;
  /** Where the finger rests, or last did. */
  let rest = -1;
  let later: ReturnType<typeof setTimeout> | undefined;
  /** Not more often than every `ms`, but the last place in any case. */
  function calmly(ms: number, work: () => void) {
    clearTimeout(later);
    const left = aimed + ms - performance.now();
    if (left <= 0) {
      aimed = performance.now();
      work();
    } else {
      later = setTimeout(() => {
        aimed = performance.now();
        work();
      }, left);
    }
  }
  cleanup(() => clearTimeout(later));

  /** The seconds a finger or a mouse may be off the place that is meant. */
  let off = 0;
  /** Where it goes from `to`, if up to `slack` seconds off is as good. On a slow line that is the nearest keyframe. */
  const landing = (to: number, slack: number) => {
    const now_ = opened();
    return now_?.cached ? Player.landing(now_.id, to, Math.min(10, slack)) : to;
  };

  function scrubTo(to: number, slack: number) {
    const now_ = opened();
    if (!now_ || !loaded()) return;
    const target = within(to);
    off = slack;
    const begins = scrub() === null;
    if (begins) {
      tell(now());
      stay();
    }
    scrub.set(target);
    if (now_.cached) {
      // Along the way the line is for the pictures. Where the finger comes to rest, the film is fetched.
      if (!begins && Math.abs(target - rest) <= slack / 2) return;
      rest = target;
      clearTimeout(later);
      Player.aim(now_.id, null);
      later = setTimeout(() => {
        const place = scrub();
        if (place !== null) Player.aim(now_.id, landing(place, slack));
      }, 100);
    } else if (!now_.remote) calmly(playerIsOurs ? 40 : 100, () => scrub() !== null && video?.seek(target));
  }

  /** Lets go of the seek bar: there, or not after all. */
  function scrubEnd(taken = true) {
    const target = scrub();
    if (target === null) return;
    clearTimeout(later);
    const back = time();
    scrub.set(null);
    seek(taken ? landing(target, off) : back);
  }

  function loopFrom() {
    loop.set({ start: now(), end: null });
  }
  function loopTo() {
    const part = loop();
    const end = now();
    if (!part || end - part.start < 0.2) return false;
    loop.set({ start: part.start, end });
    seek(part.start);
    return true;
  }

  function setSubtitle(id: string | null) {
    subtitle.set(id);
    choose();
  }
  function setDelay(seconds: number) {
    delay.set(Math.round(seconds * 10) / 10);
    choose();
  }
  function setSound(number: number) {
    sound.set(number);
    choose();
  }

  /** Opens it again where it stopped. */
  function again(playsOn = true) {
    const where = time();
    leave();
    plays = playsOn;
    batch(() => {
      item.set(null);
      beginning.set(where > 1 ? where : null);
      turn.update((n) => n + 1);
    });
  }

  return {
    item, opened, playing, loaded, rolling, ended, time, duration, size, rate, held, speed, failure, lacking, pictured,
    net, loop,
    scrub, subtitle, delay, sound, countdown, resumed, remote, paused, waiting, running, now,
    attach, onLoad, onProgress, onEnd, onError, onBuffer: (on: boolean) => buffering.set(on),
    seek, seekBy, play, pause, toggle, setRate, hold, step, scrubTo, scrubEnd, landing, loopFrom, loopTo, setSubtitle, setDelay,
    setSound, tuned: () => tuning.set(false), retry: () => again(), stay, keep: keepAll,
  };
}

function sizeOf(media: Item["media"]) {
  return media?.width && media.height ? { width: media.width, height: media.height } : null;
}
