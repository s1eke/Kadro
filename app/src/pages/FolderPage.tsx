import { Browser, type Crumb, type Entry, type Place } from "kadro-native";
import { computed, resource, signal, Text, untracked, View, type ViewRef } from "nsh";
import { t } from "nsh/i18n";
import { layout, nav } from "../nav";
import { fromEntry, play, playerShown } from "../player/queue";
import { entriesOf, frameOf, noteOf } from "../store/actions";
import { serverAsk } from "../store/asks";
import { bytes, clock, date } from "../store/format";
import {
  changes,
  isTop,
  keyOf,
  lengthOf,
  markOf,
  samePlace,
  seenOf,
  serverOf,
  servers,
  stillOf,
} from "../store/library";
import { change, settings, type Settings } from "../store/settings";
import { isKept, keepEntry } from "../store/sources";
import { ofGuest, ofServer } from "../store/words";
import { Button, RING, Trigger } from "../ui/button";
import { Search } from "../ui/field";
import { Seen } from "../ui/film";
import { Icon } from "../ui/icon";
import { type Entry as MenuEntry, Menu } from "../ui/menu";
import { INSET, Page } from "../ui/page";
import { Cell, Row, Thumb } from "../ui/row";
import { Rows } from "../ui/rows";
import { Empty, Failed, Waiting } from "../ui/state";
import { Proof } from "../ui/strip";
import { useTable } from "../ui/table";

/** The folders and videos at a place, on this device or on a server. */
export function FolderPage(props: { place: Place; title: string; way?: Crumb[] }) {
  // While the player is open the page is out of sight: a server need not be
  // asked again for each change of the history.
  const played = computed<number>((before) => (playerShown() ? (before ?? 0) : changes().history));
  // A server that was changed may let Kadro in now.
  const server = () => (props.place.source ? JSON.stringify(servers().find(({ id }) => id === props.place.source)) : "");
  const listing = resource(
    () => `${played()} ${server()}`,
    () => Browser.list(props.place),
  );
  return (
    <Page
      title={props.title}
      testID="folder"
      way={layout() === "narrow" ? undefined : () => <Way of={listing()?.way ?? props.way ?? []} title={props.title} />}
      actions={isTop(props.place) ? undefined : () => <Pin place={props.place} name={props.title} />}
    >
      <If when={listing()} else={<NotYet error={listing.error()} place={props.place} retry={() => listing.refetch()} />}>
        {(found) => <Videos entries={found().entries} way={found().way} />}
      </If>
    </Page>
  );
}

/** Keeps the folder at hand, or no longer. */
function Pin(props: { place: Place; name: string }) {
  const entry = () => keepEntry(props.place, props.name);
  return <Button kind="ghost" icon="pin" on={isKept(props.place)} label={entry().label} onPress={() => entry().run()} />;
}

function NotYet(props: { error: unknown; place: Place; retry: () => void }) {
  const server = () => serverOf(props.place);
  return (
    <If when={props.error} else={<Waiting />}>
      <Failed error={server()?.user ? props.error : ofGuest(props.error)} onRetry={props.retry}>
        <If when={ofServer(props.error) ? server() : null}>
          {(server) => (
            <Button icon="settings" text={t("server.edit")} onPress={() => serverAsk.set({ server: server() })} />
          )}
        </If>
      </Failed>
    </If>
  );
}

/** The folders on the way here. The last is the page's title. */
function Way(props: { of: Crumb[]; title: string }) {
  const before = () => props.of.slice(0, -1).slice(layout() === "wide" ? -3 : -1);
  const go = (crumb: Crumb) => {
    const routes = nav.routes();
    const at = routes.findLastIndex((route) => route.name === "folder" && samePlace(route.place, crumb.place));
    if (at >= 0) nav.pop(routes.length - 1 - at);
    else nav.push({ name: "folder", place: crumb.place, title: crumb.name, way: props.of.slice(0, props.of.indexOf(crumb) + 1) });
  };
  return (
    <View class="flex-row items-center gap-1">
      <Each of={before()} key={(crumb) => keyOf(crumb.place)}>
        {(crumb) => (
          <>
            <View
              role="link"
              class={`min-w-0 shrink rounded-control px-1.5 py-1 hover:bg-hover active:bg-press ${RING} first:-ml-1.5`}
              onPress={() => go(crumb())}
            >
              <Text class="line-clamp-1 text-body text-muted-foreground">{crumb().name}</Text>
            </View>
            <Icon name="chevron-right" class="size-3.5 tint-muted-foreground" />
          </>
        )}
      </Each>
      <Text
        role="header"
        accessibilityLevel={1}
        class={`line-clamp-1 shrink text-title font-semibold ${before().length > 0 ? "pl-1.5" : ""}`}
      >
        {props.title}
      </Text>
    </View>
  );
}

