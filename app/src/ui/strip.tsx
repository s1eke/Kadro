// Cards side by side: one row of them to pull, and a grid, and plates. All keep to the same columns, so that cards stand
// above cards.
import {
  computed,
  effect,
  type JSX,
  List,
  type ListRef,
  Scroll,
  type ScrollProps,
  type ScrollRef,
  signal,
  untracked,
  View,
  type ViewRef,
} from "nsh";
import { layout, touch } from "../nav";
import { Button } from "./button";
import { Card, type CardProps, LargeCard, largeHeight, pictureHeight } from "./card";
import { FOUND } from "./field";
import { ContextMenu, type Entry } from "./menu";
import { moves, ON_FRAMING, RISE, useComing, WITH_POINTER } from "./motion";
import { inset, Scrolls } from "./page";
import { Plate, type PlateProps } from "./plate";
import type { Film, Table } from "./table";
import { Viewfinder } from "./viewfinder";

export interface Shot extends CardProps {
  entries?: () => Entry[];
}

/** What lies there, and how one of it looks. That is asked for what is in view only: pictures cost. */
interface Shots<T> {
  /** Of the list. It comes up once under it, and is just there from then on. */
  name: string;
  each: readonly T[];
  keyOf: (item: T) => string;
  shotOf: (item: T, index: number) => Shot;
}

/** As wide as a card looks best. It is between 200 and 260, as the columns have it. */
const BEST = 228;
/** Room for a viewfinder above the pictures. */
const ABOVE = 8;

/** The columns on a page that is `whole` wide, its edges included. A phone that stands upright has two. */
function gridOf(whole: number) {
  const narrow = layout() === "narrow";
  const gap = narrow ? 12 : 16;
  const within = Math.max(0, whole - 2 * inset()) + gap;
  const columns = narrow ? 2 : Math.max(1, Math.round(within / (BEST + gap)));
  const pitch = within / columns;
  return { gap, columns, pitch, width: pitch - gap };
}

/** How much room a large card leaves for the edge of another. */
const EDGE = 32;

/** Large cards, one at a time. With as much between them as at the page's edge, the one before is just out of sight. */
function largeOf(whole: number, count: number) {
  const gap = inset();
  const width = Math.max(0, whole - 2 * gap - (count > 1 ? EDGE : 0));
  return { gap, columns: 1, pitch: width + gap, width };
}

/** A card with its menu, at its place among the others. */
function Place<T>(props: {
  item: T;
  index: number;
  shotOf: Shots<T>["shotOf"];
  width: number;
  large?: boolean;
  film: Film;
  coming: ReturnType<typeof useComing>;
  onFocus?: () => void;
  onRest?: () => void;
}) {
  const shot = computed(() => props.shotOf(props.item, props.index));
  /** The first of the large ones is what its page begins with. */
  const leads = untracked(() => !!props.large && props.index === 0);
  const rising = leads ? undefined : untracked(() => props.coming(props.index));
  let card: ViewRef | undefined;
  props.film.lay(() => card, () => props.index);
  const Kind = untracked(() => props.large) ? LargeCard : Card;
  return (
    <View style={rising}>
      <ContextMenu entries={() => shot().entries?.() ?? []} disabled={!shot().entries} of={() => card}>
        <Kind
          {...shot()}
          width={props.width}
          unframed={!!props.onRest && !props.large}
          leads={leads}
          ref={(view) => (card = view)}
          onFocus={() => props.onFocus?.()}
          onRest={() => props.onRest?.()}
        />
      </ContextMenu>
    </View>
  );
}

/**
 * One row, to pull sideways, with one viewfinder that slides to the card that was looked at last. With `large` cards it
 * stops at each of them, and the one it stops at is the one that is looked at.
 */
