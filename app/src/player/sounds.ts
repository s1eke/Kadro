// The sounds of what plays: which there are, and which of them is heard.
import { type Opened, Player, type SoundTrack } from "kadro-native";
import { effect, signal } from "nsh";
import { taste } from "./queue";
import type { Session } from "./session";
import { like } from "./tracks";

export type SoundState = ReturnType<typeof createSounds>;

export function createSounds(session: Session) {
  /** What the user can choose from: nothing, where there is one or the system gives no choice. */
  const tracks = signal<readonly SoundTrack[]>([]);

  effect(() => {
    const now = session.opened();
    const ready = session.loaded();
    const free = !session.tied();
    queueMicrotask(() => {
      if (!now || !ready) tracks.set([]);
      else void begin(now, free).finally(() => session.opened() === now && session.tuned());
    });
  });

  /** Reads which there are, and once it is `free` to, plays the one the user wants, if they chose for this video or one before it. */
  async function begin(now: Opened, free: boolean) {
    const found = await Player.sounds(now.id, now.src).catch(() => []);
    if (session.opened() !== now) return;
    tracks.set(found);
    const able = found.filter((track) => track.playable);
    const chosen =
      able.find((track) => track.number === session.sound()) ??
      (session.sound() === null && taste.sound ? like(able, taste.sound, ({ number, title }) => `${number} ${title}`, ({ title }) => title) : null) ??
      // The system may take the first, whether it can play it or not.
      (found.some((track) => track.on && !track.playable) ? able[0] : null);
    if (free && chosen && !chosen.on) await play(chosen.number);
  }

  async function play(number: number): Promise<boolean> {
    const now = session.opened();
    if (!now) return false;
    const done = await Player.chooseSound(now.id, now.src, number).catch(() => false);
    if (done && session.opened() === now) {
      tracks.update((all) => all.map((track) => ({ ...track, on: track.number === number })));
    }
    return done;
  }

  /** Plays the one with this number, and those like it in the videos that follow. */
  async function choose(number: number): Promise<boolean> {
    const track = tracks().find((track) => track.number === number);
    if (!track?.playable || !session.changes() || !(await play(number))) return false;
    taste.sound = track;
    session.setSound(number);
    return true;
  }

  /** The one after the one that plays, and after the last the first. */
  function following(): SoundTrack | null {
    const able = tracks().filter((track) => track.playable);
    if (able.length < 2) return null;
    return able[(able.findIndex((track) => track.on) + 1) % able.length]!;
  }

  return { tracks, choose, following };
}
