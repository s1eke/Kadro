import { Library, type Media, type Playlist, type PlaylistItem } from "kadro-native";
import { computed, createAnimatedValue, resource, signal, Text, View, type ViewRef } from "nsh";
import { t } from "nsh/i18n";
import { layout } from "../nav";
import { fromMedia, play } from "../player/queue";
import { attempt, entriesOf, noteOf } from "../store/actions";
import { addressAsk } from "../store/asks";
import { clock, together } from "../store/format";
import { changes, keyOf, lengthOf, playlists, samePlace, seenOf, stillOf } from "../store/library";
import { addFiles, listEntries, sumOf } from "../store/playlists";
import { Bars } from "../ui/bars";
import { Button, Trigger } from "../ui/button";
import { Icon } from "../ui/icon";
import { useLight } from "../ui/light";
import { type Entry, Menu } from "../ui/menu";
import { rearrange } from "../ui/motion";
import { Movable } from "../ui/movable";
import { FADED, Middle, Page } from "../ui/page";
import { Cell, Row, Thumb } from "../ui/row";
import { Rows } from "../ui/rows";
import { Stack, STACKED } from "../ui/stack";
import { Empty, Failed, Waiting } from "../ui/state";
import { useLast, useWayBack } from "./away";

/** The pictures here that a film may fly out of. The first film is in both groups. */
const GROUPS = ["stack", "rows"] as const;
type Group = (typeof GROUPS)[number];

/** The videos of a playlist, in the order the user gives them. */
export function PlaylistPage(props: { id: number }) {
  const list = computed(() => playlists().find((list) => list.id === props.id));
  const items = resource(
    () => `${changes().playlists}/${changes().history}`,
    () => Library.playlistItems(props.id),
  );
  const films = computed(() => items()?.map(({ media }) => media) ?? list()?.first ?? []);
  const start = (at: number, origin: Group) => play(films().map(fromMedia), at, { origin });
  useWayBack(GROUPS, (group, film) =>
    (group === "stack" ? films().slice(0, 1) : films()).some(({ place }) => keyOf(place) === film),
  );
  const last = useLast();

  /** Shown at once, and kept after. What could not be kept is as it was. */
  const change = (next: PlaylistItem[], keep: () => Promise<void>) => {
    items.mutate(next);
    void attempt(async () => {
      try {
        await keep();
      } catch (error) {
        void items.refetch();
        throw error;
      }
    });
  };
  const move = (from: number, to: number) => {
    const next = [...(items() ?? [])];
    const item = next[from];
    const at = Math.max(0, Math.min(next.length - 1, to));
    if (!item || from === at) return;
    next.splice(from, 1);
    next.splice(at, 0, item);
    change(next, () => Library.moveInPlaylist(item.id, at));
  };
  const takeOut = ({ id }: PlaylistItem) => {
    rearrange();
    change((items() ?? []).filter((item) => item.id !== id), () => Library.removeFromPlaylist(id));
  };

  const scrolled = createAnimatedValue(0);
  useLight(() => (films()[0] ? stillOf({ place: films()[0]!.place, media: films()[0] }) : null), scrolled);
  /** How far the page is scrolled, and how far when the large name is out of sight. */
  const [top, end] = [signal(0), signal(0)];
  let button: ViewRef | undefined;
  return (
    <Page
      title={list()?.name ?? t("nav.playlists")}
      named={films().length > 0 && top() <= end()}
      testID="playlist"
      actions={() => (
        <If when={list()}>
          {(list) => (
            <Menu
              align="end"
              trigger={<Trigger kind="ghost" icon="ellipsis" label={t("action.more")} />}
              entries={() => listEntries(list())}
            />
          )}
        </If>
      )}
    >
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
          rowHeight={60}
          scrolled={scrolled}
          onScroll={(y) => top.set(y)}
          above={() => button}
          header={
            <If when={films().length > 0 ? list() : undefined}>
              {(list) => (
                <Head
                  list={list()}
                  films={films()}
                  ref={(view) => (button = view)}
                  onName={(y) => end.set(y)}
                  onPlay={() => start(0, "stack")}
                />
              )}
            </If>
          }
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
            <Movable of={`playlist/${props.id}`} index={index()} onMove={move}>
              <ItemRow
                item={item()}
                index={index()}
                count={films().length}
                on={!!last() && samePlace(last()!.place, item().media.place)}
                ref={ref}
                onPlay={() => start(index(), "rows")}
                onMove={(to) => {
                  rearrange();
                  move(index(), to);
                }}
                onTakeOut={() => takeOut(item())}
              />
            </Movable>
          )}
        </Rows>
      </If>
    </Page>
  );
}