type SortBy = Settings["sortBy"];

const SORTS: { by: SortBy; key: "sort.name" | "sort.modified" | "sort.size" }[] = [
  { by: "name", key: "sort.name" },
  { by: "modified", key: "sort.modified" },
  { by: "size", key: "sort.size" },
];

interface Order {
  by: () => SortBy;
  down: () => boolean;
  /** Orders by it, or turns the order round when it goes by that already. */
  choose: (by: SortBy) => void;
  turn: () => void;
}

/** Entries come in the order of their names. The new and the large first is what people look for. */
function orderOf(by: "sortBy" | "deviceSortBy", down: "sortDown" | "deviceSortDown"): Order {
  const turn = () => change(down, !settings[down]());
  const choose = (next: SortBy) => {
    if (settings[by]() === next) return turn();
    change(by, next);
    change(down, next !== "name");
  };
  return { by: settings[by], down: settings[down], choose, turn };
}

const FOLDERS = orderOf("sortBy", "sortDown");
export const DEVICE = orderOf("deviceSortBy", "deviceSortDown");

/** What a folder holds: as rows, or as a proof sheet. */
export function Videos(props: { entries: Entry[]; way?: Crumb[]; order?: Order }) {
  const order = untracked(() => props.order) ?? FOLDERS;
  const search = signal("");
  const shown = computed(() => {
    const words = search().trim().toLowerCase();
    const found = words ? props.entries.filter((entry) => entry.name.toLowerCase().includes(words)) : [...props.entries];
    const by = order.by();
    const turn = order.down() ? -1 : 1;
    // Those that came at the same time stay in the order of their names.
    if (by !== "name") found.sort((a, b) => turn * ((a[by] ?? 0) - (b[by] ?? 0)));
    else if (order.down()) found.reverse();
    return [...found.filter((entry) => entry.folder), ...found.filter((entry) => !entry.folder)];
  });
  const videos = computed(() => shown().filter((entry) => !entry.folder));
  const grid = () => settings.browseAs() === "grid" && videos().length > 0;

  const enter = ({ place, name }: Entry) =>
    nav.push({ name: "folder", place, title: name, way: props.way && [...props.way, { name, place }] });
  const press = (entry: Entry) => {
    if (entry.folder) return enter(entry);
    const items = videos();
    play(items.map(fromEntry), items.indexOf(entry));
  };
  const entries = (entry: Entry): MenuEntry[] =>
    entry.folder
      ? [
          { label: t("action.open"), icon: "folder-open", run: () => enter(entry) },
          keepEntry(entry.place, entry.name),
        ]
      : entriesOf(fromEntry(entry));

  const nothing = () =>
    search() ? (
      <Empty mark="?" title={t("folder.notFound", { search: search() })} />
    ) : (
      <Empty mark="0" title={t("folder.empty")} note={t("folder.emptyNote")} />
    );

  const table = useTable();
  const Folders = () => {
    const folders = computed(() => shown().filter((entry) => entry.folder));
    const row = table(() => folders().length);
    return (
      <View {...row.keys} class={`flex-row flex-wrap gap-2 ${INSET} pb-5`}>
        <Each of={folders()} key={(entry) => keyOf(entry.place)}>
          {(entry, index) => {
            let button: ViewRef | undefined;
            row.lay(() => button, index);
            return (
              <Button
                ref={(view) => (button = view)}
                leads
                icon="folder"
                text={entry().name}
                class="max-w-60"
                onPress={() => enter(entry())}
              />
            );
          }}
        </Each>
      </View>
    );
  };

  return (
    <>
      <View class={`flex-row items-center gap-1.5 ${INSET} pb-2 pt-1`}>
        <Search
          value={search()}
          onChange={(text) => search.set(text)}
          placeholder={t("folder.search")}
          class="min-w-0 max-w-80 flex-1"
        />
        <If when={layout() !== "narrow"}>
          <View class="grow" />
        </If>
        <If when={grid() || layout() !== "wide"}>
          <Menu
            align="end"
            trigger={<Trigger kind="ghost" icon="arrow-up-down" label={t("sort.label")} />}
            entries={() => [
              ...SORTS.map(({ by, key }) => ({
                label: t(key),
                checked: order.by() === by,
                run: () => order.choose(by),
              })),
              "-",
              {
                label: order.down() ? t("sort.down") : t("sort.up"),
                icon: order.down() ? "arrow-down" : "arrow-up",
                run: order.turn,
              },
            ]}
          />
        </If>
        <Button
          kind="ghost"
          icon={settings.browseAs() === "grid" ? "list" : "layout-grid"}
          label={settings.browseAs() === "grid" ? t("folder.asList") : t("folder.asGrid")}
          onPress={() => change("browseAs", settings.browseAs() === "grid" ? "list" : "grid")}
        />
        <Button
          leads
          icon="play"
          text={layout() === "narrow" ? undefined : t("action.playAll")}
          label={t("action.playAll")}
          disabled={videos().length === 0}
          onPress={() => play(videos().map(fromEntry))}
        />
      </View>
      <If
        when={grid()}
        else={
          <>
            <If when={layout() === "wide" && shown().length > 0}>
              <Heads order={order} />
            </If>
            <Rows
              each={shown()}
              keyOf={(entry) => keyOf(entry.place)}
              rowHeight={layout() === "narrow" ? 56 : 36}
              empty={nothing()}
            >
              {(entry, _index, ref) => (
                <EntryRow
                  entry={entry()}
                  pictures={videos().length > 0}
                  ref={ref}
                  entries={() => entries(entry())}
                  onPress={() => press(entry())}
                />
              )}
            </Rows>
          </>
        }
      >
        <Proof
          table={table}
          header={
            <If when={shown().some((entry) => entry.folder)}>
              <Folders />
            </If>
          }
          each={videos()}
          keyOf={(entry) => keyOf(entry.place)}
          shotOf={(entry) => {
            const item = fromEntry(entry);
            return { ...frameOf(item), entries: () => entriesOf(item), onPress: () => press(entry) };
          }}
        />
      </If>
    </>
  );
}

