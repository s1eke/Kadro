// What plays, and what comes after it: as a list, and the panel that it floats in beside the film.
import {
  computed,
  createAnimatedValue,
  effect,
  List,
  type ListRef,
  signal,
  Text,
  untracked,
  View,
  type ViewRef,
  windowSize,
} from "nsh";
import { t } from "nsh/i18n";
import { entriesOf, noteOf } from "../store/actions";
import { roughly } from "../store/format";
import { seenOf, stillOf } from "../store/library";
import { Bars } from "../ui/bars";
import { Button, RING } from "../ui/button";
import { ASIDE, Ends } from "../ui/ends";
import { ContextMenu, GLASS, SURFACE } from "../ui/menu";
import { fromSide, moves, rearrange, TINT } from "../ui/motion";
import { Movable } from "../ui/movable";
import { FADED } from "../ui/page";
import { Thumb } from "../ui/row";
import type { PlayerParts } from "./Controls";
import { bottom, kept, TOP } from "./edges";
import { asKept, at, type Item, jump, move, queue, takeOut, turn } from "./queue";
import type { Session } from "./session";

/** A row, with what keeps it apart from the next. */
const ROW = 74;
/** The title, and what is left free at the lower end. */
const [HEAD, FOOT] = [52, 8];
/** The edge around all of it. */
const EDGES = 2;
/** From the title, the controls and the side of the window. */
const AWAY = 12;

/** The queue at the side of the film: as high as its rows, and no higher than there is room between title and controls. */
export function QueuePanel(props: PlayerParts) {
  const { session, stage } = props;
  const open = () => stage.panel() === "queue";
  // Made when it is first asked for, and kept from then on.
  const made = computed<boolean>((before) => before || open());
  const top = () => TOP + kept().top + AWAY;
  const room = () => windowSize().height - top() - bottom() - kept().bottom - AWAY;
  return (
    <View
      class={`absolute w-80 max-w-full overflow-hidden ${SURFACE} ${GLASS} ${fromSide(open())}`}
      style={{
        top: top(),
        right: Math.max(16, kept().right),
        height: Math.min(room(), HEAD + queue().length * ROW + FOOT + EDGES),
      }}
      accessibilityElementsHidden={!open()}
      // Closed, its rows are still there: the Tab key is not to stop at what nobody sees.
      accessibilityState={{ disabled: !open() }}
    >
      <View class="flex-row items-center gap-2 pl-4 pr-2.5" style={{ height: HEAD }}>
        <Text class="flex-1 text-heading font-semibold text-foreground">{t("command.queue")}</Text>
        <Button kind="ghost" size="sm" icon="x" label={t("action.close")} onPress={() => stage.panel.set(null)} />
      </View>
      <If when={made()}>
        <QueueStrip session={session} shown={open()} />
      </If>
    </View>
  );
}

/** The rows. What plays is in view when they come, and when another one begins. */
export function QueueStrip(props: { session: Session; shown: boolean }) {
  let list: ListRef | undefined;
  effect(() => {
    turn();
    untracked(() => list?.scrollToIndex({ index: at(), viewPosition: 0.4, animated: moves() }));
  });
  const scrolled = createAnimatedValue(0);
  const height = signal(0);
  return (
    <View class="min-h-0 flex-1" onLayout={({ bounds }) => height.set(bounds.size.height)}>
      <List
        ref={(node) => (list = node)}
        class="flex-1"
        contentStyle={{ paddingBottom: FOOT }}
        scrollValue={scrolled}
        fadingEdgeLength={ASIDE ? 0 : FADED}
        each={queue()}
        estimatedItemSize={ROW}
        initialScrollIndex={Math.max(0, at() - 1)}
      >
        {(item, index) => (
          <Movable of="queue" index={index()} onMove={move}>
            <Piece {...props} item={item()} index={index()} />
          </Movable>
        )}
      </List>
      <If when={ASIDE && height() > 0}>
        <Ends scrolled={scrolled} far={queue().length * ROW + FOOT - height()} />
      </If>
    </View>
  );
}

function Piece(props: { session: Session; shown: boolean; item: Item; index: number }) {
  const { session } = props;
  const on = () => props.index === at();
  /** Of the one that plays, what is left from here on. */
  const note = () => {
    const left = on() ? session.duration() - session.time() : 0;
    return left > 0 ? t("seen.left", { span: roughly(left) }) : noteOf(props.item);
  };
  let piece: ViewRef | undefined;
  return (
    <ContextMenu
      entries={() =>
        entriesOf(props.item, [
          props.index > 0 && { label: t("playlist.up"), icon: "arrow-up", run: () => pull(props.index, -1) },
          props.index < queue().length - 1 && { label: t("playlist.down"), icon: "arrow-down", run: () => pull(props.index, 1) },
          !on() && {
            label: t("player.takeOut"),
            icon: "x",
            run: () => {
              rearrange();
              takeOut(props.index);
            },
          },
        ])
      }
      of={() => piece}
    >
      <View class="px-2 py-0.5" style={{ height: ROW }}>
        <View
          ref={(view) => (piece = view)}
          role="button"
          accessibilityLabel={props.item.title}
          accessibilityState={{ selected: on() }}
          class={`flex-1 flex-row items-center gap-3 rounded-control px-2 hover:bg-hover active:bg-press selected:bg-accent ${TINT} ${RING}`}
          onPress={() => jump(props.index)}
        >
          <View>
            <Thumb
              still={stillOf(on() ? asKept(props.item) : props.item)}
              title={props.item.title}
              seen={on() ? null : seenOf(props.item.media)}
              class="w-24"
            />
            <If when={on()}>
              <View class="pointer-events-none absolute inset-0 items-center justify-center rounded-thumb bg-black/50">
                <Bars dance={props.shown && session.running()} />
              </View>
            </If>
          </View>
          <View class="min-w-0 flex-1 gap-0.5">
            <Text class={`line-clamp-2 text-body text-foreground ${on() ? "font-semibold" : ""}`}>{props.item.title}</Text>
            <If when={note()}>
              {(note) => <Text class="line-clamp-1 text-label text-muted-foreground">{note()}</Text>}
            </If>
          </View>
        </View>
      </View>
    </ContextMenu>
  );
}

function pull(from: number, by: number) {
  rearrange();
  move(from, from + by);
}
