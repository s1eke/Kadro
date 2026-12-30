// What stands where content would be: nothing yet, on its way, or lost.
import { cleanup, type JSX, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { explain } from "../store/words";
import { Busy } from "./busy";
import { Button } from "./button";
import { Holes, Leader } from "./film";

/** A piece of blank film with a word about what could be on it. */
export function Empty(props: { mark: string; title: string; note?: string; children?: JSX.Element }) {
  return (
    <View class="flex-1 items-center justify-center gap-5 px-6 py-12">
      <View class="gap-[5px] bg-film py-[5px]">
        <Holes count={9} class="w-[189px]" />
        <Leader mark={props.mark} class="mx-1.5 h-[99px] rounded-frame" />
        <Holes count={9} class="w-[189px]" />
      </View>
      <View class="max-w-96 items-center gap-1">
        <Text class="text-center text-heading font-semibold text-foreground">{props.title}</Text>
        <If when={props.note}>
          <Text class="text-center text-body text-muted-foreground">{props.note}</Text>
        </If>
      </View>
      <If when={props.children}>
        <View class="flex-row flex-wrap justify-center gap-2">{props.children}</View>
      </If>
    </View>
  );
}

/** It did not work: why, and once more. */
export function Failed(props: {
  error: unknown;
  title?: string;
  /** More to the point than what is said of the error. */
  note?: string;
  onRetry?: () => void;
  children?: JSX.Element;
}) {
  return (
    <Empty mark="!" title={props.title ?? t("state.failed")} note={props.note ?? explain(props.error)}>
      <If when={props.onRetry}>
        <Button icon="refresh-cw" text={t("action.retry")} onPress={() => props.onRetry?.()} />
      </If>
      {props.children}
    </Empty>
  );
}

/** Milliseconds. What is there sooner need not be waited for. */
const MOMENT = 350;

/** It takes a moment. Shown only once it does. */
export function Waiting(props: { text?: string }) {
  const long = signal(false);
  const timer = setTimeout(() => long.set(true), MOMENT);
  cleanup(() => clearTimeout(timer));
  return (
    <View
      class={`flex-1 flex-row items-center justify-center gap-2.5 py-12 transition-opacity duration-150 ${
        long() ? "" : "opacity-0"
      }`}
    >
      <Busy />
      <Text class="text-body text-muted-foreground">{props.text ?? t("state.loading")}</Text>
    </View>
  );
}