export function Strip<T>(
  props: Shots<T> & {
    table: Table;
    large?: boolean;
    /** The key of the one that was looked at last. The first is it until then. */
    chosen: string | null;
    /** The pointer rests on a card, the keyboard came to it, or the row stands at it. */
    onRest: (item: T) => void;
  },
) {
  const large = untracked(() => props.large);
  const width = signal(0);
  const offset = signal(0);
  const grid = computed(() => (large ? largeOf(width(), props.each.length) : gridOf(width())));
  const height = () => (large ? largeHeight : pictureHeight)(grid().width);
  const at = () => Math.max(0, props.each.findIndex((item) => props.keyOf(item) === props.chosen));
  const coming = useComing(untracked(() => props.name));
  const film = untracked(() => props.table)(() => props.each.length);
  let scroll: ScrollRef | undefined;
  /** What was watched last comes first. It is to be seen there. */
  const head = computed(() => props.each[0] && props.keyOf(props.each[0]));
  effect(() => {
    head();
    untracked(() => scroll?.scrollTo({ x: 0, animated: false }));
  });

  const end = () => props.each.length * grid().pitch - grid().gap + 2 * inset() - width();
  /** The last of the large cards stands at the right, with the edge of the one before it at the left. */
  const ending = () => (large ? Math.max(0, EDGE - (end() - offset())) : 0);
  const before = computed(() => offset() > 4);
  const after = computed(() => offset() < end() - 4);
  const pullTo = (x: number) => scroll?.scrollTo({ x: Math.min(end(), Math.max(0, x)), animated: moves() });
  const pull = (by: 1 | -1) => {
    const { pitch, columns } = grid();
    pullTo((Math.round(offset() / pitch) + by * columns) * pitch);
  };
  /** Has the whole of a card in view. NSH would do so too, but stops beside the columns. */
  const show = (index: number) => {
    const { pitch, columns } = grid();
    const x = Math.min(index * pitch, Math.max((index - columns + 1) * pitch, offset()));
    if (x !== offset()) pullTo(x);
  };
  /** It comes up with the first card. */
  const Finder = () => {
    const rising = coming(0);
    return (
      <View
        class={`pointer-events-none absolute ${ON_FRAMING}`}
        // In parts of its own width: while the window changes its size, it stays on its card.
        style={{ left: inset(), top: ABOVE, width: grid().pitch, translate: [`${at() * 100}%`, 0] }}
      >
        <View style={rising}>
          <View style={{ width: grid().width, height: height() }}>
            <Viewfinder shown />
          </View>
        </View>
      </View>
    );
  };
  /** Over the picture at an end of the row, while the pointer is on the row and there is more. Fingers pull the row itself. */
  const Arrow = (arrow: { by: 1 | -1; shown: boolean }) => (
    <View
      class={`absolute scale-90 justify-center opacity-0 ${WITH_POINTER} ${arrow.shown ? "group-hover/row:scale-100 group-hover/row:opacity-100" : "pointer-events-none"}`}
      style={{
        top: ABOVE,
        // On a large card the lower part is for its words.
        height: height() * (large ? 0.7 : 1),
        ...(arrow.by < 0 ? { left: inset() + 10 + ending() } : { right: inset() + 10 + (large ? EDGE : 0) }),
      }}
    >
      <Button aside kind="shade" icon={arrow.by < 0 ? "chevron-left" : "chevron-right"} onPress={() => pull(arrow.by)} />
    </View>
  );

  return (
    // What is not in the row it cuts off: cards that rise start a little below it.
    <View class="group/row" style={{ marginBottom: -RISE }} onLayout={({ bounds }) => width.set(bounds.size.width)}>
      <If when={width() > 0}>
        <Scroll
          {...film.keys}
          horizontal
          scrollbar={false}
          class="grow-0"
          contentClass="flex-row"
          contentStyle={{ gap: grid().gap, paddingHorizontal: inset(), paddingTop: ABOVE, paddingBottom: RISE }}
          ref={(node) => (scroll = node)}
          snapToInterval={large ? grid().pitch : 0}
          disableIntervalMomentum={large}
          onScroll={({ offset: { x } }) => {
            offset.set(x);
            const item = large ? props.each[Math.round(x / grid().pitch)] : undefined;
            if (item && props.keyOf(item) !== props.chosen) props.onRest(item);
          }}
        >
          <Each of={props.each} key={(item) => props.keyOf(item)}>
            {(item, index) => (
              <Place
                item={item()}
                index={index()}
                shotOf={props.shotOf}
                width={grid().width}
                large={large}
                film={film}
                coming={coming}
                onFocus={() => show(index())}
                onRest={() => props.onRest(item())}
              />
            )}
          </Each>
          <If when={!large}>
            <Finder />
          </If>
        </Scroll>
        <If when={!touch}>
          <Arrow by={-1} shown={before()} />
          <Arrow by={1} shown={after()} />
        </If>
      </If>
    </View>
  );
}

