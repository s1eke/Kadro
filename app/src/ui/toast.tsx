import { cleanup, computed, effect, Overlay, safeArea, signal, Text, untracked, View, type ViewRef, windowSize } from "nsh";
import { Toast, type ToastEntry, ToastManager, ToastStack } from "nsh/base";
import { layout } from "../nav";
import { playerShown } from "../player/queue";
import { Button } from "./button";
import { Icon, type IconName } from "./icon";
import { SURFACE } from "./menu";
import { FADE, fromEdge, MS, SETTLE, TINT, useStay } from "./motion";
import { BAR } from "./page";

interface Notice {
  text: string;
  icon?: IconName;
  bad?: boolean;
  /** What can be done about it. */
  action?: { text: string; run: () => void };
  /** When it goes, unless the pointer is on it. */
  until: number;
}

const manager = new ToastManager();
const shown = signal<ToastEntry[]>([]);
const notices = new Map<string, Notice>();
let next = 0;

function sync() {
  shown.set(manager.visible(3));
  const here = new Set(manager.entries().map((entry) => entry.id));
  for (const id of notices.keys()) if (!here.has(id)) notices.delete(id);
}

/** Says something for a while, at the lower edge. What it gives takes that back. */
export function say(text: string, more?: Omit<Notice, "text" | "until">) {
  // A key that is held says the same thing again and again.
  const same = manager.visible(3).find(({ id, status }) => status !== "ending" && notices.get(id)?.text === text);
  if (same) return () => dismiss(same.id);
  const id = `notice-${++next}`;
  const timeout = more?.action || more?.bad ? 7000 : 3500;
  notices.set(id, { text, ...more, until: performance.now() + timeout });
  manager.push(id, null, { timeout });
  sync();
  return () => dismiss(id);
}

function dismiss(id: string) {
  manager.dismiss(id);
  sync();
}

/** So far above what is free at the lower edge, or where there is no room for it, below the window's upper one. */
type Place = { up: number } | { down: number; left: number };
/** Where a message covers nothing of the player for `ms`: at `from` above its lower edge, or higher. It says so itself. */
export const clearInPlayer = signal<((from: number, ms: number) => Place) | null>(null);
/** How far down a message at the upper edge reaches. */
export const reach = signal(0);
/** How high a message is, with two lines of text. */
export const TALL = 64;

/** Shows what `say` says. The shell has one. */
export function Notices() {
  return (
    <If when={shown().length > 0}>
      <Stack />
    </If>
  );
}

/** Those that are there, at the lower edge. */
function Stack() {
  // Nothing tells that the last one went from under the pointer: the next stack begins anew.
  const open = signal(false);
  const timer = setInterval(() => {
    if (manager.advance(untracked(open)).changed) sync();
  }, 50);
  cleanup(() => clearInterval(timer));

  const overPlayer = useStay(playerShown, true);
  /** What they made way for may come again: they stay up there, unless the window changes. */
  const place = computed<{ size: string; inPlayer: boolean; up: number; down?: number; left?: number }>((before) => {
    const { width, height } = windowSize();
    const size = `${width} ${height}`;
    const last = before?.size === size ? before : undefined;
    const clear = overPlayer() ? clearInPlayer() : null;
    // The player is left, but still to be seen: further down they would lie on its controls.
    if (!clear && last && overPlayer()) return last;
    if (!clear) return { size, inPlayer: false, up: 12 + (layout() === "narrow" ? BAR.above + BAR.height : 12) };
    const until = Math.max(...shown().map(({ id }) => notices.get(id)?.until ?? 0));
    const from = last?.inPlayer ? last.up : 0;
    return { size, inPlayer: true, up: 0, ...clear(from, Math.max(0, until - performance.now())) };
  });
  const up = computed(() => place().up);
  const down = computed(() => place().down);
  const upper = () => down() !== undefined;
  cleanup(() => queueMicrotask(() => reach.set(0)));
  let view: ViewRef | undefined;
  effect(() => {
    up();
    view?.animateLayout({ type: "bezier", bezier: SETTLE, duration: MS.swap });
  });

  return (
    <Overlay
      ref={(overlay: ViewRef) => (view = overlay)}
      // Moved up, not padded: what stands below it must hear its presses.
      class="pointer-events-box-none inset-x-0 items-center px-4"
      style={upper() ? { top: down(), left: place().left } : { bottom: safeArea().bottom + up() }}
      onLayout={({ bounds }) => reach.set(upper() ? down()! + bounds.size.height : 0)}
    >
      <ToastStack
        placement={upper() ? "topCenter" : "bottomCenter"}
        class="w-[420px] max-w-full"
        onExpandedChange={(event) => open.set(event.expanded)}
        // In front of a film Escape is the player's.
        closeOnEscape={!playerShown()}
        onCancel={() => {
          const newest = shown().findLast((entry) => entry.status !== "ending");
          if (newest) dismiss(newest.id);
        }}
      >
        <Each of={shown()} key={(entry) => entry.id}>
          {(entry, index) => {
            const notice = notices.get(entry().id);
            if (!notice) return undefined;
            /** Of one that lies behind another, only the upper edge is in view. Words would be cut in half there. */
            const behind = () => !open() && shown().slice(index() + 1).some(({ status }) => status !== "ending");
            return (
              <Toast
                role={notice.bad ? "alert" : "status"}
                transitionStatus={entry().status}
                accessibilityLabel={notice.text}
                swipeDirection={upper() ? "up" : "down"}
                onDismissRequest={() => dismiss(entry().id)}
              >
                {/* It moves within its root, which the finger moves. The look may change while it is there: a film is
                    shown in the dark. */}
                <View
                  class={`min-h-[calc(var(--control-sm)+18px)] justify-center py-2 pl-4 pr-2 ${SURFACE} ${TINT}`}
                  style={fromEdge(() => entry().status === "ending", upper)}
                >
                  <View class={`flex-row items-center gap-3 ${FADE} ${behind() ? "opacity-0" : ""}`}>
                    <If when={notice.icon ?? (notice.bad ? "triangle-alert" : null)}>
                      {(name) => (
                        <Icon name={name()} class={`${TINT} ${notice.bad ? "tint-destructive" : "tint-muted-foreground"}`} />
                      )}
                    </If>
                    <Text class={`min-w-0 flex-1 text-body text-popover-foreground ${TINT}`}>{notice.text}</Text>
                    <If when={notice.action}>
                      {(action) => (
                        <Button
                          size="sm"
                          text={action().text}
                          onPress={() => {
                            action().run();
                            dismiss(entry().id);
                          }}
                        />
                      )}
                    </If>
                  </View>
                </View>
              </Toast>
            );
          }}
        </Each>
      </ToastStack>
    </Overlay>
  );
}
