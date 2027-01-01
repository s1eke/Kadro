// What is said on the film itself: that it is waited for, and that there is no picture to be had.
import { cleanup, effect, type JSX, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { touch } from "../nav";
import { pace, roughly } from "../store/format";
import { Busy } from "../ui/busy";
import { Button } from "../ui/button";
import { Comes } from "../ui/comes";
import { SHADE } from "../ui/menu";
import { onFilm } from "../ui/motion";
import { reach } from "../ui/toast";
import type { PlayerParts } from "./Controls";
import { above, low } from "./edges";
import { lines, remedy, unseen } from "./lacks";
import { Middle } from "./Middle";
import { at, following, jump } from "./queue";

/** Takes the height of a card: subtitles and messages stand above it. */
type OnCard = (height: number) => void;

/** Over the controls, for as long as it is needed. */
function Card(props: { onCard: OnCard; children: JSX.Element }) {
  const { onCard } = props;
  cleanup(() => queueMicrotask(() => onCard(0)));
  return (
    <View
      class="pointer-events-box-none absolute inset-x-0 items-center px-6"
      style={{ bottom: above() }}
      onLayout={({ bounds }) => onCard(bounds.size.height)}
    >
      <Comes class="max-w-full">{props.children}</Comes>
    </View>
  );
}

/** Milliseconds. Most of what a film waits for is there sooner, and nobody need know. */
const MOMENT = 350;
/** Phones have the button that plays there: the arc turns around that. */
const DISC = touch ? { ground: "size-24", arc: "size-[86px]" } : { ground: "size-16", arc: "size-9" };
/** Where its words are: on a phone on its side above it. */
const aside = () => (!touch ? "top-1/2 mt-11" : low() ? "bottom-1/2 mb-15" : "top-1/2 mt-15");

/** What holds the film up. `up` is how far above the middle that turns. */
export function Waits(props: PlayerParts & { up: number; onCard: OnCard }) {
  const { session, stage, commands } = props;
  const slow = signal(false);
  effect(() => {
    const waiting = session.waiting();
    const timer = setTimeout(() => slow.set(waiting), waiting ? MOMENT : 0);
    return () => clearTimeout(timer);
  });
  const net = () => session.net();
  /** The seconds it still takes, where that is worth a word. */
  const wait = () => {
    const seconds = net()?.wait ?? 0;
    return seconds > 3 ? seconds : null;
  };
  /** Messages and the facts come as far as where the words are then, and these wait until they are gone. */
  const taken = () => low() && (reach() > 0 || stage.facts());
  const coming = () =>
    lines(
      net()?.trouble ? t("player.mending") : t("player.coming", { speed: pace(net()?.speed ?? 0) }),
      wait() !== null ? t("player.fromStart", { time: roughly(wait()!) }) : "",
    );
  return (
    <>
      <If when={slow() && session.rolling()}>
        <Middle up={props.up} class="pointer-events-none">
          <Comes class="flex-1 items-center justify-center">
            <View class={`items-center justify-center rounded-full ${DISC.ground} ${SHADE}`}>
              <Busy class={DISC.arc} line={3} />
            </View>
            <If when={net()}>
              <View class={`absolute inset-x-0 items-center px-6 ${aside()} ${onFilm(!taken())}`}>
                <View class={`max-w-full rounded-panel px-3.5 py-1.5 ${SHADE}`}>
                  <Text class="text-center text-label text-white">{coming()}</Text>
                </View>
              </View>
            </If>
          </Comes>
        </Middle>
      </If>
      <If when={slow() && !session.rolling() && net()}>
        <Card onCard={props.onCard}>
          <View class={`min-h-[46px] max-w-full flex-row items-center gap-3 rounded-panel px-4 py-2 ${SHADE}`}>
            <Busy />
            <Text class="min-w-0 shrink text-body text-white">{coming()}</Text>
            <If when={wait() !== null && session.resumed() !== null}>
              <Button
                kind="veil"
                size="sm"
                icon="rotate-ccw"
                text={t("action.restart")}
                class="-mr-2"
                onPress={commands.run.restart}
              />
            </If>
          </View>
        </Card>
      </If>
    </>
  );
}

/** Why there is nothing to see of a film that plays. On a phone on its side it is one row: the button that plays is there. */
export function Unseen(props: PlayerParts & { onCard: OnCard }) {
  const { session } = props;
  const size = () => (low() ? "sm" : "md");
  return (
    <If when={unseen(session)}>
      {(format) => (
        <Card onCard={props.onCard}>
          <View
            testID="unseen"
            accessibilityLiveRegion="polite"
            class={`max-w-full items-center rounded-panel ${low() ? "flex-row gap-5 py-2 pl-4 pr-2" : "gap-3 px-5 pb-4 pt-3.5"} ${SHADE}`}
          >
            <View class={`gap-1 ${low() ? "min-w-0 max-w-[480px] shrink" : "max-w-96 items-center"}`}>
              <Text class={`text-body text-white ${low() ? "" : "text-center"}`}>
                {t("player.unseen", { format: format() })}
              </Text>
              <If when={remedy(session)}>
                {(hint) => <Text class={`text-label text-white/75 ${low() ? "" : "text-center"}`}>{hint()}</Text>}
              </If>
            </View>
            <View class="flex-row gap-2">
              <Button kind="veil" size={size()} icon="refresh-cw" text={t("action.retry")} onPress={session.retry} />
              <If when={following()}>
                <Button
                  kind="veil"
                  size={size()}
                  icon="skip-forward"
                  text={t("command.next")}
                  onPress={() => jump(at() + 1)}
                />
              </If>
            </View>
          </View>
        </Card>
      )}
    </If>
  );
}
