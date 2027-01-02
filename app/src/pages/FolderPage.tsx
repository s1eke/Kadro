import { Browser, type Crumb, type Entry, type Listing, type Place } from "kadro-native";
import { computed, type JSX, type Resource, resource, signal, Text, untracked, View } from "nsh";
import { t } from "nsh/i18n";
import { layout, nav } from "../nav";
import { fromEntry, play } from "../player/queue";
import { cardOf, entriesOf, noteOf } from "../store/actions";
import { serverAsk } from "../store/asks";
import { bytes, clock, date, labelOf } from "../store/format";
import {
  folderKey,
  foldersKey,
  isTop,
  keyOf,
  lengthOf,
  samePlace,
  seenOf,
  serverOf,
  servers,
  stillOf,
} from "../store/library";
import { calledAt, pathBelow, wayBelow } from "../store/places";
import { change, settings, type Settings } from "../store/settings";
import { isKept, keepEntry } from "../store/sources";
import { explain, ofGuest, ofServer } from "../store/words";
import { Busy } from "../ui/busy";
import { Button, RING, Trigger } from "../ui/button";
import { Search } from "../ui/field";
import { Icon } from "../ui/icon";
import { type Entry as MenuEntry, Menu } from "../ui/menu";
import { INSET, Middle, Page } from "../ui/page";
import { Seen } from "../ui/picture";
import { Cell, Row, Thumb } from "../ui/row";
import { Rows } from "../ui/rows";
import { Empty, Failed, Waiting } from "../ui/state";
import { Grid, Plates } from "../ui/strip";
import { useTable } from "../ui/table";

/** What is in a folder, or `all` the videos in it and below it. */
interface Shown extends Listing {
  all: boolean;
}

/** The folders and videos at a place, on this device or on a server. */
export function FolderPage(props: { place: Place; title: string; way?: Crumb[] }) {
  // A server that was changed may let Kadro in now.
  const server = () => (props.place.source ? JSON.stringify(servers().find(({ id }) => id === props.place.source)) : "");
  const key = () => folderKey(props.place);
  const whole = () => settings.wholeFolders().includes(key());
  const turn = () => {
    const others = settings.wholeFolders().filter((folder) => folder !== key());
    change("wholeFolders", whole() ? others : [...others, key()]);
  };
  const listing: Resource<Shown> = resource(
    () => `${foldersKey()} ${server()} ${whole()}`,
    async (_, { signal }) => {
      if (!whole()) return { all: false, ...(await Browser.list(props.place)) };
      const all = await Browser.all(props.place, (found) => {
        if (signal.aborted) return false;
        // Once they were all there they stay until all of them are there anew.
        const before = listing();
        if (found && !(found.more && before?.all && !before.more)) listing.mutate({ all: true, ...found });
        return true;
      });
      return { all: true, ...all };
    },
  );
  /** Nothing is read yet, or not as it is wanted by now. */
  const waits = () => listing()?.all !== whole();
  const title = () => calledAt(props.place, props.title);
  return (
    <Page
      title={title()}
      testID="folder"
      way={layout() === "narrow" ? undefined : () => <Way of={listing()?.way ?? props.way ?? []} title={title()} />}
      actions={isTop(props.place) ? undefined : () => <Pin place={props.place} name={title()} />}
    >
      <If when={listing()}>
        {(found) => (
          <Videos
            name={keyOf(props.place)}
            entries={found().entries}
            way={found().way}
            folder={{ place: found().way.at(-1)?.place ?? props.place, whole: whole(), turn }}
            waits={waits()}
            rest={
              <If when={found().more || (found().all && listing.error())}>
                <Rest error={listing.loading() ? null : listing.error()} retry={() => listing.refetch()} />
              </If>
            }
          />
        )}
      </If>
      <If when={waits()}>
        <NotYet error={listing.error()} place={props.place} retry={() => listing.refetch()} />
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
    <Middle>
      <If when={props.error} else={<Waiting />}>
        <Failed error={server()?.user ? props.error : ofGuest(props.error)} onRetry={props.retry}>
          <If when={ofServer(props.error) ? server() : null}>
            {(server) => (
              <Button icon="settings" text={t("server.edit")} onPress={() => serverAsk.set({ server: server() })} />
            )}
          </If>
        </Failed>
      </If>
    </Middle>
  );
}

