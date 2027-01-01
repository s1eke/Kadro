import type { Playlist } from "kadro-native";
import { Scroll, type ViewRef } from "nsh";
import { t } from "nsh/i18n";
import { nav, touch } from "../nav";
import { newPlaylist } from "../store/actions";
import { playlists, stillOf } from "../store/library";
import { listEntries, sumOf } from "../store/playlists";
import { Button } from "../ui/button";
import { Card } from "../ui/card";
import { ContextMenu } from "../ui/menu";
import { INSET, Middle, Page, scrolls } from "../ui/page";
import { Empty } from "../ui/state";
import { type Film, useTable } from "../ui/table";

export function PlaylistsPage() {
  const make = async () => {
    const id = await newPlaylist();
    if (id !== undefined) nav.push({ name: "playlist", id });
  };
  const film = useTable()(() => playlists().length);
  return (
    <Page
      title={t("nav.playlists")}
      testID="playlists"
      actions={() => (
        <Button kind={touch ? "secondary" : "ghost"} icon="plus" label={t("playlist.newMenu")} onPress={() => void make()} />
      )}
    >
      <If
        when={playlists().length > 0}
        else={
          <Middle>
            <Empty icon="list-video" title={t("playlist.none")} note={t("playlist.noneNote")}>
              <Button icon="plus" text={t("playlist.newMenu")} onPress={() => void make()} />
            </Empty>
          </Middle>
        }
      >
        <Scroll {...scrolls()} {...film.keys} class="flex-1" contentClass={`flex-row flex-wrap gap-5 ${INSET} pb-6 pt-2`}>
          <Each of={playlists()} key={(list) => list.id}>
            {(list, index) => (
              <Roll
                list={list()}
                index={index()}
                film={film}
                onPress={() => nav.push({ name: "playlist", id: list().id })}
              />
            )}
          </Each>
        </Scroll>
      </If>
    </Page>
  );
}

/** A playlist: the picture of the first video in it. */
function Roll(props: { list: Playlist; index: number; film: Film; onPress: () => void }) {
  const first = () => props.list.first[0];
  const still = () => first() && stillOf({ place: first()!.place, media: first()! });
  let card: ViewRef | undefined;
  props.film.lay(() => card, () => props.index);
  return (
    <ContextMenu entries={() => listEntries(props.list)} of={() => card}>
      <Card
        ref={(view) => (card = view)}
        still={still()}
        loading={!!first() && still() === undefined}
        title={props.list.name}
        note={sumOf(props.list)}
        onPress={props.onPress}
      />
    </ContextMenu>
  );
}
