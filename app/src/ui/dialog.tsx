import { type JSX, keyboardFrame, safeArea, Scroll, signal, Text, View, windowSize } from "nsh";
import { Dialog as Base } from "nsh/base";
import { t } from "nsh/i18n";
import { Button, type ButtonKind } from "./button";
import { SURFACE } from "./menu";

/** Where a dialog may stand: below the status bar, and above the keyboard while there is one. */
const room = () => {
  const { top, bottom } = safeArea();
  const keyboard = keyboardFrame().height;
  return {
    maxHeight: windowSize().height - top - Math.max(bottom, keyboard) - 24,
    marginBottom: keyboard > 0 ? keyboard + 12 : ("auto" as const),
  };
};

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
  return (
    <Base
      open={props.open}
      animation="fade"
      role={props.alert ? "alertdialog" : "dialog"}
      accessibilityLabel={props.title}
      accessibilityDescription={props.message}
      backdropClass="bg-scrim"
      class={`m-auto w-[440px] max-w-[92%] shrink rounded-panel ${SURFACE}`}
      style={room()}
      android={{ statusBarTranslucent: true }}
      onOpenChange={(event) => {
        if (!event.open) props.onClose();
      }}
    >
      <View class="gap-1 px-5 pt-5">
        <Text class="text-heading font-semibold text-foreground">{props.title}</Text>
        <If when={props.message}>
          <Text class="text-body text-muted-foreground">{props.message}</Text>
        </If>
      </View>
      <If when={props.children}>
        <Scroll class="shrink" contentClass="gap-4 px-5 pt-4">
          {props.children}
        </Scroll>
      </If>
      <View class="flex-row justify-end gap-2 p-5">
        <Button text={t("action.cancel")} onPress={() => props.onClose()} />
        <Button
          kind={props.kind ?? "primary"}
          text={props.busy ? t("state.wait") : props.action}
          disabled={props.disabled || props.busy}
          onPress={() => props.onAction()}
        />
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
