import {
  computed,
  createAnimatedValue,
  effect,
  inputModality,
  platform,
  Scroll,
  type ScrollRef,
  signal,
  untracked,
  View,
} from "nsh";
import { t } from "nsh/i18n";
import { layout, nav, openTab, touch } from "../nav";
import { current, fromEntry, fromMedia, type Item, origin, play, playAmong, playerShown } from "../player/queue";
import { cardOf, entriesOf } from "../store/actions";
import { addressAsk, serverAsk } from "../store/asks";
import { arrivals, keyOf, unfinished } from "../store/library";
import { addFolder, openFiles } from "../store/open";
import { Button } from "../ui/button";
import { homing } from "../ui/flight";
import { Hero } from "../ui/hero";
import { useLight } from "../ui/light";
import { moves } from "../ui/motion";
import { Heading, INSET, Middle, Page, scrolls } from "../ui/page";
import { Empty, Failed, Waiting } from "../ui/state";
import { Grid, type Shot, Strip } from "../ui/strip";
import { useTable } from "../ui/table";

/** The groups of pictures here. A film may be in each of them, and flies out of the one that it was pressed in. */
const GROUPS = ["hero", "row", "grid"] as const;
type Group = (typeof GROUPS)[number];

const idOf = ({ place }: Item) => keyOf(place);

const shotOf = (item: Item, origin: Group, onPress: () => void): Shot => ({
  ...cardOf(item),
  group: origin,
  entries: () => entriesOf(item, [], origin),
  onPress,
});

/** What there is to watch: what was begun, one of it large, and what is new. */
export function LibraryPage() {
  const calm = useCalm();
  const begun = calm(() => (unfinished() ?? []).map(fromMedia));
  const fresh = calm(() => (arrivals() ?? []).map(fromEntry));
  const narrow = () => layout() === "narrow";
  const some = () => begun().length > 0;

  /**
   * The one of those begun that was looked at last. Once another is watched it is that one, which comes first then, and
   * a row that turns into the other kind begins with the first as well.
   */
  const chosen = signal<string | null>(null);
  const last = computed(() => begun()[0] && idOf(begun()[0]!));
  effect(() => {
    last();
    narrow();
    queueMicrotask(() => chosen.set(null));
  });

  /** The large one: of those that were begun, else the newest there is. */
  const first = computed(() => begun().find((item) => idOf(item) === chosen()) ?? begun()[0] ?? fresh()[0]);
  /** On a phone the large one is a row of its own. Elsewhere one that was begun alone needs no row. */
  const row = () => {
    if (narrow()) return some() ? begun() : fresh().slice(0, 1);
    return begun().length > 1 ? begun() : [];
  };
  const grid = () => (some() ? fresh() : fresh().slice(1));
  useWayBack((group, id) => {
    const there = group === "hero" ? (narrow() || !first() ? [] : [first()!]) : group === "row" ? row() : grid();
    return there.some((item) => idOf(item) === id);
  });

  /** Goes on with one that was begun, or begins with the newest and goes on to those before it. */
  const start = (item: Item, origin: Group, from?: number) =>
    some() ? void playAmong(item, { from, origin }) : play(fresh(), fresh().indexOf(item), { origin });

  let page: ScrollRef | undefined;
  const toTop = () => page?.scrollTo({ y: 0, animated: moves() });
  const table = useTable(toTop);
  /** How high the large picture is with the row under it, and how high the page that they are on. */
  const [head, room] = [signal(0), signal(0)];
  /**
   * The keyboard came to one of the two. By itself the page would show just the button or the card that it is on, and
   * not what that is about. A picture on its way here knows where it lands: until then the page stays as it is.
   */
  const reached = () => inputModality() === "keyboard" && !homing() && toTop();
  const scrolled = createAnimatedValue(0);
  useLight(() => (first() ? cardOf(first()!).still : null), scrolled);

  const Row = (props: { large?: boolean }) => (
    <Strip
      name="library/row"
      table={table}
      large={props.large}
      chosen={chosen()}
      onRest={(item) => chosen.set(idOf(item))}
      each={row()}
      keyOf={idOf}
      shotOf={(item) => shotOf(item, "row", () => start(item, "row"))}
    />
  );
  const Large = () => (
    <View class={INSET} onFocusIn={reached}>
      <Hero
        table={table}
        film={{ ...cardOf(first()!), key: idOf(first()!), group: "hero" }}
        head={some() ? t("library.begun") : t("library.fresh")}
        action={some() ? t("action.resume") : t("action.play")}
        entries={() => entriesOf(first()!, [], "hero")}
        onPlay={() => start(first()!, "hero")}
        onRestart={some() ? () => start(first()!, "hero", 0) : undefined}
      />
    </View>
  );

  /** What was begun is there at once. Of a slow drive it takes longer to know what is new. */
  const waits = () => unfinished.loading() || (arrivals.loading() && fresh().length === 0);
  const Failure = () => <Failed error={arrivals.error()} onRetry={() => arrivals.refetch()} />;
  return (
    <Page
      title={t("nav.library")}
      testID="library"
      actions={() => (
        <If when={narrow()}>
          <Button
            leads
            kind={touch ? "secondary" : "ghost"}
            icon="history"
            label={t("nav.history")}
            onPress={() => nav.push({ name: "history" })}
          />
        </If>
      )}
    >
      <If
        when={!!first() && (some() || !unfinished.loading())}
        else={
          <Middle>
            <If when={!waits()} else={<Waiting />}>
              <If when={!arrivals.error()} else={<Failure />}>
                <Nothing />
              </If>
            </If>
          </Middle>
        }
      >
        <Scroll
          {...scrolls()}
          ref={(node) => (page = node)}
          onLayout={({ bounds }) => room.set(bounds.size.height)}
          scrollValue={scrolled}
          class="flex-1"
          contentClass="grow pb-8 pt-2"
        >
          <If
            when={narrow()}
            else={
              <View onLayout={({ bounds }) => head.set(bounds.size.height)}>
                <Large />
                <View class="h-3.5" />
                <If when={row().length > 0}>
                  <View onFocusIn={() => head() <= room() && reached()}>
                    <Row />
                  </View>
                </If>
              </View>
            }
          >
            {/* A large picture tells by itself what it is the head of. */}
            <If when={!some()}>
              <Heading>{t("library.fresh")}</Heading>
            </If>
            <Row large />
          </If>
          <If when={grid().length > 0}>
            <If when={some()}>
              <Heading class="pb-1 pt-7">{t("library.fresh")}</Heading>
            </If>
            <Grid
              name="library/grid"
              table={table}
              after={narrow() ? 1 : Math.min(4, row().length)}
              inPage
              each={grid()}
              keyOf={idOf}
              shotOf={(item) => shotOf(item, "grid", () => play(fresh(), fresh().indexOf(item), { origin: "grid" }))}
            />
          </If>
          <If when={arrivals.error()}>
            <Failure />
          </If>
          <If when={arrivals.loading() && fresh().length === 0}>
            <Waiting />
          </If>
        </Scroll>
      </If>
    </Page>
  );
}

