// The places videos come from: folders of this device, servers, and folders on those.
import { type Place, type Source, Sources } from "kadro-native";
import { t } from "nsh/i18n";
import { layout, nav, open } from "../nav";
import { confirm } from "../ui/dialog";
import type { Entry } from "../ui/menu";
import { attempt } from "./actions";
import { serverAsk } from "./asks";
import { folderKey, folders, samePlace, topOf } from "./library";
import { change, type ServerFolder, settings } from "./settings";

/** The folders on a server that are listed beside it. */
export const foldersOn = (server: Source) => settings.serverFolders().filter((folder) => folder.source === server.id);

export const placeOf = ({ source, path }: ServerFolder): Place => ({ kind: "server", source, path });

/** Whether a folder is on the list of those that are always at hand: the sidebar, or the page for files. */
export function isKept(place: Place): boolean {
  if (place.kind === "file") return folders().some((folder) => samePlace(folder.place, place));
  return settings.serverFolders().some((folder) => samePlace(placeOf(folder), place));
}

/** Puts a folder on that list. */
export function keepFolder(place: Place, name: string) {
  if (isKept(place)) return;
  if (place.kind === "server") {
    change("serverFolders", [...settings.serverFolders(), { source: place.source!, path: place.path, name }]);
  } else if (settings.hiddenFolders().includes(place.path)) {
    change("hiddenFolders", settings.hiddenFolders().filter((path) => path !== place.path));
  } else {
    change("folders", [...settings.folders(), place.path]);
  }
}

/** Takes a folder off it. Its files stay where they are. */
export function removeFolder(place: Place) {
  if (place.kind === "server") {
    change("serverFolders", settings.serverFolders().filter((folder) => !samePlace(placeOf(folder), place)));
  } else if (settings.folders().includes(place.path)) {
    change("folders", settings.folders().filter((path) => path !== place.path));
  } else {
    change("hiddenFolders", [...settings.hiddenFolders(), place.path]);
  }
}

/** What keeps a folder on the list, or takes it off. */
export function keepEntry(place: Place, name: string) {
  const files = layout() === "narrow";
  return isKept(place)
    ? {
        label: files ? t("folder.removeFromFiles") : t("folder.remove"),
        icon: "x" as const,
        run: () => removeFolder(place),
      }
    : {
        label: files ? t("folder.keepInFiles") : t("folder.keep"),
        icon: "pin" as const,
        run: () => keepFolder(place, name),
      };
}

export async function removeServer(server: Source) {
  const sure = await confirm({
    title: t("server.removeAsk", { name: server.name }),
    message: t("server.removeNote"),
    action: t("action.remove"),
  });
  if (!sure) return;
  // Its pages go with it.
  if (nav.routes().some((route) => route.name === "folder" && route.place.source === server.id)) {
    open({ name: "library" });
  }
  change("serverFolders", settings.serverFolders().filter((folder) => folder.source !== server.id));
  const top = folderKey(topOf(server));
  change("wholeFolders", settings.wholeFolders().filter((folder) => !folder.startsWith(top)));
  await attempt(() => Sources.remove(server.id));
}

export function serverEntries(server: Source): Entry[] {
  return [
    { label: t("server.edit"), icon: "pencil", run: () => serverAsk.set({ server }) },
    "-",
    { label: t("server.remove"), icon: "trash-2", danger: true, run: () => void removeServer(server) },
  ];
}
