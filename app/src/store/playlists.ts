import { Library, type Playlist } from "kadro-native";
import { t } from "nsh/i18n";
import { nav } from "../nav";
import { fromMedia, play } from "../player/queue";
import { confirm } from "../ui/dialog";
import type { Entry } from "../ui/menu";
import { attempt } from "./actions";
import { askName } from "./asks";
import { span } from "./format";

export async function playList(id: number, from = 0) {
  const items = await attempt(() => Library.playlistItems(id));
  if (items) play(items.map((item) => fromMedia(item.media)), from);
}

/** `1 部`, `12 部`: how many videos. */
export function countOf(count: number): string {
  if (count === 0) return t("playlist.nothing");
  return count === 1 ? t("playlist.one") : t("playlist.count", { count });
}

/** How many videos there are in a playlist, and how long they are together. */
export function sumOf(list: Pick<Playlist, "count" | "duration">): string {
  const count = countOf(list.count);
  return list.duration > 0 ? `${count} · ${span(list.duration)}` : count;
}

/** What can be done with a playlist. */
export function listEntries(list: Playlist): Entry[] {
  return [
    { label: t("action.play"), icon: "play", disabled: list.count === 0, run: () => void playList(list.id) },
    {
      label: t("action.rename"),
      icon: "pencil",
      run: () =>
        void askName({ title: t("playlist.rename"), action: t("action.rename"), value: list.name }).then((name) => {
          if (name && name !== list.name) void attempt(() => Library.renamePlaylist(list.id, name));
        }),
    },
    "-",
    {
      label: t("action.delete"),
      icon: "trash-2",
      danger: true,
      run: () =>
        void confirm({
          title: t("playlist.deleteAsk", { name: list.name }),
          message: t("playlist.deleteNote"),
          action: t("action.delete"),
        }).then(async (sure) => {
          if (!sure) return;
          // Its page goes with it.
          for (const route of nav.routes()) {
            if (route.name !== "playlist" || route.id !== list.id) continue;
            if (nav.routes().length > 1) nav.remove(route);
            else nav.setRoutes([{ name: "playlists" }]);
          }
          await attempt(() => Library.deletePlaylist(list.id));
        }),
    },
  ];
}