/** How long a film is on its way from here into the player, with some to spare, in milliseconds. */
const FLIGHT = 500;

/**
 * Has what is on a page stay as it is while a film flies out of it. The history knows of the film by then, and would put
 * what it was pressed in to another place, where all can still see it.
 */
function useCalm() {
  const flying = signal(false);
  effect(() => {
    if (!playerShown()) return;
    queueMicrotask(() => flying.set(true));
    const timer = setTimeout(() => flying.set(false), FLIGHT);
    return () => {
      clearTimeout(timer);
      queueMicrotask(() => flying.set(false));
    };
  });
  return <T extends object>(now: () => T) => computed<T>((before?: T) => (flying() && before ? before : now()));
}

/** The film that is on may be another one by now, or be in that group no longer: it flies back into one that has it. */
function useWayBack(has: (group: Group, id: string) => boolean) {
  effect(() => {
    const film = playerShown() ? current() : null;
    const from = untracked(origin);
    if (!film || !GROUPS.includes(from as Group) || has(from as Group, idOf(film))) return;
    const other = GROUPS.find((group) => has(group, idOf(film)));
    if (other) queueMicrotask(() => origin.set(other));
  });
}

function Nothing() {
  return (
    <Empty icon="clapperboard" title={t("library.empty")} note={touch ? t("library.emptyTouch") : t("library.emptyNote")}>
      <If when={platform.os === "android"}>
        <Button
          kind="primary"
          icon="smartphone"
          text={t("nav.deviceVideos")}
          onPress={() => {
            openTab("files");
            nav.push({ name: "device" });
          }}
        />
      </If>
      <If when={!touch}>
        <Button kind="primary" icon="film" text={t("open.file")} onPress={() => void openFiles()} />
        <Button icon="folder-plus" text={t("open.folder")} onPress={() => void addFolder()} />
      </If>
      <Button icon="link" text={t("open.address")} onPress={() => addressAsk.set({})} />
      <Button icon="server" text={t("server.add")} onPress={() => serverAsk.set({})} />
    </Empty>
  );
}