/** Where others will come: that they are looked for, or why they are no longer. */
function Rest(props: { error: unknown; retry: () => void }) {
  return (
    <View class="flex-row flex-wrap items-center justify-center gap-2.5 px-4 py-6">
      <If
        when={props.error}
        else={
          <>
            <Busy />
            <Text class="text-body text-muted-foreground">{t("folder.finding")}</Text>
          </>
        }
      >
        <Icon name="triangle-alert" class="size-(--icon) tint-muted-foreground" />
        <Text class="shrink text-body text-muted-foreground">{explain(props.error)}</Text>
        <Button icon="refresh-cw" text={t("action.retry")} onPress={props.retry} />
      </If>
    </View>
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
              <Text class="line-clamp-1 text-body text-muted-foreground">
                {calledAt(crumb().place, crumb().name)}
              </Text>
            </View>
            <Icon name="chevron-right" class="size-3.5 tint-muted-foreground" />
          </>
        )}
      </Each>
      <Text
        role="header"
        accessibilityLevel={1}
        class={`line-clamp-1 shrink text-title font-bold tracking-tight ${before().length > 0 ? "pl-1.5" : ""}`}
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

/** What a folder holds: as rows, or as cards. */
export function Videos(props: {
  name: string;
  entries: Entry[];
  way?: Crumb[];
  order?: Order;
  /** One that can be shown `whole`: all the videos below it, and no folders. */
  folder?: { place: Place; whole: boolean; turn: () => void };
  /** The entries are on their way. Only what can be done with them is there. */
  waits?: boolean;
  /** Below them. */
  rest?: JSX.Element;
}) {
  const order = untracked(() => props.order) ?? FOLDERS;
  const whole = () => !!props.folder?.whole;
  /** The folder a video is in, where they come from several. */
  const where = (entry: Entry) => (whole() ? wayBelow(props.folder!.place, entry.place) : undefined);
  const search = signal("");
  const shown = computed(() => {
    const words = search().trim().toLowerCase();
    const called = (entry: Entry) => (whole() ? pathBelow(props.folder!.place, entry.place) : entry.name).toLowerCase();
    const found = words ? props.entries.filter((entry) => called(entry).includes(words)) : [...props.entries];
    const by = order.by();
    const turn = order.down() ? -1 : 1;
    // Those that came at the same time stay in the order of their names.
    if (by !== "name") found.sort((a, b) => turn * ((a[by] ?? 0) - (b[by] ?? 0)));
    else if (order.down()) found.reverse();
    return [...found.filter((entry) => entry.folder), ...found.filter((entry) => !entry.folder)];
  });
  const videos = computed(() => shown().filter((entry) => !entry.folder));
  /** The user wants cards. Folders alone are plates then, and that there is nothing is said as it is in a list. */
  const cards = () => settings.browseAs() === "grid";
  const grid = () => cards() && shown().length > 0;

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
      <Empty icon="search" title={t("folder.notFound", { search: search() })} />
    ) : (
      <Empty icon="folder-open" title={t("folder.empty")} note={t("folder.emptyNote")} />
    );

  const table = useTable();
  const Folders = () => (
    <View class="pb-5">
      <Plates
        table={table}
        each={shown().filter((entry) => entry.folder)}
        keyOf={(entry) => keyOf(entry.place)}
        plateOf={(entry) => ({
          icon: "folder",
          title: entry.name,
          entries: () => entries(entry),
          onPress: () => enter(entry),
        })}
      />
    </View>
  );

  return (
    <>
      <If when={props.entries.length > 0 || whole() || props.waits}>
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
          <If when={cards() || layout() !== "wide"}>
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
          <If when={whole() || props.waits || props.entries.some((entry) => entry.folder) ? props.folder : null}>
            {(folder) => (
              <Button
                kind="ghost"
                icon={whole() ? "folder" : "film"}
                label={whole() ? t("folder.byFolder") : t("folder.allVideos")}
                onPress={() => folder().turn()}
              />
            )}
          </If>
          <Button
            kind="ghost"
            icon={cards() ? "list" : "layout-grid"}
            label={cards() ? t("folder.asList") : t("folder.asGrid")}
            onPress={() => change("browseAs", cards() ? "list" : "grid")}
          />
          <Button
            leads
            icon="play"
            text={layout() === "narrow" ? undefined : t("action.playAll")}
            label={t("action.playAll")}
            disabled={props.waits || videos().length === 0}
            onPress={() => play(videos().map(fromEntry))}
          />
        </View>
      </If>
      <If when={!props.waits}>
        <If
          when={grid()}
          else={
            <>
              <If when={layout() === "wide" && shown().length > 0}>
                <Heads order={order} folder={whole()} />
              </If>
              <Rows
                each={shown()}
                keyOf={(entry) => keyOf(entry.place)}
                rowHeight={layout() === "wide" ? 40 : 60}
                empty={nothing()}
                footer={props.rest}
              >
                {(entry, _index, ref) => (
                  <EntryRow
                    entry={entry()}
                    where={where(entry())}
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
          <Grid
            name={props.name}
            table={table}
            header={
              <If when={shown().some((entry) => entry.folder)}>
                <Folders />
              </If>
            }
            footer={props.rest}
            each={videos()}
            keyOf={(entry) => keyOf(entry.place)}
            shotOf={(entry) => {
              const item = fromEntry(entry);
              const aside = [where(entry), bytes(entry.size)].filter(Boolean).join(" · ");
              return { ...cardOf(item, aside || undefined), entries: () => entriesOf(item), onPress: () => press(entry) };
            }}
          />
        </If>
      </If>
    </>
  );
}

const LANES = { folder: "w-1/4", seen: "w-24", length: "w-16", size: "w-20", modified: "w-24" };

/** The columns' names, which sort by them. */
function Heads(props: { order: Order; folder: boolean }) {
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
      <View class="h-8 flex-row items-center gap-3 px-2.5">
        <Head by="name" text={t("sort.name")} class="flex-1" />
        <If when={props.folder}>
          <Text class={`line-clamp-1 text-label text-muted-foreground ${LANES.folder}`}>{t("column.folder")}</Text>
        </If>
        {/* Over the lane of what was seen as well, which has no name: some languages have a long word for it. */}
        <Head text={t("column.length")} class="w-43" />
        <Head by="size" text={t("sort.size")} class={`justify-end ${LANES.size}`} />
        <Head by="modified" text={t("sort.modified")} class={`justify-end ${LANES.modified}`} />
      </View>
    </View>
  );
}

function EntryRow(props: {
  entry: Entry;
  /** The folder it is in, where there are videos of several. */
  where?: string;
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
    return [noteOf(item()), props.where, bytes(props.entry.size)].filter(Boolean).join(" · ");
  };
  return (
    <Row
      ref={props.ref}
      title={props.entry.folder ? props.entry.name : item().title}
      note={note()}
      label={narrow() ? undefined : labelOf(props.entry.folder ? props.entry.name : item().title, props.where)}
      class={narrow() && props.pictures ? "min-h-15" : ""}
      icon={props.entry.folder ? "folder" : "film"}
      lead={
        narrow() && props.pictures ? (
          <If
            when={!props.entry.folder}
            else={
              <View class="aspect-video w-20 items-center justify-center rounded-thumb border border-line bg-card">
                <Icon name="folder" class="tint-muted-foreground" />
              </View>
            }
          >
            <Thumb
              still={stillOf(props.entry)}
              title={item().title}
              seen={seen()}
              shared={keyOf(props.entry.place)}
              class="w-20"
            />
          </If>
        ) : undefined
      }
      entries={props.entries}
      onPress={props.onPress}
    >
      <If when={!narrow() && props.where !== undefined}>
        <Text class={`line-clamp-1 shrink-0 text-label text-muted-foreground ${LANES.folder}`}>{props.where}</Text>
      </If>
      <If when={!narrow() && !props.entry.folder}>
        <View class={`${LANES.seen} flex-row items-center justify-end`}>
          <If when={props.entry.media?.finished}>
            <Icon name="check" class="size-3.5 tint-mark" />
          </If>
          <If when={props.entry.media?.finished ? null : seen()}>
            {(part) => <Seen onPage part={part()} class="w-16" />}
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
