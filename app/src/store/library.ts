// The library as the pages see it: what the core keeps, read again whenever
// it changes.
import {
  Browser,
  type Changes,
  type Entry,
  type Known,
  Library,
  type Media,
  type Place,
  Player,
  type Source,
  Sources,
  type Started,
  System,
  type UsualFolder,
} from "kadro-native";
import { computed, platform, resource, signal, type Signal, untracked } from "nsh";
import { readAddress } from "./address";
import { restore, settings } from "./settings";

export const started = signal<Started | null>(null);
/** Kadro could not start: why. */
export const broken = signal<unknown>(null);

/** Android: whether Kadro may look into every folder. `null` where there is nothing to ask for. */
export const allFiles = signal<boolean | null>(null);
/** Android: goes up when the user may have let Kadro see more videos. */
export const allowed = signal(0);

const watched = signal<() => Changes>(() => ({ history: 0, playlists: 0, sources: 0 }));
export const changes = computed(() => watched()());

/** Opens the library. Before it resolved nothing else of the core works. */
export async function start() {
  broken.set(null);
  try {
    const now = await System.start();
    restore(now.settings);
    watched.set(await Library.changes());
    allFiles.set(Browser.allFiles());
    started.set(now);
  } catch (error) {
    broken.set(error);
  }
}

/** A key that changes with what the library holds, once there is one. */
const when = (part: () => number) => () => (started() ? `${part()}` : null);

const historyKey = when(() => changes().history);
/** Their pictures come from where the videos were left. */
const playlistsKey = () => (started() ? `${changes().playlists}/${changes().history}` : null);
const sourcesKey = when(() => changes().sources);

export const unfinished = resource(historyKey, () => Library.unfinished(24));
export const playlists = resource(playlistsKey, () => Library.playlists(), { initialValue: [] });
export const servers = resource(sourcesKey, () => Sources.list(), { initialValue: [] });

const usual = resource(when(() => Number(allFiles())), () => Browser.usualFolders(), {
  initialValue: [] as UsualFolder[],
});

export interface Folder {
  place: Place;
  /** Which of the system's folders it is. */
  usage: UsualFolder["usage"] | null;
}

/** The folders of this device: the system's own and those the user added. */
export const folders = computed<Folder[]>(() => {
  const hidden = settings.hiddenFolders();
  const own = usual().filter((folder) => !hidden.includes(folder.place.path));
  const added = settings.folders().filter((path) => !own.some((folder) => folder.place.path === path));
  return [
    ...own.map(({ place, usage }) => ({ place, usage })),
    ...added.map((path) => ({ place: { kind: "file" as const, path }, usage: null })),
  ];
});

/** The videos in those folders, the newest first. Android has a list of its own. */
export const arrivals = resource(
  () => {
    if (!started()) return null;
    const where = platform.os === "android" ? `${allowed()}` : folders().map((folder) => folder.place.path).join("\n");
    return `${changes().history}\n${where}`;
  },
  async () => {
    const paths = untracked(() => folders().map((folder) => folder.place.path));
    const found =
      platform.os === "android"
        ? // Whoever opens the app for the first time is not asked for anything yet.
          await Browser.deviceVideos("never").then(({ entries }) => entries, () => [])
        : await Browser.videos(paths);
    return found.sort((a, b) => (b.modified ?? 0) - (a.modified ?? 0)).slice(0, 60);
  },
);

export const samePlace = (a: Place, b: Place) =>
  a.kind === b.kind && a.path === b.path && (a.source ?? null) === (b.source ?? null);

/** The server a video is on, if the user added it: what opens the server opens the video. */
export function serverOf(place: Place): Source | undefined {
  if (place.kind === "dav") return servers().find((server) => server.id === place.source);
  const url = place.kind === "url" ? readAddress(place.path) : null;
  const on = servers().filter((server) => url && (url.origin + url.pathname).startsWith(server.address));
  return on.sort((a, b) => b.address.length - a.address.length)[0];
}

/** On this device: a file, or what another app on it hands over (Android). */
export const isLocal = (place: Place) => place.kind === "file" || place.path.startsWith("content:");