/** Folders and the like in rows, each as wide as a card. */
export function Plates<T>(props: {
  table: Table;
  each: readonly T[];
  keyOf: (item: T) => string;
  plateOf: (item: T) => PlateProps;
  /** One below the other, each as wide as the page: there is more to read on them. */
  single?: boolean;
}) {
  const width = signal(0);
  const grid = computed(() => gridOf(width()));
  const film = untracked(() => props.table)(() => props.each.length, {
    across: () => (props.single ? 1 : grid().columns),
  });
  return (
    <View
      {...film.keys}
      class="flex-row flex-wrap"
      style={{ columnGap: grid().gap, rowGap: 12, paddingHorizontal: inset() }}
      onLayout={({ bounds }) => width.set(bounds.size.width)}
    >
      <If when={width() > 0}>
        <Each of={props.each} key={(item) => props.keyOf(item)}>
          {(item, index) => {
            let plate: ViewRef | undefined;
            film.lay(() => plate, index);
            return (
              <View style={{ width: props.single ? "100%" : grid().width }}>
                <Plate {...props.plateOf(item())} ref={(view) => (plate = view)} />
              </View>
            );
          }}
        </Each>
      </If>
    </View>
  );
}

/** Rows of cards, one below the other. */
export function Grid<T>(
  props: Shots<T> & {
    table: Table;
    /** How many cards of another list come up before these. */
    after?: number;
    /** It lies in a page that scrolls. */
    inPage?: boolean;
    header?: JSX.Element;
    empty?: JSX.Element;
    footer?: JSX.Element;
  },
) {
  const width = signal(0);
  const grid = computed(() => gridOf(width()));
  const rows = () => {
    if (width() === 0) return [];
    const { columns } = grid();
    const rows: { start: number; items: readonly T[] }[] = [];
    for (let start = 0; start < props.each.length; start += columns) {
      rows.push({ start, items: props.each.slice(start, start + columns) });
    }
    return rows;
  };
  const coming = untracked(() => useComing(props.name, props.after));
  let list: ListRef | undefined;
  const film = untracked(() => props.table)(() => props.each.length, {
    across: () => grid().columns,
    // At once, as in `Rows`.
    show: (index) =>
      list?.scrollToIndex({ index: Math.floor(index / grid().columns), viewPosition: 0.5, animated: false }),
  });
  const Lines = (by: Omit<ScrollProps, "ref" | "children">) => (
    <List
      {...film.keys}
      {...by}
      ref={(node) => (list = node)}
      viewport={props.inPage ? "parent" : "own"}
      each={rows()}
      keyExtractor={(row) => props.keyOf(row.items[0]!)}
      estimatedItemSize={pictureHeight(BEST) + 70}
      header={props.header}
      empty={props.empty}
      footer={props.footer}
      onLayout={({ bounds }) => width.set(bounds.size.width)}
      contentStyle={{ paddingTop: ABOVE }}
    >
      {(row) => (
        <View class="flex-row pb-6" style={{ gap: grid().gap, paddingHorizontal: inset() }}>
          <Each of={row().items} key={(item) => props.keyOf(item)}>
            {(item, index) => (
              <Place
                item={item()}
                index={row().start + index()}
                shotOf={props.shotOf}
                width={grid().width}
                film={film}
                coming={coming}
              />
            )}
          </Each>
        </View>
      )}
    </List>
  );
  if (untracked(() => props.inPage)) return <Lines />;
  return <Scrolls>{(by) => <Lines {...FOUND} {...by()} />}</Scrolls>;
}
