import { cleanup, computed, effect, Overlay, safeArea, signal, Text, type ViewRef, windowSize } from "nsh";
import { Toast, type ToastEntry, ToastManager, ToastStack } from "nsh/base";
import { layout } from "../nav";
import { playerShown } from "../player/queue";
import { Button } from "./button";
import { Icon, type IconName } from "./icon";
import { SURFACE } from "./menu";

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

/**
 * How far above the player's lower edge a message covers nothing for `ms`: at `from`, or higher. The player says so
 * itself.
 */
export const clearInPlayer = signal<((from: number, ms: number) => number) | null>(null);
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
  let open = false;
  const timer = setInterval(() => {
    if (manager.advance(open).changed) sync();
  }, 50);
  cleanup(() => clearInterval(timer));

  /** What they made way for may come again: they stay up there, unless the window changes. */
  const place = computed<{ where: string; up: number }>((before) => {
    const clear = playerShown() ? clearInPlayer() : null;
    const { width, height } = windowSize();
    const where = `${clear !== null} ${width} ${height}`;
    if (!clear) return { where, up: layout() === "narrow" ? 72 : 24 };
    const until = Math.max(...shown().map(({ id }) => notices.get(id)?.until ?? 0));
    return { where, up: clear(before?.where === where ? before.up : 0, Math.max(0, until - performance.now())) };
  });
  const up = computed(() => place().up);
  let view: ViewRef | undefined;
  effect(() => {
    up();
    view?.animateLayout({ type: "bezier", bezier: [0.2, 0, 0, 1], duration: 150 });
  });

  return (
    <Overlay
      ref={(overlay: ViewRef) => (view = overlay)}
      // Moved up, not padded: what stands below it must hear its presses.
      class="pointer-events-box-none inset-x-0 items-center px-4"
      style={{ bottom: safeArea().bottom + up() }}
    >
      <ToastStack
        placement="bottomCenter"
        class="w-[420px] max-w-full"
        onExpandedChange={(event) => (open = event.expanded)}
        // In front of a film Escape is the player's.
        closeOnEscape={!playerShown()}
        onCancel={() => {
          const newest = shown().findLast((entry) => entry.status !== "ending");
          if (newest) dismiss(newest.id);
        }}
      >
        <Each of={shown()} key={(entry) => entry.id}>
          {(entry) => {
            const notice = notices.get(entry().id);
            if (!notice) return undefined;
            return (
              <Toast
                role={notice.bad ? "alert" : "status"}
                transitionStatus={entry().status}
                accessibilityLabel={notice.text}
                swipeDirection="down"
                onDismissRequest={() => dismiss(entry().id)}
                class={`min-h-11 flex-row items-center gap-3 rounded-panel py-2 pl-4 pr-2 ${SURFACE} transition-all duration-200`}
                startingClass="translate-y-4 opacity-0"
                endingClass="translate-y-2 opacity-0"
              >
                <If when={notice.icon ?? (notice.bad ? "triangle-alert" : null)}>
                  {(name) => (
                    <Icon name={name()} class={notice.bad ? "tint-destructive" : "tint-muted-foreground"} />
                  )}
                </If>
                <Text class="min-w-0 flex-1 text-body text-popover-foreground">{notice.text}</Text>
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
              </Toast>
            );
          }}
        </Each>
      </ToastStack>
    </Overlay>
  );
}
