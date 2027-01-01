import {
  cleanup,
  computed,
  effect,
  type JSX,
  keyboardFrame,
  linkedSignal,
  platform,
  safeArea,
  Scroll,
  signal,
  Text,
  View,
  windowSize,
} from "nsh";
import { Dialog as Base } from "nsh/base";
import { t } from "nsh/i18n";
import { Button, type ButtonKind } from "./button";
import { SURFACE } from "./menu";
import { FADE_AWAY, moves, MS, rise } from "./motion";
import { FADED } from "./page";
import { TWICE } from "./pointer";

/** Where a dialog may stand: below the status bar, and above the keyboard while there is one. */
const room = computed(() => {
  const { top, bottom } = safeArea();
  const keyboard = keyboardFrame().height;
  const whole = windowSize().height;
  const height = whole - top - Math.max(bottom, keyboard);
  // A phone on its side with its keyboard out: enough for the title and one field.
  const low = height < 240;
  const edge = low ? 2 : 12;
  const maxHeight = height - 2 * edge;
  return {
    low,
    /** Of one that is `now` high, and was `first` when it came up in the middle. What changes in it moves its lower edge
     * alone, or what the pointer is on would jump away. */
    style(first: number, now: number) {
      if (keyboard > 0) return { maxHeight, marginBottom: keyboard + edge };
      const lowest = whole - bottom - edge - now;
      return first > 0 ? { maxHeight, marginTop: Math.max(top + edge, Math.min((whole - first) / 2, lowest)) } : { maxHeight };
    },
  };
});

/** NSH empties a dialog before its window fades on Android, and it would be gone at once. There it fades by itself. */
const fades = platform.os === "android";

/** What is asked. Where a dialog `fades`, that stays until it is out of sight, or it would go without its words. */
export function useAsked<T>(ask: () => T | null): () => T | null {
  if (!fades) return ask;
  const last = signal<T | null>(null);
  effect(() => {
    const now = ask();
    const timer = setTimeout(() => last.set(now), now || !moves() ? 0 : MS.go);
    cleanup(() => clearTimeout(timer));
  });
  return computed<T | null>(() => ask() ?? last());
}

/** A question or a form over the page. */
export function Dialog(props: {
  open: boolean;
  onClose: () => void;
  title: string;
  /** Under the title. */
  message?: string;
  /** What it does. The other button cancels. */
  action: string;
  kind?: ButtonKind;
  disabled?: boolean;
  busy?: boolean;
  onAction: () => void;
  /** It asks before something is lost. */
  alert?: boolean;
  children?: JSX.Element;
}) {
  const low = () => room().low;
  const asked = useAsked(() => props.open || null);
  const shown = () => !!asked();
  const leaving = () => (shown() && !props.open ? "pointer-events-none opacity-0" : "");
  const heights = linkedSignal(() => (shown(), { first: 0, now: 0 }));
  /** Where two clicks ask for it, the second falls beside it, and would close it at once. */
  const stays = signal(true);
  effect(() => {
    if (!props.open) return;
    const timer = setTimeout(() => stays.set(false), TWICE);
    return () => {
      clearTimeout(timer);
      queueMicrotask(() => stays.set(true));
    };
  });
  const buttons = () => (
    <>
      <Button size={low() ? "sm" : undefined} text={t("action.cancel")} onPress={() => props.onClose()} />
      <Button
        size={low() ? "sm" : undefined}
        kind={props.kind ?? "primary"}
        text={props.busy ? t("state.wait") : props.action}
        disabled={props.disabled || props.busy}
        onPress={() => props.onAction()}
      />
    </>
  );
  /** Made anew each time it comes up. */
  const Body = () => (
    <View
      class={`min-h-0 shrink ${SURFACE}`}
      style={{ transform: rise() }}
      onLayout={({ bounds }) => {
        const now = bounds.size.height;
        heights.update(({ first }) => ({ first: first || now, now }));
      }}
    >
      <View class={`flex-row items-center gap-2 ${low() ? "pl-5 pr-2 pt-1" : "px-5 pt-5"}`}>
        <View class="min-w-0 flex-1 gap-1">
          <Text class={`text-heading font-semibold text-foreground ${low() ? "line-clamp-1" : ""}`}>{props.title}</Text>
          <If when={!low() && props.message}>
            {(message) => <Text class="text-body text-muted-foreground">{message()}</Text>}
          </If>
        </View>
        <If when={low()}>{buttons()}</If>
      </View>
      <If when={props.children}>
        <Scroll
          class="min-h-0 shrink"
          contentClass={`px-5 ${low() ? "gap-2 pb-1.5" : "gap-4 pt-4"}`}
          fadingEdgeLength={FADED}
          // With the keyboard up, the first tap on a switch turns it.
          keyboardShouldPersistTaps="handled"
        >
          {props.children}
        </Scroll>
      </If>
      <If when={!low()}>
        <View class="flex-row justify-end gap-2 p-5">{buttons()}</View>
      </If>
    </View>
  );
  return (
    <Base
      open={shown()}
      animation={moves() ? "fade" : "none"}
      role={props.alert ? "alertdialog" : "dialog"}
      accessibilityLabel={props.title}
      accessibilityDescription={props.message}
      backdropClass={`bg-scrim ${FADE_AWAY} ${leaving()}`}
      class="m-auto w-[440px] max-w-[92%] shrink"
      style={room().style(heights().first, heights().now)}
      android={{ statusBarTranslucent: true }}
      closeOnEscape={!fades}
      closeOnBackdropPress={!fades && !stays()}
      onCancel={() => fades && props.onClose()}
      onOpenChange={(event) => {
        if (!event.open) props.onClose();
      }}
    >
      {/* Not the dialog itself: the gesture back has moved it, and NSH is taking it to its place again. */}
      <View class={`min-h-0 shrink ${FADE_AWAY} ${leaving()}`}>
        <Body />
      </View>
    </Base>
  );
}

interface Question {
  title: string;
  message?: string;
  action: string;
  kind?: ButtonKind;
  answer: (yes: boolean) => void;
}

const question = signal<Question | null>(null);
const asking = signal(false);

/** Asks before something that cannot be undone. */
export function confirm(ask: Omit<Question, "answer">): Promise<boolean> {
  question()?.answer(false);
  return new Promise((answer) => {
    question.set({ ...ask, answer });
    asking.set(true);
  });
}

/** Shows what `confirm` asks. The shell has one. */
export function Questions() {
  const close = (yes: boolean) => {
    asking.set(false);
    question()?.answer(yes);
  };
  return (
    <If when={question()}>
      {(ask) => (
        <Dialog
          alert
          open={asking()}
          title={ask().title}
          message={ask().message}
          action={ask().action}
          kind={ask().kind ?? "danger"}
          onClose={() => close(false)}
          onAction={() => close(true)}
        />
      )}
    </If>
  );
}