const LANES = { seen: "w-24", length: "w-16", size: "w-20", modified: "w-24" };

/** The columns' names, which sort by them. */
function Heads(props: { order: Order }) {
  const Head = (head: { by?: SortBy; text: string; class: string }) => (
    <If
      when={head.by}
      else={<Text class={`text-right text-label text-muted-foreground ${head.class}`}>{head.text}</Text>}
    >
      {(by) => (
        <View
          role="button"
          class={`group flex-row items-center gap-1 rounded-control ${RING} ${head.class}`}
          onPress={() => props.order.choose(by())}
        >
          <Text class="text-label text-muted-foreground group-hover:text-foreground">{head.text}</Text>
          <If when={props.order.by() === by()}>
            <Icon name={props.order.down() ? "arrow-down" : "arrow-up"} class="size-3 tint-foreground" />
          </If>
        </View>
      )}
    </If>
  );
  return (
    <View class="px-[calc(var(--page)-10px)]">
      <View class="h-8 flex-row items-center gap-3 border-b border-line px-2.5">
        <Head by="name" text={t("sort.name")} class="flex-1" />
        <Head text="" class={LANES.seen} />
        <Head text={t("column.length")} class={LANES.length} />
        <Head by="size" text={t("sort.size")} class={`justify-end ${LANES.size}`} />
        <Head by="modified" text={t("sort.modified")} class={`justify-end ${LANES.modified}`} />
      </View>
    </View>
  );
}

function EntryRow(props: {
  entry: Entry;
  /** There are rows with pictures, whose names a folder's lines up with. */
  pictures: boolean;
  entries: () => MenuEntry[];
  onPress: () => void;
  ref: Parameters<typeof Row>[0]["ref"];
}) {
  const item = computed(() => fromEntry(props.entry));
  const narrow = () => layout() !== "wide";
  const seen = () => seenOf(props.entry.media);
  const length = () => lengthOf(item());
  const note = () => {
    if (!narrow()) return undefined;
    if (props.entry.folder) return undefined;
    return [noteOf(item()), bytes(props.entry.size)].filter(Boolean).join(" · ");
  };
  return (
    <Row
      ref={props.ref}
      title={props.entry.folder ? props.entry.name : item().title}
      note={note()}
      icon={props.entry.folder ? "folder" : "film"}
      lead={
        narrow() && props.pictures ? (
          <If
            when={!props.entry.folder}
            else={
              <View class="w-16 items-center">
                <Icon name="folder" class="tint-muted-foreground" />
              </View>
            }
          >
            <Thumb
              still={stillOf(props.entry)}
              mark={markOf(item().title)}
              seen={seen()}
              shared={keyOf(props.entry.place)}
            />
          </If>
        ) : undefined
      }
      entries={props.entries}
      onPress={props.onPress}
    >
      <If when={!narrow() && !props.entry.folder}>
        <View class={`${LANES.seen} flex-row items-center justify-end`}>
          <If when={props.entry.media?.finished}>
            <Icon name="check" class="size-3.5 tint-mark" />
          </If>
          <If when={props.entry.media?.finished ? null : seen()}>
            {(part) => <Seen part={part()} class="w-16 overflow-hidden rounded-full bg-input" />}
          </If>
        </View>
        <Cell end width={LANES.length}>
          {length() ? clock(length()) : ""}
        </Cell>
        <Cell end width={LANES.size}>
          {bytes(props.entry.size)}
        </Cell>
        <Cell end width={LANES.modified}>
          {date(props.entry.modified)}
        </Cell>
      </If>
    </Row>
  );
}
