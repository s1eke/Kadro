import type { Playlist } from "kadro-native";
import { Image, Scroll, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { nav } from "../nav";
import { newPlaylist } from "../store/actions";
import { span } from "../store/format";
import { playlists } from "../store/library";
import { listEntries } from "../store/playlists";
import { Button, RING } from "../ui/button";
import { Corners, Holes, Leader } from "../ui/film";
import { ContextMenu } from "../ui/menu";
import { INSET, Page } from "../ui/page";
import { Empty } from "../ui/state";

export function PlaylistsPage() {
  const make = async () => {
    const id = await newPlaylist();
    if (id !== undefined) nav.push({ name: "playlist", id });
  };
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
        <Scroll class="flex-1" contentClass={`flex-row flex-wrap gap-5 ${INSET} pb-6 pt-2`}>
          <Each of={playlists()} key={(list) => list.id}>
            {(list) => <Roll list={list()} onPress={() => nav.push({ name: "playlist", id: list().id })} />}
          </Each>
        </Scroll>
      </If>
    </Page>
  );
}

/** A playlist: a short strip with its first pictures. */
function Roll(props: { list: Playlist; onPress: () => void }) {
  const places = [0, 1, 2];
  return (
    <ContextMenu entries={() => listEntries(props.list)}>
      <View
        role="button"
        class={`group w-[273px] ${RING}`}
        accessibilityLabel={`${props.list.name}，${countOf(props.list)}`}
        onPress={() => props.onPress()}
      >
        <View class="gap-1 bg-film py-1">
          <Holes count={13} />
          <View class="h-[50px] flex-row gap-1.5 px-1.5">
            <Each of={places}>
              {(at) => (
                <View class="flex-1 overflow-hidden rounded-frame bg-film-frame">
                  <If
                    when={props.list.stills[at()]}
                    else={
                      <If when={at() < props.list.count}>
                        <Leader mark={String(at() + 1)} class="flex-1" />
                      </If>
                    }
                  >
                    {(still) => <Image src={still()} class="absolute inset-0 object-cover" />}
                  </If>
                </View>
              )}
            </Each>
          </View>
          <Holes count={13} />
          <Corners />
        </View>
        <Text class="line-clamp-1 pt-2 text-body font-medium text-foreground">{props.list.name}</Text>
        <Text class="line-clamp-1 text-label text-muted-foreground">{countOf(props.list)}</Text>
      </View>
    </ContextMenu>
  );
}

export function countOf(list: Pick<Playlist, "count" | "duration">): string {
  const count = list.count === 1 ? t("playlist.one") : t("playlist.count", { count: list.count });
  return list.duration > 0 ? `${count} · ${span(list.duration)}` : count;
}
