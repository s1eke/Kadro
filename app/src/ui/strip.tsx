// Films of many frames: a strip to pull through, and a proof sheet.
import {
  computed,
  type JSX,
  List,
  type ListRef,
  reduceMotion,
  Scroll,
  type ScrollRef,
  signal,
  untracked,
  View,
  type ViewRef,
} from "nsh";
import { t } from "nsh/i18n";
import { touch } from "../nav";
import { inset } from "./page";
import { Button } from "./button";
import { FOUND } from "./field";
import { Blank, Frame, type FrameProps } from "./film";
import { ContextMenu, type Entry } from "./menu";
import type { Film, Table } from "./table";

export interface Shot extends FrameProps {
  entries?: () => Entry[];
}

/** What lies on the film, and how one of it looks. That is asked for what is in view only: pictures cost. */
interface Shots<T> {
  each: readonly T[];
  keyOf: (item: T) => string;
  shotOf: (item: T, index: number) => Shot;
}

/** From one picture to the next on a strip, and how high its film is. */
const PITCH = 252;
const filmHeight = (pitch: number) => Math.round(((pitch - 12) * 9) / 16) + 50;

function ShotFrame<T>(props: { item: T; index: number; shotOf: Shots<T>["shotOf"]; pitch: number; film: Film }) {
  const shot = computed(() => props.shotOf(props.item, props.index));
  let frame: ViewRef | undefined;
  props.film.lay(() => frame, () => props.index);
  return (
    <ContextMenu entries={() => shot().entries?.() ?? []} of={() => frame}>
      <Frame {...shot()} width={props.pitch} ref={(view) => (frame = view)} />
    </ContextMenu>
  );
}

/** One strip, to pull sideways, and the buttons that pull it. */
export function useStrip(table: Table) {
  let scroll: ScrollRef | undefined;
  let width = 0;
  let at = 0;
  const more = signal({ before: false, after: false });
  let content = 0;
  const look = () => more.set({ before: at > 4, after: at + width < content - 4 });
  const pull = (by: number) => {
    const page = Math.max(PITCH, Math.floor(width / PITCH - 0.4) * PITCH);
    scroll?.scrollTo({ x: Math.max(0, at + by * page), animated: !reduceMotion() });
  };

  // Fingers pull the film itself.
  const Buttons = () => (
    <If when={!touch && (more().before || more().after)}>
      <View class="flex-row gap-1">
        <Button
          kind="ghost"
          icon="chevron-left"
          label={t("strip.back")}
          disabled={!more().before}
          onPress={() => pull(-1)}
        />
        <Button
          kind="ghost"
          icon="chevron-right"
          label={t("strip.forward")}
          disabled={!more().after}
          onPress={() => pull(1)}
        />
      </View>
    </If>
  );

  const Strip = <T,>(props: Shots<T>) => {
    const film = table(() => props.each.length);
    return (
      <Scroll
        {...film.keys}
        horizontal
        scrollbar={false}
        class="grow-0"
        contentClass="min-w-full flex-row items-start"
        ref={(node) => (scroll = node)}
        onLayout={({ bounds }) => {
          width = bounds.size.width;
          look();
        }}
        onScroll={(event) => {
          at = event.offset.x;
          content = event.contentSize.width;
          look();
        }}
      >
        <Blank from="end" style={{ width: inset() - 6, height: filmHeight(PITCH) }} />
        <Each of={props.each} key={(item) => props.keyOf(item)}>
          {(item, index) => <ShotFrame item={item()} index={index()} shotOf={props.shotOf} pitch={PITCH} film={film} />}
        </Each>
        <View
          class="flex-1"
          style={{ minWidth: inset() - 6 }}
          onLayout={({ bounds }) => {
            content = bounds.origin.x + bounds.size.width;
            look();
          }}
        >
          <Blank style={{ height: filmHeight(PITCH) }} />
        </View>
      </Scroll>
    );
  };

  return { Strip, Buttons };
}

/** Films laid under one another, as on a photographer's proof sheet. */
export function Proof<T>(
  props: Shots<T> & {
    table: Table;
    /** It lies in a page that scrolls. */
    inPage?: boolean;
    header?: JSX.Element;
    empty?: JSX.Element;
  },
) {
  const width = signal(0);
  const columns = () => Math.max(1, Math.round((width() - inset() * 2 + 12) / (width() < 640 ? 190 : PITCH)));
  const pitch = () => Math.floor((width() - inset() * 2 + 12) / columns());
  const rows = () => {
    if (width() === 0) return [];
    const across = columns();
    const rows: { start: number; items: readonly T[] }[] = [];
    for (let start = 0; start < props.each.length; start += across) {
      rows.push({ start, items: props.each.slice(start, start + across) });
    }
    return rows;
  };
  let list: ListRef | undefined;
  const film = untracked(() => props.table)(() => props.each.length, {
    across: columns,
    show: (index) => list?.scrollToIndex({ index: Math.floor(index / columns()), viewPosition: 0.5 }),
  });
  return (
    <List
      {...film.keys}
      {...(props.inPage ? {} : FOUND)}
      ref={(node) => (list = node)}
      class={props.inPage ? "" : "flex-1"}
      viewport={props.inPage ? "parent" : "own"}
      each={rows()}
      keyExtractor={(row) => props.keyOf(row.items[0]!)}
      estimatedItemSize={filmHeight(PITCH) + 72}
      header={props.header}
      empty={props.empty}
      onLayout={({ bounds }) => width.set(bounds.size.width)}
      contentStyle={{ paddingBottom: 24 }}
    >
      {(row) => (
        <View class="flex-row items-start pb-6">
          <Blank from="end" style={{ width: inset() - 6, height: filmHeight(pitch()) }} />
          <Each of={row().items} key={(item) => props.keyOf(item)}>
            {(item, index) => (
              <ShotFrame
                item={item()}
                index={row().start + index()}
                shotOf={props.shotOf}
                pitch={pitch()}
                film={film}
              />
            )}
          </Each>
          <Blank class="flex-1" style={{ height: filmHeight(pitch()) }} />
        </View>
      )}
    </List>
  );
}