/** What the list is: its films one behind the other, its name, large, and the way into it. */
function Head(props: {
  list: Playlist;
  films: readonly Media[];
  /** Its button. */
  ref: (view: ViewRef) => void;
  /** Where its name is out of sight, or nearly so: how far the page is scrolled then. */
  onName: (y: number) => void;
  onPlay: () => void;
}) {
  const narrow = () => layout() === "narrow";
  let [height, below] = [0, 0];
  const tell = () => props.onName(height - GAP - below - FADED);
  return (
    <View
      class={`px-2.5 ${narrow() ? "gap-4" : "flex-row items-end gap-7"}`}
      style={{ paddingBottom: GAP }}
      onLayout={({ bounds }) => {
        height = bounds.size.height;
        tell();
      }}
    >
      {/* The picture is for the mouse. The keyboard and screen readers have the button. */}
      <View
        class={`group ${narrow() ? "h-52" : "aspect-video w-65"}`}
        style={{ marginTop: STACKED }}
        focusable={false}
        accessibilityElementsHidden
        onPress={() => props.onPlay()}
      >
        <Stack films={props.films} group="stack" />
      </View>
      <View class={narrow() ? "" : "min-w-0 flex-1"}>
        <Text
          role="header"
          accessibilityLevel={2}
          accessibilityLabel={props.list.name}
          class="line-clamp-2 text-display font-bold tracking-tight text-foreground"
        >
          {together(props.list.name)}
        </Text>
        <View
          class="items-start gap-4 pt-1"
          onLayout={({ bounds }) => {
            below = bounds.size.height;
            tell();
          }}
        >
          <Text class="text-body text-muted-foreground">{sumOf(props.list)}</Text>
          <Button
            leads
            ref={props.ref}
            kind="primary"
            size="lg"
            icon="play"
            text={t("action.playAll")}
            onPress={() => props.onPlay()}
          />
        </View>
      </View>
    </View>
  );
}

/** Between its button and the first row. */
const GAP = 24;

function ItemRow(props: {
  item: PlaylistItem;
  index: number;
  count: number;
  /** It was in the player last. */
  on: boolean;
  ref: (view: ViewRef) => void;
  onPlay: () => void;
  onMove: (to: number) => void;
  onTakeOut: () => void;
}) {
  const media = () => props.item.media;
  const length = () => lengthOf(media());
  const narrow = () => layout() === "narrow";
  /** How long it is has a column of its own, where there is room for one. */
  const note = () => (narrow() || media().finished || seenOf(media()) ? noteOf(fromMedia(media())) : undefined);
  const entries = (): Entry[] =>
    entriesOf(
      fromMedia(media()),
      [
        { label: t("playlist.up"), icon: "arrow-up", disabled: props.index === 0, run: () => props.onMove(props.index - 1) },
        {
          label: t("playlist.down"),
          icon: "arrow-down",
          disabled: props.index === props.count - 1,
          run: () => props.onMove(props.index + 1),
        },
        "-",
        { label: t("playlist.takeOut"), icon: "x", run: () => props.onTakeOut() },
      ],
      "rows",
    );
  return (
    <Row
      ref={props.ref}
      title={media().title}
      note={note()}
      current={props.on}
      class="min-h-15"
      lead={
        <>
          <View class="w-5 items-start">
            <If
              when={props.on}
              else={<Text class="font-mono text-code text-muted-foreground">{props.index + 1}</Text>}
            >
              <Bars dance={false} class="bg-foreground" />
            </If>
          </View>
          <Thumb
            still={stillOf({ place: media().place, media: media() })}
            title={media().title}
            seen={seenOf(media())}
            shared={keyOf(media().place)}
            group="rows"
            class="w-20"
          />
        </>
      }
      entries={entries}
      onPress={props.onPlay}
    >
      <If when={!narrow()}>
        <Cell end width="w-16">
          {length() ? clock(length()) : ""}
        </Cell>
      </If>
      <Icon name="grip-vertical" class="tint-muted-foreground opacity-0 group-hover:opacity-100 pointer-coarse:opacity-100" />
    </Row>
  );
}
