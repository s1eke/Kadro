// The library as the pages see it: what the core keeps, read again whenever
// it changes.
import {
  Browser,
  type Changes,
  type Entry,
  Library,
  type Media,
  type Picture,
  type Place,
  Player,
  type Source,
  Sources,
  type Started,
  System,
  type UsualFolder,
} from "kadro-native";
import {
  computed,
  effect,
  lifecycle,
  network,
  platform,
  type Resource,
  resource,
  signal,
  type Signal,
  untracked,
} from "nsh";
import { root } from "../nav";
import { isShare, readAddress, tidyPath } from "./address";
import { restore, settings } from "./settings";
import { turns } from "./turns";
import { codeOf } from "./words";

export const started = signal<Started | null>(null);
/** Kadro could not start: why. */
export const broken = signal<unknown>(null);

/** Android: whether Kadro may look into every folder. `null` where there is nothing to ask for. */
export const allFiles = signal<boolean | null>(null);
/** Android: goes up when the user may have let Kadro see more videos. */
export const allowed = signal(0);

const watched = signal<() => Changes>(() => ({ history: 0, playlists: 0, sources: 0, given: 0 }));
/** Goes up when a film has begun to play. Where it is the core keeps to itself until it is left. */
const begins = signal(0);
/** Has the pages know that another film is the one watched last, as long as they are out of sight. */
export const tellBegun = () => begins.update((now) => now + 1);
export const changes = computed(() => {
  const now = watched()();
  return { ...now, history: now.history + begins() };
});
/** Android: goes up when other apps give Kadro something to play. */
export const given = computed(() => changes().given);

const readUnfinished = () => Library.unfinished(24);
/** What was begun, as it was at the start. */
let begun: Media[] | undefined;

