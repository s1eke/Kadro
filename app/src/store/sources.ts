import { type Source, Sources } from "kadro-native";
import { t } from "nsh/i18n";
import { nav, open } from "../nav";
import { confirm } from "../ui/dialog";
import type { Entry } from "../ui/menu";
import { attempt } from "./actions";
import { serverAsk } from "./asks";
import { type Folder, samePlace } from "./library";
import { change, settings } from "./settings";

/** Leaves the page of a place that is no more. */
function leave(gone: (route: ReturnType<typeof nav.routes>[number]) => boolean) {
  if (nav.routes().some(gone)) open({ name: "library" });
}

/** Takes a folder off the list. Its files stay where they are. */
export function removeFolder(folder: Folder) {
  leave((route) => route.name === "folder" && samePlace(route.place, folder.place));
  if (folder.usage) change("hiddenFolders", [...settings.hiddenFolders(), folder.place.path]);
  else change("folders", settings.folders().filter((path) => path !== folder.place.path));
}

export async function removeServer(server: Source) {
  const sure = await confirm({
    title: t("server.removeAsk", { name: server.name }),
    message: t("server.removeNote"),
    action: t("action.remove"),
  });
  if (!sure) return;
  leave((route) => route.name === "folder" && route.place.source === server.id);
  await attempt(() => Sources.remove(server.id));
}

export function serverEntries(server: Source): Entry[] {
  return [
    { label: t("server.edit"), icon: "pencil", run: () => serverAsk.set({ server }) },
    "-",
    { label: t("server.remove"), icon: "trash-2", danger: true, run: () => void removeServer(server) },
  ];
}
