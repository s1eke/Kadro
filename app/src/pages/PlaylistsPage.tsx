import { t } from "nsh/i18n";
import { nav, touch } from "../nav";
import { newPlaylist } from "../store/actions";
import { playlists } from "../store/library";
import { listEntries, sumOf } from "../store/playlists";
import { Button } from "../ui/button";
import { Middle, Page } from "../ui/page";
import { Empty } from "../ui/state";
import { Grid } from "../ui/strip";
import { useTable } from "../ui/table";

/** All playlists, each a stack of its first films. */
export function PlaylistsPage() {
  const make = async () => {
    const id = await newPlaylist();
    if (id !== undefined) nav.push({ name: "playlist", id });
  };
  const table = useTable();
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
        <Grid
          name="playlists"
          table={table}
          each={playlists()}
          keyOf={(list) => `${list.id}`}
          shotOf={(list) => ({
            films: list.first,
            title: list.name,
            note: sumOf(list),
            entries: () => listEntries(list),
            onPress: () => nav.push({ name: "playlist", id: list.id }),
          })}
        />
      </If>
    </Page>
  );
}
