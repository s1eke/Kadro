import { t } from "nsh/i18n";
import type { IconName } from "../ui/icon";
import type { Folder } from "./library";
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
