// What the user set. Kept by the core under these names, as JSON.
import { System } from "kadro-native";
import { platform, type Signal, signal } from "nsh";

/** A folder on a server that is listed beside it. */
export interface ServerFolder {
  source: number;
  path: string;
  name: string;
}

export interface Settings {
  appearance: "system" | "light" | "dark";
  /** `system`, or the tag of a language (`store/language.ts`). */
  language: string;
  /** Folders of this device whose videos the library shows. */
  folders: string[];
  /** Usual folders (`Browser.usualFolders`) the user took off the list. */
  hiddenFolders: string[];
  serverFolders: ServerFolder[];
  browseAs: "list" | "grid";
  /**
   * Folders that are shown whole: all the videos below them, and not the folders those are in. They go by what
   * `folderKey` says.
   */
  wholeFolders: string[];
  sortBy: "name" | "modified" | "size";
  sortDown: boolean;
  /** The same for all the videos of a phone, which are too many to go by name. */
  deviceSortBy: "name" | "modified" | "size";
  deviceSortDown: boolean;
  /** Whether a video goes on where it was left. */
  resume: boolean;
  /** Whether the next in the queue follows. */
  playNext: boolean;
  /** Whether speeds are remembered: each video's own, and the last one for those that have none. */
  keepSpeed: boolean;
  /** The speed the user set last, of whichever video. */
  speed: number;
  /** Whether the graphics card decodes, where that is up to Kadro (`Started.hardware`). */
  hardware: boolean;
  /** Seconds of the arrow keys, the buttons beside play and a double tap. */
  skip: number;
  /** The speed while a finger is held on the picture. */
  heldSpeed: number;
  volume: number;
  muted: boolean;
  subtitles: boolean;
  /** 1 is the usual size. */
  subtitleSize: number;
  subtitleColor: string;
  subtitleShade: boolean;
  /** Its distance from the lower edge, as part of the picture's height. */
  subtitleHeight: number;
  /** Connections to one server at once. */
  connections: number;
  /** Whether pictures are taken out of films on servers too, for lists. */
  serverCovers: boolean;
}

const DEFAULTS: Settings = {
  appearance: "system",
  language: "system",
  folders: [],
  hiddenFolders: [],
  serverFolders: [],
  // In a wide window a list shows no pictures. On a phone it does, and more films at once.
  browseAs: platform.desktop ? "grid" : "list",
  wholeFolders: [],
  sortBy: "name",
  sortDown: false,
  deviceSortBy: "modified",
  deviceSortDown: true,
  resume: true,
  playNext: true,
  keepSpeed: true,
  speed: 1,
  hardware: true,
  skip: platform.desktop ? 5 : 10,
  heldSpeed: 2,
  volume: 1,
  muted: false,
  subtitles: true,
  subtitleSize: 1,
  subtitleColor: "white",
  subtitleShade: false,
  subtitleHeight: 0.06,
  connections: 4,
  serverCovers: true,
};

type Name = keyof Settings;

const names = Object.keys(DEFAULTS) as Name[];

/** Every setting, as a signal. Change them with `change`. */
export const settings = Object.fromEntries(names.map((name) => [name, signal(DEFAULTS[name])])) as unknown as {
  readonly [K in Name]: Signal<Settings[K]>;
};

const waiting = new Map<Name, ReturnType<typeof setTimeout>>();

/** Sets it at once, and keeps it shortly after: a slider changes it many times. */
export function change<K extends Name>(name: K, value: Settings[K]) {
  settings[name].set(value);
  clearTimeout(waiting.get(name));
  waiting.set(
    name,
    setTimeout(() => {
      waiting.delete(name);
      System.setSetting(name, JSON.stringify(value)).catch((error) => console.warn("setting not kept", name, error));
    }, 250),
  );
}

/** Takes over what was kept. What does not fit any more is left at its default. */
export function restore(kept: Record<string, string>) {
  for (const name of names) {
    const text = kept[name];
    if (text === undefined) continue;
    try {
      const value: unknown = JSON.parse(text);
      const usual = DEFAULTS[name];
      if (typeof value === typeof usual && Array.isArray(value) === Array.isArray(usual)) {
        (settings[name] as Signal<unknown>).set(value);
      }
    } catch {
      console.warn("setting not read", name);
    }
  }
}
