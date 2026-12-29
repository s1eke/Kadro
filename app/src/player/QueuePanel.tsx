// What plays, and what comes after it: a strip of film that hangs down the
// side of the picture.
import { effect, List, type ListRef, reduceMotion, Text, untracked, View, type ViewRef } from "nsh";
import { t } from "nsh/i18n";
import { entriesOf, noteOf } from "../store/actions";
import { keyOf, markOf, seenOf, stillOf } from "../store/library";
import { RING } from "../ui/button";
import { Corners, Holes, Seen, Still } from "../ui/film";
import { ContextMenu } from "../ui/menu";
import { at, type Item, jump, queue, takeOut } from "./queue";

const ROW = 72;

export function QueueStrip() {
  let list: ListRef | undefined;
  effect(() => {
    const index = at();
    untracked(() => list?.scrollToIndex({ index, viewPosition: 0.4, animated: !reduceMotion() }));
  });
  return (
    <List
      ref={(node) => (list = node)}
      class="flex-1"
      each={queue()}
      keyExtractor={(item, index) => `${index}:${keyOf(item.place)}`}
      estimatedItemSize={ROW}
      initialScrollIndex={Math.max(0, at() - 1)}
    >
      {(item, index) => <Piece item={item()} index={index()} />}
    </List>
  );
}

function Piece(props: { item: Item; index: number }) {
  const on = () => props.index === at();
  const still = () => stillOf(props.item.place, props.item.media);
  let piece: ViewRef | undefined;
  return (
    <ContextMenu
      entries={() =>
        entriesOf(props.item, [
          !on() && { label: t("player.takeOut"), icon: "x", run: () => takeOut(props.index) },
        ])
      }
      of={() => piece}
    >
      <View
        ref={(view) => (piece = view)}
        role="button"
        accessibilityLabel={props.item.title}
        accessibilityState={{ selected: on() }}
        class={`group flex-row items-center gap-3 px-3 ${RING}`}
        style={{ height: ROW }}
        onPress={() => jump(props.index)}
      >
        <View class="h-full flex-row items-center gap-[5px] bg-film px-[5px]">
          <Holes vertical count={4} class="h-full" />
          <View class="h-[63px] w-28">
            <Still src={still()} mark={markOf(props.item.title)} loading={still() === undefined} class="flex-1" />
            <If when={seenOf(props.item.media)}>
              {(part) => (
                <View class="absolute inset-x-0 bottom-0 overflow-hidden rounded-b-frame">
                  <Seen part={part()} />
                </View>
              )}
            </If>
            <Corners shown={on()} />
          </View>
          <Holes vertical count={4} class="h-full" />
        </View>
        <View class="min-w-0 flex-1 gap-0.5">
          <Text class={`line-clamp-2 text-body text-foreground ${on() ? "font-semibold" : ""}`}>{props.item.title}</Text>
          <If when={noteOf(props.item)}>
            {(note) => <Text class="line-clamp-1 text-label text-muted-foreground">{note()}</Text>}
          </If>
        </View>
      </View>
    </ContextMenu>
  );
}
