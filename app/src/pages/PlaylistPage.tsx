import { Library, type PlaylistItem } from "kadro-native";
import { computed, resource, signal, Text, View, type ViewRef } from "nsh";
import { t } from "nsh/i18n";
import { layout } from "../nav";
import { fromMedia, play } from "../player/queue";
import { attempt, entriesOf, noteOf } from "../store/actions";
import { addressAsk } from "../store/asks";
import { clock } from "../store/format";
import { changes, keyOf, lengthOf, playlists, seenOf, stillOf } from "../store/library";
import { addFiles, listEntries, sumOf } from "../store/playlists";
import { Button, Trigger } from "../ui/button";
import { Icon } from "../ui/icon";
import { type Entry, makeWay, Menu } from "../ui/menu";
import { INSET, Middle, Page } from "../ui/page";
import { Cell, Row, Thumb } from "../ui/row";
import { Rows } from "../ui/rows";
import { Empty, Failed, Waiting } from "../ui/state";

/** The videos of a playlist, in the order the user gives them. */
export function PlaylistPage(props: { id: number }) {
  const list = computed(() => playlists().find((list) => list.id === props.id));
  const items = resource(
    () => `${changes().playlists}/${changes().history}`,
    () => Library.playlistItems(props.id),
  );
  const start = (at: number) => play((items() ?? []).map((item) => fromMedia(item.media)), at);

  /** Puts the item `id` at the place `to`: shown at once, and kept after. */
  const move = (id: number, to: number) => {
    const now = items() ?? [];
    const from = now.findIndex((item) => item.id === id);
    const at = Math.max(0, Math.min(now.length - 1, to));
    if (from < 0 || from === at) return;
    const next = [...now];
    next.splice(at, 0, ...next.splice(from, 1));
    items.mutate(next);
    void attempt(() => Library.moveInPlaylist(id, at));
  };

  return (
    <Page
      title={list()?.name ?? t("nav.playlists")}
      testID="playlist"
      actions={() => (
        <If when={list()}>
          {(list) => (
            <>
              <Button
                leads
                icon="play"
                text={layout() === "narrow" ? undefined : t("action.playAll")}
                label={t("action.playAll")}
                disabled={list().count === 0}
                onPress={() => start(0)}
              />
              <Menu
                align="end"
                trigger={<Trigger kind="ghost" icon="ellipsis" label={t("action.more")} />}
                entries={() => listEntries(list())}
              />
            </>
          )}
        </If>
      )}
    >
      <If when={list()}>
        {(list) => <Text class={`${INSET} pb-3 text-label text-muted-foreground`}>{sumOf(list())}</Text>}
      </If>
      <If
        when={!items.error()}
        else={
          <Middle>
            <Failed error={items.error()} onRetry={() => items.refetch()} />
          </Middle>
        }
      >
        <Rows
          each={items() ?? []}
          keyOf={(item) => String(item.id)}
          rowHeight={52}
          empty={
            items.loading() ? (
              <Waiting />
            ) : (
              <Empty icon="list-video" title={t("playlist.empty")} note={t("playlist.emptyNote")}>
                <If when={list()}>
                  {(list) => (
                    <>
                      <Button
                        icon="file-plus"
                        text={t("menu.asks", { label: t("playlist.addFiles") })}
                        onPress={() => void addFiles(list())}
                      />
                      <Button
                        icon="link"
                        text={t("menu.asks", { label: t("playlist.addAddress") })}
                        onPress={() => addressAsk.set({ list: list() })}
                      />
                    </>
                  )}
                </If>
              </Empty>
            )
          }
        >
          {(item, index, ref) => (
            <ItemRow
              item={item()}
              index={index()}
              count={items()?.length ?? 0}
              ref={ref}
              onPlay={() => start(index())}
              onMove={move}
            />
          )}
        </Rows>
      </If>
    </Page>
  );
}

function ItemRow(props: {
  item: PlaylistItem;
  index: number;
  count: number;
  ref: (view: ViewRef) => void;
  onPlay: () => void;
  onMove: (id: number, to: number) => void;
}) {
  const media = () => props.item.media;
  const length = () => lengthOf(media());
  const over = signal<"before" | "after" | null>(null);
  const entries = (): Entry[] =>
    entriesOf(fromMedia(media()), [
      { label: t("playlist.up"), icon: "arrow-up", disabled: props.index === 0, run: () => props.onMove(props.item.id, props.index - 1) },
      {
        label: t("playlist.down"),
        icon: "arrow-down",
        disabled: props.index === props.count - 1,
        run: () => props.onMove(props.item.id, props.index + 1),
      },
      "-",
      {
        label: t("playlist.takeOut"),
        icon: "x",
        run: () => void attempt(() => Library.removeFromPlaylist(props.item.id)),
      },
    ]);
  return (
    <View
      class="data-dragging:opacity-40"
      dragValue={{ item: props.item.id, from: props.index }}
      canDrop={(value) => typeof (value as { item?: unknown })?.item === "number"}
      onDragOver={({ y, height }) => {
        makeWay();
        over.set(y < height / 2 ? "before" : "after");
      }}
      onDragLeave={() => over.set(null)}
      onDrop={({ value, y, height }) => {
        over.set(null);
        const { item, from } = value as { item: number; from: number };
        const before = y < height / 2 ? props.index : props.index + 1;
        props.onMove(item, from < before ? before - 1 : before);
      }}
    >
      <If when={over()}>
        {(side) => (
          <View class={`absolute inset-x-2.5 h-0.5 rounded-full bg-primary ${side() === "before" ? "top-0" : "bottom-0"}`} />
        )}
      </If>
      <Row
        ref={props.ref}
        title={media().title}
        note={noteOf(fromMedia(media()))}
        lead={
          <>
            <Text class="w-6 text-right font-mono text-code text-muted-foreground">{props.index + 1}</Text>
            <Thumb
              still={stillOf({ place: media().place, media: media() })}
              title={media().title}
              seen={seenOf(media())}
              shared={keyOf(media().place)}
            />
          </>
        }
        entries={entries}
        onPress={props.onPlay}
      >
        {/* A narrow window has no room for a column, and the note tells it too. */}
        <If when={layout() !== "narrow"}>
          <Cell end width="w-16">
            {length() ? clock(length()) : ""}
          </Cell>
        </If>
        <Icon name="grip-vertical" class="tint-muted-foreground opacity-0 group-hover:opacity-100 pointer-coarse:opacity-100" />
      </Row>
    </View>
  );
}
