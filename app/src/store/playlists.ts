import { Browser, Library, type Playlist } from "kadro-native";
import { t } from "nsh/i18n";
import { nav } from "../nav";
import { fromAddress, fromEntry, fromMedia, type Item, play } from "../player/queue";
import { confirm } from "../ui/dialog";
import type { Entry } from "../ui/menu";
import { say } from "../ui/toast";
import { attempt, known } from "./actions";
import { tidyAddress } from "./address";
import { addressAsk, askName } from "./asks";
import { placeAt } from "./library";
import { chooseFiles, type Dropped, filesOf, isFolder } from "./open";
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
  return list.duration ? `${count} · ${span(list.duration)}` : count;
}

/** Puts on a playlist what `find` finds. */
async function add(list: Playlist, find: () => Promise<readonly Item[]>) {
  await attempt(async () => {
    const items = await find();
    if (items.length === 0) return say(t("open.none"), { bad: true });
    await Library.addToPlaylist(list.id, items.map(known));
    say(t("playlist.added", { name: list.name }), { icon: "check" });
  });
}

/** What is at an address: a video, or those in a folder on a server. */
async function filmsAt(address: string): Promise<Item[]> {
  if (!isFolder(address)) return [fromAddress(address)];
  const { entries } = await Browser.list(placeAt(address.endsWith("/") ? address : `${address}/`));
  return entries.filter((entry) => !entry.folder).map(fromEntry);
}

export const addAddress = (list: Playlist, address: string) => add(list, () => filmsAt(address));

/** Puts files on a playlist that the user chooses. */
export async function addFiles(list: Playlist) {
  const chosen = await chooseFiles(t("playlist.addFiles"), t("action.add"));
  if (chosen) await add(list, async () => chosen.map(fromEntry));
}

/** Puts on a playlist what the user dropped there: files, whole folders, or addresses. */
export async function addDropped(list: Playlist, { uris, links }: Dropped) {
  const paths = await filesOf(uris);
  if (paths.length > 0) await add(list, async () => (await Browser.videos(paths)).map(fromEntry));
  else if (links.length > 0) await add(list, async () => (await Promise.all(links.map(tidyAddress).map(filmsAt))).flat());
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
    { label: t("menu.asks", { label: t("playlist.addFiles") }), icon: "file-plus", run: () => void addFiles(list) },
    {
      label: t("menu.asks", { label: t("playlist.addAddress") }),
      icon: "link",
      run: () => addressAsk.set({ list }),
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
