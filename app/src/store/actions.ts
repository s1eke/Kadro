// What can be done with a video in a list: the same wherever it is listed.
import { type Known, Library, System } from "kadro-native";
import { Clipboard, platform } from "nsh";
import { t } from "nsh/i18n";
import { open } from "../nav";
import { type Item, playAmong, playerShown, playNext } from "../player/queue";
import type { CardProps } from "../ui/card";
import type { Entry } from "../ui/menu";
import { say } from "../ui/toast";
import { askName } from "./asks";
import { clock, labelOf, span } from "./format";
import { addressOf, isLocal, keyOf, lengthOf, playlists, seenOf, stillOf } from "./library";
import { codeOf, explain } from "./words";

export const known = ({ place, title, guessed }: Item): Known => ({ place, title: guessed ? undefined : title });

/** Runs `work`, and says so when it fails. */
export async function attempt<T>(work: () => Promise<T>): Promise<T | undefined> {
  try {
    return await work();
  } catch (error) {
    if (!codeOf(error)) console.warn(error);
    say(explain(error), { bad: true });
    return undefined;
  }
}

/** Shows a file in the system's file manager, or what is in a folder. */
export const reveal = (path: string) => void attempt(() => System.reveal(path));

/** Makes a playlist, of `items` if there are any. */
export async function newPlaylist(items: readonly Item[] = []): Promise<number | undefined> {
  const name = await askName({ title: t("playlist.new"), action: t("action.create"), value: "" });
  if (!name) return undefined;
  return attempt(async () => {
    const id = await Library.createPlaylist(name);
    if (items.length > 0) {
      await Library.addToPlaylist(id, items.map(known));
      say(t("playlist.added", { name }), { icon: "check" });
    }
    return id;
  });
}

/** Makes an empty playlist and goes to it: filling it comes next. */
export async function startPlaylist() {
  const id = await newPlaylist();
  if (id !== undefined) open({ name: "playlist", id });
}

/** The menu that puts `items` into a playlist. */
export function addTo(items: () => readonly Item[]): Entry[] {
  return [
    ...playlists().map((list) => ({
      label: list.name,
      icon: "list-video" as const,
      run: () =>
        void attempt(async () => {
          await Library.addToPlaylist(list.id, items().map(known));
          say(t("playlist.added", { name: list.name }), { icon: "check" });
        }),
    })),
    "-",
    { label: t("playlist.newMenu"), icon: "plus", run: () => void newPlaylist(items()) },
  ];
}

/** What a video's context menu offers. `more` goes before what takes it away. `origin` is the group its picture is in. */
export function entriesOf(item: Item, more: Entry[] = [], origin?: string): Entry[] {
  const { place, media } = item;
  const address = addressOf(place);
  const begun = !!media && media.position > 0;
  return [
    { label: begun ? t("action.resume") : t("action.play"), icon: "play", run: () => void playAmong(item, { origin }) },
    begun && { label: t("action.restart"), icon: "rotate-ccw", run: () => void playAmong(item, { from: 0, origin }) },
    playerShown() && { label: t("action.playNext"), icon: "corner-down-left", run: () => playNext([item]) },
    { label: t("playlist.addTo"), icon: "list-plus", more: () => addTo(() => [item]) },
    "-",
    place.kind === "file" &&
      platform.desktop && { label: t("action.reveal"), icon: "folder-open", run: () => reveal(place.path) },
    !!address && {
      label: t("action.copyAddress"),
      icon: "copy",
      run: () => {
        void Clipboard.writeText(address);
        say(t("state.copied"), { icon: "check" });
      },
    },
    ...more,
    !!media && {
      label: t("history.forget"),
      icon: "eye-off",
      run: () => void attempt(() => Library.forget(media.id)),
    },
  ];
}

/** How far a video was seen, in words. */
export function noteOf(item: Item): string | undefined {
  const { media } = item;
  const length = lengthOf(item);
  if (media?.finished) return t("seen.finished");
  if (media && length && media.position > 0) return t("seen.left", { span: span(length - media.position) });
  return length ? span(length) : undefined;
}

/** A video as a card. The picture of one that was not begun says how long it is: `aside` is what stands beneath instead. */
export function cardOf(item: Item, aside?: string): CardProps {
  const still = stillOf(item);
  const length = lengthOf(item);
  const note = noteOf(item);
  const begun = !!item.media && (item.media.finished || item.media.position > 0);
  return {
    still,
    loading: still === undefined,
    shared: keyOf(item.place),
    title: item.title,
    note: begun ? note : (aside ?? note),
    label: labelOf(item.title, note),
    length: length ? clock(length) : undefined,
    seen: seenOf(item.media),
    finished: item.media?.finished,
    remote: !isLocal(item.place),
  };
}
