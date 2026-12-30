import type { Playlist } from "kadro-native";
import { Scroll, Text, View, type ViewRef } from "nsh";
import { t } from "nsh/i18n";
import { keyboardOn, nav } from "../nav";
import { newPlaylist } from "../store/actions";
import { labelOf } from "../store/format";
import { markOf, playlists, stillOf } from "../store/library";
import { listEntries, sumOf } from "../store/playlists";
import { Button } from "../ui/button";
import { Corners, Holes, Still } from "../ui/film";
import { ContextMenu } from "../ui/menu";
import { INSET, Page } from "../ui/page";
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
        <Button kind="ghost" icon="plus" label={t("playlist.newMenu")} onPress={() => void make()} />
      )}
    >
      <If
        when={playlists().length > 0}
        else={
          <Empty mark="1" title={t("playlist.none")} note={t("playlist.noneNote")}>
            <Button icon="plus" text={t("playlist.newMenu")} onPress={() => void make()} />
          </Empty>
        }
      >
        <Scroll {...film.keys} class="flex-1" contentClass={`flex-row flex-wrap gap-5 ${INSET} pb-6 pt-2`}>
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

/** A playlist: a short strip with its first pictures. */
function Roll(props: { list: Playlist; index: number; film: Film; onPress: () => void }) {
  const places = [0, 1, 2];
  const stillAt = (at: number) => {
    const media = props.list.first[at];
    return media && stillOf({ place: media.place, media });
  };
  let card: ViewRef | undefined;
  props.film.lay(() => card, () => props.index);
  return (
    <ContextMenu entries={() => listEntries(props.list)} of={() => card}>
      <View
        ref={(view) => (card = view)}
        role="button"
        class="group w-[273px]"
        accessibilityLabel={labelOf(props.list.name, sumOf(props.list))}
        onFocus={() => keyboardOn(card)}
        onPress={() => {
          keyboardOn(card);
          props.onPress();
        }}
      >
        <View class="gap-1 bg-film py-1">
          <Holes count={13} />
          <View class="h-[50px] flex-row gap-1.5 px-1.5">
            <Each of={places}>
              {(at) => (
                <If when={props.list.first[at()]} else={<View class="flex-1 rounded-frame bg-film-frame" />}>
                  {(media) => (
                    <Still
                      src={stillAt(at())}
                      mark={markOf(media().title)}
                      loading={stillAt(at()) === undefined}
                      class="flex-1"
                    />
                  )}
                </If>
              )}
            </Each>
          </View>
          <Holes count={13} />
          <Corners />
        </View>
        <Text class="line-clamp-1 pt-2 text-body font-medium text-foreground">{props.list.name}</Text>
        <Text class="line-clamp-1 text-label text-muted-foreground">{sumOf(props.list)}</Text>
      </View>
    </ContextMenu>
  );
}
