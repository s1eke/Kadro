// Bringing videos in: from files, folders, drops and other apps.
import { Browser, type Entry } from "kadro-native";
import { platform, signal } from "nsh";
import { Application, type ApplicationSecondInstance, FileDialog } from "nsh/desktop";
import { t } from "nsh/i18n";
import { open, root } from "../nav";
import { fromAddress, fromEntry, type Item, play, playAmong } from "../player/queue";
import { say } from "../ui/toast";
import { attempt } from "./actions";
import { isAddress, isShare, nameAt, tidyAddress } from "./address";
import { serverAsk } from "./asks";
import { allFiles, allowed, isLocal, isTop, loadServers, placeAt, serverOf } from "./library";
import { keepFolder } from "./sources";

const EXTENSIONS = [
  "3g2", "3gp", "asf", "avi", "divx", "f4v", "flv", "m2ts", "m2v", "m4v", "mkv", "mov", "mp4", "mpeg",
  "mpg", "mts", "mxf", "ogm", "ogv", "rm", "rmvb", "ts", "vob", "webm", "wmv",
];

/** Asks for files, and tells the videos they are. `undefined` when the user thought better of it. */
export async function chooseFiles(title: string, action: string): Promise<readonly Entry[] | undefined> {
  if (platform.os === "android") {
    const chosen = await attempt(() => Browser.choose());
    return chosen?.length ? chosen : undefined;
  }
  const filters = [{ name: t("open.videos"), extensions: EXTENSIONS }];
  const paths = await FileDialog.openFiles({ title, buttonLabel: action, filters });
  return paths.length > 0 ? attempt(() => Browser.videos([...paths])) : undefined;
}

/** Plays files the user chose. One brings the others of its folder along. */
export async function openFiles() {
  const chosen = await chooseFiles(t("open.file"), t("action.play"));
  if (chosen) playEntries(chosen);
}

/** Android: asks for the leave to look into every folder. */
export async function lookIntoFolders() {
  const may = await attempt(() => Browser.askAllFiles());
  allFiles.set(may ?? Browser.allFiles());
  allowed.update((n) => n + 1);
}

/** Shows a folder the user chose, and keeps it among the folders. */
export async function addFolder() {
  const path = await FileDialog.openFolder({ title: t("open.folder"), buttonLabel: t("action.add") });
  if (!path) return;
  const [place, title] = [{ kind: "file" as const, path }, folderName(path)];
  keepFolder(place, title);
  open({ name: "folder", place, title });
}

/** The last part of a path. */
export const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;

const isFilm = (path: string) => EXTENSIONS.includes(/\.([^./\\]+)$/.exec(path)?.[1]?.toLowerCase() ?? "");

/** An address of a file server that leads to a folder there. */
export const isFolder = (address: string) => isShare(address) && !isFilm(address);

/** Plays what is at an address. Of a folder on a server it shows what is in it, once the server is added. */
export function openAddress(address: string) {
  if (!isFolder(address)) return void playAmong(fromAddress(address));
  opening.set(false);
  const place = placeAt(address.endsWith("/") ? address : `${address}/`);
  if (place.kind !== "server") return serverAsk.set({ address });
  root.popToRoot();
  open({ name: "folder", place, title: isTop(place) ? serverOf(place)!.name : nameAt(address) });
}

/** What there is to play, or why there is none. */
async function find(search: () => Promise<readonly Entry[] | null>) {
  const found = await attempt(search);
  if (!found?.length) opening.set(false);
  return found;
}

/** Plays what is at `paths`, files and folders alike. */
export async function playPaths(paths: readonly string[]) {
  if (paths.length === 0) return;
  const found = await find(() => Browser.videos([...paths]));
  if (found) playEntries(found);
}

/**
 * What a command line names. Anybody may start the app with anything. On Windows the development host tells its own
 * options too: they stand before a `--`, and in a test there is nothing but them.
 */
