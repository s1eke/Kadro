// Bringing videos in: from files, folders, drops and other apps.
import { Browser, type Entry } from "kadro-native";
import { platform } from "nsh";
import { type ApplicationSecondInstance, FileDialog } from "nsh/desktop";
import { t } from "nsh/i18n";
import { open } from "../nav";
import { fromAddress, fromEntry, play, playAmong } from "../player/queue";
import { say } from "../ui/toast";
import { attempt } from "./actions";
import { isAddress } from "./address";
import { allFiles, allowed } from "./library";
import { change, settings } from "./settings";

const EXTENSIONS = [
  "3g2", "3gp", "asf", "avi", "divx", "f4v", "flv", "m2ts", "m2v", "m4v", "mkv", "mov", "mp4", "mpeg",
  "mpg", "mts", "mxf", "ogm", "ogv", "rm", "rmvb", "ts", "vob", "webm", "wmv",
];

/** Plays files the user chose. One brings the others of its folder along. */
export async function openFiles() {
  if (platform.os === "android") {
    const chosen = await attempt(() => Browser.choose());
    if (chosen && chosen.length > 0) playEntries(chosen);
    return;
  }
  const paths = await FileDialog.openFiles({
    title: t("open.file"),
    buttonLabel: t("action.play"),
    filters: [{ name: t("open.videos"), extensions: EXTENSIONS }],
  });
  await playPaths(paths);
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
  if (path) keepFolder(path);
}

export function keepFolder(path: string) {
  if (settings.hiddenFolders().includes(path)) {
    change("hiddenFolders", settings.hiddenFolders().filter((hidden) => hidden !== path));
  } else if (!settings.folders().includes(path)) {
    change("folders", [...settings.folders(), path]);
  }
  openFolder(path);
}

export function openFolder(path: string) {
  open({ name: "folder", place: { kind: "file", path }, title: folderName(path) });
}

/** The last part of a path. */
export const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;

const isFilm = (path: string) => EXTENSIONS.includes(/\.([^./\\]+)$/.exec(path)?.[1]?.toLowerCase() ?? "");

/** Plays what is at `paths`, files and folders alike. */
export async function playPaths(paths: readonly string[]) {
  if (paths.length === 0) return;
  const found = await attempt(() => Browser.videos([...paths]));
  if (found) playEntries(found);
}

/**
 * Plays what a command line names beyond files, which come by themselves: addresses on the network, and folders.
 * Anybody may start the app with anything. On Windows the development host tells its own options too: they stand
 * before a `--`, and in a test there is nothing but them.
 */
export function playArguments({ args, cwd }: ApplicationSecondInstance) {
  const end = args.indexOf("--");
  const given = end < 0 && args.includes("--dev-server") ? [] : args.slice(end + 1);
  const named = given.filter((arg) => !arg.startsWith("-"));
  const addresses = named.filter((arg) => isAddress(arg) && !/^file:/i.test(arg));
  if (addresses.length > 0) return play(addresses.map(fromAddress));
  const whole = (path: string) => (/^(?:[/\\]|[a-z]:[/\\])/i.test(path) || !cwd ? path : `${cwd}/${path}`);
  const paths = named.flatMap((arg) => (isAddress(arg) ? pathsOf([arg]) : [whole(arg)]));
  void playPaths(paths.filter((path) => !isFilm(path)));
  // Of the files that come by themselves, those that are gone do not. This says so.
  const films = paths.filter(isFilm);
  if (films.length > 0) void attempt(() => Browser.videos(films));
}

/** Android: plays what other apps opened with Kadro. */
export async function playHandedOver() {
  const found = await attempt(() => Browser.handedOver());
  if (found && found.length > 0) playEntries(found);
}

function playEntries(found: readonly Entry[]) {
  if (found.length === 0) {
    say(t("open.none"), { bad: true });
  } else if (found.length === 1) {
    void playAmong(fromEntry(found[0]!));
  } else {
    play(found.map(fromEntry));
  }
}

/** What `file:` addresses point to. */
export function pathsOf(uris: readonly string[]): string[] {
  return uris
    .filter((uri) => uri.startsWith("file://"))
    .map((uri) => {
      const path = decodeURIComponent(new URL(uri).pathname);
      // file:///C:/Films
      return /^\/[A-Za-z]:/.test(path) ? path.slice(1).replaceAll("/", "\\") : path;
    });
}
