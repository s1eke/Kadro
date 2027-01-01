// What plays, and what comes after it.
import { effect, List, type ListRef, reduceMotion, Text, untracked, View, type ViewRef } from "nsh";
import { t } from "nsh/i18n";
import { entriesOf, noteOf } from "../store/actions";
import { keyOf, seenOf, stillOf } from "../store/library";
import { RING } from "../ui/button";
import { ContextMenu } from "../ui/menu";
import { TINT } from "../ui/motion";
import { Thumb } from "../ui/row";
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
        class={`group mx-2 flex-row items-center gap-3 rounded-control px-2 hover:bg-hover active:bg-press selected:bg-accent ${TINT} ${RING}`}
        style={{ height: ROW }}
        onPress={() => jump(props.index)}
      >
        <Thumb
          still={stillOf(props.item)}
          title={props.item.title}
          seen={seenOf(props.item.media)}
          class="w-24"
        />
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
