// What places are called, in a few words.
import type { Place } from "kadro-native";
import { t } from "nsh/i18n";
import type { IconName } from "../ui/icon";
import { decoded, nameAt } from "./address";
import { type Folder, isLocal, samePlace, serverOf, usual } from "./library";
import { folderName } from "./open";

/** What a folder of this device is called. The system's own have names in the app's language. */
export function nameOf(folder: Folder): string {
  switch (folder.usage) {
    case "videos":
      return t("folder.videos");
    case "downloads":
      return t("folder.downloads");
    case "documents":
      return t("folder.documents");
    case "storage":
      return t("folder.storage");
    case "card":
      return t("folder.card", { name: folderName(folder.place.path) });
    case null:
      return folderName(folder.place.path);
  }
}

/** What any folder is called, wherever it is told of: the system's own as above, and others by their `name`. */
export function calledAt(place: Place, name: string): string {
  const folder = usual().find((folder) => samePlace(folder.place, place));
  return folder ? nameOf(folder) : name;
}

/** The path of a video from a folder on that it is below, as people read it. */
export function pathBelow(folder: Place, { kind, path }: Place): string {
  const below = path.slice(folder.path.length).replace(/^[\\/]/, "");
  return kind === "file" ? below : below.split("/").map(decoded).join("/");
}

/** The folders on that path, in words. None for a video that is right in the folder. */
export const wayBelow = (folder: Place, place: Place) =>
  pathBelow(folder, place).split(/[\\/]/).slice(0, -1).join(" / ");

/** Where a video is: its folder, or its server. */
export function whereOf(place: Place): string {
  if (place.kind === "file") {
    const path = place.path.replace(/[\\/][^\\/]*$/, "");
    return calledAt({ kind: "file", path }, folderName(path));
  }
  if (isLocal(place)) return t("nav.device");
  const host = /^[^/]+:\/\/(?:[^@/]*@)?(\[[^\]]+\]|[^/:?#]+)/.exec(place.path)?.[1];
  return serverOf(place)?.name ?? (host ? nameAt(host) : t("nav.cloud"));
}

export function iconOf(folder: Folder): IconName {
  switch (folder.usage) {
    case "videos":
      return "film";
    case "downloads":
      return "download";
    case "storage":
    case "card":
      return "hard-drive";
    default:
      return "folder";
  }
}