/** Opens the library. Before it resolved nothing else of the core works. */
export async function start() {
  broken.set(null);
  try {
    const now = await System.start();
    restore(now.settings);
    // The first page is there with its large picture, and not a moment before it.
    const [seen, films] = await Promise.all([Library.changes(), readUnfinished().catch(() => undefined)]);
    begun = films;
    watched.set(seen);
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

export const unfinished = resource(historyKey, () => {
  const known = begun;
  begun = undefined;
  return known ?? readUnfinished();
});
export const playlists = resource(playlistsKey, () => Library.playlists(), { initialValue: [] });
export const servers = resource(sourcesKey, () => Sources.list(), { initialValue: [] });

/** Goes up when Kadro is in use again after the user was elsewhere: what is on the disk may have changed. */
export const returned = signal(0);
/** Since when they are, in milliseconds. */
let away = Infinity;
effect(() => {
  const now = performance.now();
  if (lifecycle() !== "active") {
    away = Math.min(away, now);
    return;
  }
  // Nobody puts a video into a folder in less.
  if (now - away > 1000) queueMicrotask(() => returned.update((n) => n + 1));
  away = Infinity;
});

/**
 * A key that changes when folders are to be read again: videos in them were played, or others may have come. Under the
 * player nobody sees them: a server need not be asked for each change of the history.
 */
export const foldersKey = computed<string>((before) =>
  root.routes().length > 1 && before !== undefined ? before : `${changes().history}/${returned()}`,
);

/** Has them here for what cannot wait for the first page to show them. */
export const loadServers = async () => servers.mutate(await Sources.list());

/** The system's own folders, those too that the user took off the list. */
export const usual = resource(when(() => Number(allFiles())), () => Browser.usualFolders(), {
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
export const arrivals: Resource<Entry[]> = resource(
  () => {
    if (!started()) return null;
    const where = platform.os === "android" ? `${allowed()}` : folders().map((folder) => folder.place.path).join("\n");
    return `${foldersKey()}\n${where}`;
  },
  async (_, { signal }) => {
    const most = 60;
    const paths = untracked(() => folders().map((folder) => folder.place.path));
    if (platform.os !== "android") {
      return Browser.newest(paths, most, (entries) => {
        if (signal.aborted) return false;
        // What was watched meanwhile is known at once, however long it takes to look for others.
        if (entries) arrivals.mutate(entries);
        return true;
      });
    }
    // Whoever opens the app for the first time is not asked for anything yet.
    const found = await Browser.deviceVideos("never").then(({ entries }) => entries, () => []);
    return found.sort((a, b) => (b.modified ?? 0) - (a.modified ?? 0)).slice(0, most);
  },
);

export const samePlace = (a: Place, b: Place) =>
  a.kind === b.kind && a.path === b.path && (a.source ?? null) === (b.source ?? null);

/** An address to compare with others: without a login, and for shares, which do not tell large letters from small
 * ones, in small ones. */
function comparable(address: string): string | null {
  const url = readAddress(address);
  const at = url && `${url.protocol}//${url.host}${tidyPath(url.pathname)}`;
  return at && url.protocol === "smb:" ? at.toLowerCase() : at;
}

/** The longest first: of one server within another, the inner. */
const roots = computed(() =>
  servers()
    .map((server) => ({ server, address: comparable(server.address) ?? "?" }))
    .sort((a, b) => b.address.length - a.address.length),
);

/** The server a video is on, if the user added it: what opens the server opens the video. */
export function serverOf(place: Place): Source | undefined {
  if (place.kind === "server") return servers().find((server) => server.id === place.source);
  const address = place.kind === "url" ? comparable(place.path) : null;
  return address ? roots().find((root) => `${address}/`.startsWith(root.address))?.server : undefined;
}

/** Where a server begins. */
export const topOf = (server: Source): Place => ({ kind: "server", source: server.id, path: "/" });

/** The path a server's address ends with. */
const pathOf = (server: Source | undefined) => tidyPath(URL.parse(server?.address ?? "")?.pathname ?? "/");

/** Whether this is a server itself, and no folder on it. */
export const isTop = (place: Place) =>
  place.kind === "server" && (place.path === "/" || place.path === pathOf(serverOf(place)));

/** What an address leads to. On a server the user added that is the same as in its folders: one film, one place. */
export function placeAt(address: string): Place {
  const place: Place = { kind: "url", path: address };
  const [url, server] = [readAddress(address), serverOf(place)];
  // A key or a login in it may be what opens it.
  if (!url || !server || url.search || url.username) return place;
  const top = pathOf(server);
  return { kind: "server", source: server.id, path: top + tidyPath(url.pathname).slice(top.length) };
}

/** The address of a video that is not on this device. */
export function addressOf(place: Place): string | null {
  if (place.kind === "url") return isLocal(place) ? null : place.path;
  const url = URL.parse(serverOf(place)?.address ?? "");
  return url && `${url.protocol}//${url.host}${place.path}`;
}

/** On this device: a file, or what another app on it hands over (Android). */
export const isLocal = (place: Place) => place.kind === "file" || place.path.startsWith("content:");

export const keyOf = (place: Place) => `${place.kind}:${place.source ?? ""}:${place.path}`;

/** What a folder goes by in the settings. The one that a server begins with has two paths, and a login is not kept. */
export function folderKey(place: Place): string {
  if (place.kind === "file") return place.path;
  if (place.kind === "url") return comparable(place.path) ?? keyOf(place);
  return keyOf(isTop(place) ? { ...place, path: "/" } : place);
}

/** A video in a list, with what the list knows of its file. */
interface Listed {
  place: Place;
  media?: Media | null;
  duration?: number | null;
  size?: number | null;
  modified?: number | null;
}

interface Cover {
  of: Listed;
  /** `undefined` while it is looked for, `null` when there is none. */
  still: Signal<Picture | null | undefined>;
}

const covers = new Map<string, Cover>();
/** Those that were not taken because of a film that plays, or because the user does not want it. */
const later = new Set<Cover>();
/** Those taken a second time. */
const retaken = new Set<string>();

/** It has a folder, and a cover may be taken out of it: not of what is on the web, where an address may be good for
 * one player only. */
const hasCover = (place: Place) => place.kind !== "url" || isShare(place.path);

/** Whether the line to the servers is free for covers. A film that plays has it for itself, and where the user pays for
 * it, a cover is not worth it. */
const free = () => {
  const { expensive, constrained } = network();
  return settings.serverCovers() && root.routes().length < 2 && !expensive && !constrained;
};

const pictureOf = ({ place, size, modified }: Listed, take: boolean) =>
  Player.still(place, size ?? null, modified ?? null, take);

/** The cover that was taken of it before. */
const keptOf = (item: Listed) => pictureOf(item, false).catch(() => null);

function found(cover: Cover, picture: Picture | null) {
  if (picture?.length) tellLength(cover.of.place, picture.length);
  cover.still.set(picture);
}

function putOff(cover: Cover) {
  later.add(cover);
  cover.still.set(null);
}

const taking = turns<Cover>({
  many: platform.desktop ? 4 : 2,
  async known(cover) {
    const kept = await keptOf(cover.of);
    if (kept) found(cover, kept);
    else if (cover.of.place.kind === "file" || untracked(free)) return false;
    else putOff(cover);
    return true;
  },
  async work(cover) {
    try {
      found(cover, await pictureOf(cover.of, true));
    } catch (error) {
      // A film was opened meanwhile.
      if (codeOf(error) === "closed") putOff(cover);
      else found(cover, null);
    }
  },
  missed: (cover) => drop(covers, cover),
});

/** Has it asked for again when it is in view the next time. */
function drop<T extends { of: Listed }>(from: Map<string, T>, one: T) {
  const key = keyOf(one.of.place);
  if (from.get(key) === one) from.delete(key);
}

/** Takes the covers that had to wait as soon as they may be taken. */
export function useCovers() {
  effect(() => {
    if (!free()) return;
    queueMicrotask(() => {
      for (const cover of later) {
        cover.still.set(undefined);
        taking.ask(cover);
      }
      later.clear();
    });
  });
}

/**
 * The picture of a video in a list: where it was left, else its cover, which is taken out of it now if need be.
 * `undefined` while that goes on, `null` when there is none.
 */
export function stillOf(item: Listed): string | null | undefined {
  if (item.media?.still) return item.media.still;
  if (!started()?.stills || !hasCover(item.place)) return null;
  const key = keyFor(item);
  let cover = covers.get(key);
  if (!cover) {
    cover = { of: item, still: signal<Picture | null | undefined>(undefined) };
    covers.set(key, cover);
    taking.ask(cover);
  }
  const still = cover.still();
  if (still === undefined) taking.watch(cover);
  return fileOf(still);
}

const fileOf = (still: Picture | null | undefined) => still && still.path;

/** The cover of a video as far as it is known: nothing is opened for it. */
export const knownCover = (item: Listed) => covers.get(keyOf(item.place))?.still();

/** The same for its picture, which is where it was left if it was played. */
export const knownStill = (item: Listed) => item.media?.still ?? fileOf(knownCover(item));

/** A picture cannot be shown. It may be gone: a phone short of room empties what its apps can make again. */
export function retake(path: string) {
  // Copies of one file have it in common.
  const lost = [...covers.values()].filter(({ still }) => untracked(still)?.path === path);
  if (lost.length === 0) return;
  // One that is there, and no good, is not taken again and again.
  const again = !retaken.has(path);
  retaken.add(path);
  for (const cover of lost) {
    cover.still.set(again ? undefined : null);
    if (again) taking.ask(cover);
  }
}

/** The covers were deleted. Those in view are taken again, others when they come into view. */
export function forgetCovers() {
  const gone = [...covers.values()];
  covers.clear();
  later.clear();
  for (const { still } of gone) still.set(undefined);
}

interface Length {
  of: Listed;
  seconds: Signal<number | null>;
  /** It is still being read. */
  waits: boolean;
}

const lengths = new Map<string, Length>();

const reading = turns<Length>({
  many: 8,
  async known(length) {
    const seconds = (await keptOf(length.of))?.length;
    if (seconds) length.seconds.set(seconds);
    else if (length.of.place.kind === "file") return false;
    length.waits = false;
    return true;
  },
  async work(length) {
    const seconds = await Browser.length(length.of.place).catch(() => null);
    length.waits = false;
    if (seconds) length.seconds.set(seconds);
  },
  missed: (length) => drop(lengths, length),
});

/** The files that lists last told of, by the keys of their places. */
const files = new Map<string, Listed>();

/** The key of a video's place. When there is another file by now, or more of the same, what was found out of it goes. */
function keyFor(item: Listed): string {
  const key = keyOf(item.place);
  // The history knows nothing of the file.
  if (item.size == null) return key;
  const before = files.get(key);
  if (before && (before.size !== item.size || before.modified !== item.modified)) {
    covers.delete(key);
    lengths.delete(key);
  }
  files.set(key, item);
  return key;
}

/**
 * How long a video in a list plays: what the library knows, else what its file says, or what was learned with its
 * cover. `null` until that is read, and for what says nothing.
 */
export function lengthOf(item: Listed): number | null {
  if (item.duration) return item.duration;
  return hasCover(item.place) ? lengthAt(item) : null;
}

function lengthAt(item: Listed): number | null {
  const key = keyFor(item);
  let length = lengths.get(key);
  if (!length) {
    length = { of: item, seconds: signal<number | null>(null), waits: true };
    lengths.set(key, length);
    reading.ask(length);
  }
  if (length.waits) reading.watch(length);
  return length.seconds();
}

function tellLength(place: Place, seconds: number) {
  const known = lengths.get(keyOf(place));
  if (known) known.seconds.set(seconds);
  else lengths.set(keyOf(place), { of: { place }, seconds: signal<number | null>(seconds), waits: false });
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