function namedIn(args: readonly string[]) {
  const end = args.indexOf("--");
  const given = end < 0 && args.includes("--dev-server") ? [] : args.slice(end + 1);
  return given.filter((arg) => !arg.startsWith("-"));
}

/**
 * Kadro was started to play something, and has yet to. Apple's systems do not tell this early.
 */
export const opening = signal(
  platform.os === "android" ? Browser.isHandedOver() : namedIn(Application.launch().args).length > 0,
);

/** Plays what a command line names beyond files, which come by themselves: addresses on the network, and folders. */
export async function playArguments({ args, cwd }: ApplicationSecondInstance) {
  const named = namedIn(args);
  // Windows opens \\nas\films by itself, as the files that they are to it.
  const addresses = named.filter((arg) => /^[^\\]/.test(arg) && isAddress(tidyAddress(arg)) && !/^file:/i.test(arg));
  if (addresses.length > 0) return playAddresses(addresses);
  const whole = (path: string) => (/^(?:[/\\]|[a-z]:[/\\])/i.test(path) || !cwd ? path : `${cwd}/${path}`);
  const paths = named.flatMap((arg) => (isAddress(arg) ? pathsOf([arg]) : [whole(arg)]));
  void playPaths(paths.filter((path) => !isFilm(path)));
  // Of the files that come by themselves, those that are gone do not. This says so.
  const films = paths.filter(isFilm);
  if (films.length > 0) void find(() => Browser.videos(films));
}

/** What the user dropped on Kadro, from a file manager or a browser. */
export interface Dropped {
  uris: readonly string[];
  links: readonly string[];
}

export async function playDropped({ uris, links }: Dropped) {
  const paths = await filesOf(uris);
  if (paths.length > 0) return playPaths(paths);
  if (links.length > 0) await playAddresses(links);
}

async function playAddresses(given: readonly string[]) {
  const addresses = given.map(tidyAddress);
  await attempt(loadServers);
  const paths = await filesOf(addresses);
  if (paths.length === addresses.length) return playPaths(paths);
  if (addresses.length === 1) openAddress(addresses[0]!);
  else play(addresses.map(fromAddress));
}

/** The files here that addresses lead to, those on a network drive too that the desktop has open. */
export async function filesOf(uris: readonly string[]): Promise<string[]> {
  const files = uris.map((uri) => (uri.startsWith("file:") ? pathsOf([uri])[0] : mounted(uri)));
  return (await Promise.all(files)).filter((path) => path != null);
}

/** On Linux the desktop may have a login that Kadro does not know. What is on its own servers Kadro opens itself. */
async function mounted(address: string): Promise<string | null> {
  if (platform.os !== "linux" || /^https?:/i.test(address) || serverOf({ kind: "url", path: address })) return null;
  return Browser.mounted(address).catch(() => null);
}

/** Android: plays what other apps opened with Kadro. */
export async function playHandedOver() {
  const found = await find(() => Browser.handedOver());
  if (!found) return;
  await attempt(loadServers);
  const items = found.map((entry) => (isLocal(entry.place) ? fromEntry(entry) : fromAddress(tidyAddress(entry.place.path))));
  playItems(items);
}

const playEntries = (found: readonly Entry[]) => playItems(found.map(fromEntry));

function playItems(items: readonly Item[]) {
  if (items.length === 0) say(t("open.none"), { bad: true });
  else if (items.length === 1) void playAmong(items[0]!);
  else play(items);
}

/** What `file:` addresses point to. */
export function pathsOf(uris: readonly string[]): string[] {
  return uris
    .filter((uri) => uri.startsWith("file://"))
    .map((uri) => {
      const { hostname, pathname } = new URL(uri);
      const path = decodeURIComponent(pathname);
      // file://nas/films
      if (hostname) return `\\\\${hostname}${path.replaceAll("/", "\\")}`;
      // file:///C:/Films
      return /^\/[A-Za-z]:/.test(path) ? path.slice(1).replaceAll("/", "\\") : path;
    });
}