export const keyOf = (place: Place) => `${place.kind}:${place.source ?? ""}:${place.path}`;

/** Whether pictures can be taken out of the videos of this device. */
const pictures = () => started()?.stills ?? false;

const taken = new Map<string, { place: Place; still: Signal<string | null | undefined> }>();
const asked: Place[] = [];
let taking = 0;
/** Those taken a second time. */
const retaken = new Set<string>();

function takeNext() {
  while (taking < 2) {
    // The last one asked for is the one in view.
    const place = asked.pop();
    if (!place) return;
    taking++;
    Player.still(place)
      .catch(() => null)
      .then((path) => {
        taken.get(keyOf(place))?.still.set(path);
        taking--;
        takeNext();
      });
  }
}

/**
 * The picture of a video in a list: where it was left, else one taken out of
 * the file now. `undefined` while that goes on, `null` when there is none.
 */
export function stillOf(place: Place, media: Media | null | undefined): string | null | undefined {
  if (media?.still) return media.still;
  if (place.kind !== "file" || !pictures()) return null;
  const before = taken.get(keyOf(place));
  if (before) return before.still();
  const still = signal<string | null | undefined>(undefined);
  taken.set(keyOf(place), { place, still });
  asked.push(place);
  // Whoever scrolls through a thousand files wants the last screenful.
  const passed = asked.length > 80 ? asked.shift() : undefined;
  if (passed) taken.delete(keyOf(passed));
  queueMicrotask(takeNext);
  return still();
}

/** A picture cannot be shown. It may be gone: a phone short of room empties what its apps can make again. */
export function retake(path: string) {
  const lost = [...taken.values()].find(({ still }) => untracked(still) === path);
  if (!lost) return;
  // One that is there, and no good, is not taken again and again.
  const again = !retaken.has(path);
  retaken.add(path);
  lost.still.set(again ? undefined : null);
  if (!again) return;
  asked.push(lost.place);
  takeNext();
}

const lengths = new Map<string, Signal<number | null>>();

/**
 * How long a video in a list plays: what the library knows, else what its
 * file says. `null` until that is read, and for what says nothing.
 */
export function lengthOf(item: { place: Place; duration?: number | null }): number | null {
  if (item.duration) return item.duration;
  if (item.place.kind !== "file") return null;
  const key = keyOf(item.place);
  let length = lengths.get(key);
  if (!length) {
    const found = (length = signal<number | null>(null));
    lengths.set(key, found);
    void Browser.length(item.place)
      .then((seconds) => found.set(seconds))
      .catch(() => {});
  }
  return length();
}

/** How much of it was seen, 0 to 1. `null` before it was played. */
export function seenOf(media: Media | null | undefined): number | null {
  if (!media?.duration || !media.played) return null;
  return media.finished ? 1 : Math.min(1, media.position / media.duration);
}

/** Words before the number of an episode, or behind it. */
const EPISODES = [
  /第\s*(\d{1,4})\s*[集话話回期]/,
  /(\d{1,4})\s*[화회]/,
  /\b(?:S\d{1,2}[\s.]*)?EP?\s*(\d{1,4})\b/i,
  /(?:episod[eio]*|épisode|episódio|cap[íi]tulo|chapter|folge|teil|part|серия|выпуск)\s*(\d{1,4})(?!\d)/iu,
  /(?<!\d)(\d{1,4})\s*(?:-?я\s*)?серия/iu,
];

/** The only number of its own that a title has: no year, nothing that is part of a word. */
const NUMBER = /(?:^|[\s\[(_-])(\d{1,3})(?:v\d)?(?:$|[\s\])_.-])(?!.*(?:^|[\s\[(_-])\d{1,3}(?:$|[\s\])_.-]))/;

/** What the leader shows for a title: its episode, else its first character. */
export function markOf(title: string): string {
  for (const mark of [...EPISODES, NUMBER]) {
    const episode = mark.exec(title)?.[1];
    if (episode) return String(Number(episode));
  }
  return ([...title.trim()][0] ?? "K").toUpperCase();
}

export const known = (entry: Entry | Media): Known =>
  "folder" in entry ? { place: entry.place, title: entry.media?.title } : { place: entry.place, title: entry.title };
