// What plays, and what comes after it.
import { Browser, type Entry, Library, type Media, type Place, type SoundTrack, type SubtitleFile } from "kadro-native";
import { batch, computed, effect, signal, untracked } from "nsh";
import { windowState } from "nsh/desktop";
import { root } from "../nav";
import { nameAt } from "../store/address";
import { changes, keyOf, placeAt, samePlace } from "../store/library";
import { goHome, hasPlace, HOME, isComing } from "../ui/flight";

/** A video wherever it is listed. */
export interface Item {
  place: Place;
  title: string;
  /** That is what its address ends with. The server may know better. */
  guessed?: boolean;
  /** What the library knows of it, once it was played. */
  media?: Media | null;
  duration?: number | null;
  size?: number | null;
  modified?: number | null;
}

/** A file's name without what says that it is a video. */
export const titleOf = (name: string) => name.replace(/\.[a-z0-9]{2,5}$/i, "") || name;

export const fromEntry = (entry: Entry): Item => ({
  place: entry.place,
  title: entry.media?.title ?? titleOf(entry.name),
  media: entry.media,
  duration: entry.media?.duration ?? entry.duration,
  size: entry.size,
  modified: entry.modified,
});

export const fromMedia = (media: Media): Item => ({
  place: media.place,
  title: media.title,
  media,
  duration: media.duration,
});

export const fromAddress = (address: string): Item => ({
  place: placeAt(address),
  title: titleOf(nameAt(address)),
  guessed: true,
});

export const queue = signal<readonly Item[]>([]);
export const at = signal(0);
/** Goes up whenever a video is to be opened, the same one again too. */
export const turn = signal(0);
/** Where the next one opened begins, instead of where it was left. */
export const beginning = signal<number | null>(null);

export const current = computed(() => queue()[at()] ?? null);
export const following = computed(() => queue()[at() + 1] ?? null);

/** How fast the user had a video play, and what they chose of its sounds and subtitles. The others of the queue are played like it. */
export const taste: {
  speed?: number;
  sound?: SoundTrack;
  /** `null`: none. */
  subtitle?: SubtitleFile | null;
} = {};

export const playerShown = () => root.routes().length > 1;

/** A phone takes the player away by itself, and the page below comes to light. Of a back gesture the user may still let go. */
export const goesAway = signal(false);

export interface How {
  /** Seconds. */
  from?: number;
  /** The group of pictures it was pressed in, on a page with several that may have it. */
  origin?: string;
}

/** Out of which group of pictures the film flew into the player, and into which it goes back (their `sharedScope`). */
export const origin = signal<string | undefined>(undefined);

/** Whether that film is in the player, where it flew out of this group of pictures, or still on its way back to it. */
export const isAway = (film: string | undefined, group: string | undefined) =>
  !!film &&
  (isComing(film, group) ||
    (playerShown() && origin() === group && !!current() && keyOf(current()!.place) === film));

/** Whether the film sets out for the player from a picture on the page below. */
export const setsOut = () => !!current() && hasPlace(keyOf(current()!.place), origin());

/** Plays `items`, from the one at `index` on. */
export function play(items: readonly Item[], index = 0, how: How = {}) {
  if (!items[index]) return;
  taste.speed = undefined;
  taste.sound = undefined;
  taste.subtitle = undefined;
  batch(() => {
    queue.set(items);
    at.set(index);
    beginning.set(how.from ?? null);
    turn.update((now) => now + 1);
    if (!playerShown()) origin.set(how.origin);
  });
  if (!playerShown()) root.push({ name: "player" });
}

/** A group of pictures that there is none in. */
const NOWHERE = "nowhere";

/** Out of the player. The film's picture goes back to where it is on the page below; if it is not there, all just fades. */
export async function leave() {
  // Its button can be pressed again while the player fades. The picture is on its way by then.
  if (!playerShown() || origin() === HOME) return;
  const film = current();
  // Out of full screen the page below is laid out anew: nobody can tell yet where anything will be.
  const flies = !!film && windowState()?.mode !== "fullScreen" && (await goHome(keyOf(film.place), origin()));
  origin.set(flies ? HOME : NOWHERE);
  // By then the picture is in its place under the player.
  requestAnimationFrame(() => playerShown() && root.pop());
}

/** Plays one, with the videos beside it as the queue. */
export async function playAmong(item: Item, how: How = {}) {
  play([item], 0, how);
  const mine = turn();
  const beside = await Browser.siblings(item.place).catch(() => []);
  const index = beside.findIndex((entry) => samePlace(entry.place, item.place));
  if (index < 0 || turn() !== mine || queue().length !== 1) return;
  batch(() => {
    queue.set(beside.map(fromEntry));
    at.set(index);
  });
}

/** The film that plays, as the history has it by now. */
const lately = signal<Media | null>(null);

/** The same of the one that plays, for its picture: a phone takes another whenever the app is left, and the old one is gone. */
export function asKept(item: Item): Item {
  const media = lately();
  return media && samePlace(media.place, item.place) ? { ...item, media } : item;
}

/** Keeps to what is known of the others: one that was left has a picture of another moment, and the old one is gone. */
export const useNews = () =>
  effect(() => {
    changes().history;
    untracked(() => void renew());
  });

async function renew() {
  const seen = new Map((await Library.history("", 100).catch(() => [])).map((media) => [keyOf(media.place), media]));
  queue.update((now) => {
    const next = now.map((item, n) => {
      const media = n !== at() && seen.get(keyOf(item.place));
      const known = !media || (media.played === item.media?.played && media.still === item.media?.still);
      return known ? item : { ...item, media, duration: media.duration ?? item.duration };
    });
    return next.some((item, n) => item !== now[n]) ? next : now;
  });
  const playing = current();
  lately.set((playing && seen.get(keyOf(playing.place))) ?? null);
}

/** Goes to another video of the queue. */
export function jump(index: number, how: How = {}) {
  const next = queue()[index];
  if (!next) return false;
  // The one that plays, listed once more, is to be seen once more.
  const again = index !== at() && samePlace(next.place, queue()[at()]!.place);
  batch(() => {
    at.set(index);
    beginning.set(how.from ?? (again ? 0 : null));
    turn.update((now) => now + 1);
  });
  return true;
}

/** Puts videos after the one that plays, or begins with them. */
export function playNext(items: readonly Item[]) {
  if (!playerShown()) return play(items);
  const after = at() + 1;
  // What is listed once more is a thing of its own there.
  queue.update((now) => [...now.slice(0, after), ...items.map((item) => ({ ...item })), ...now.slice(after)]);
}

/** Puts the video that is at `from` at another place in the queue. What plays goes on. */
export function move(from: number, to: number) {
  const now = queue();
  const place = Math.max(0, Math.min(now.length - 1, to));
  if (!now[from] || from === place) return;
  const next = [...now];
  next.splice(place, 0, ...next.splice(from, 1));
  const playing = at();
  batch(() => {
    queue.set(next);
    if (playing === from) at.set(place);
    else if (from < playing && playing <= place) at.set(playing - 1);
    else if (place <= playing && playing < from) at.set(playing + 1);
  });
}

/** Takes a video out of the queue, but not the one that plays. */
export function takeOut(index: number) {
  if (index === at() || !queue()[index]) return;
  batch(() => {
    queue.update((now) => now.filter((_, n) => n !== index));
    if (index < at()) at.update((now) => now - 1);
  });
}
