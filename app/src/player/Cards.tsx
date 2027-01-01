// What is said on the film itself: that it is waited for, and that there is no picture to be had.
import { cleanup, effect, type JSX, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { layout, touch } from "../nav";
import { pace, roughly } from "../store/format";
import { Busy } from "../ui/busy";
import { Button } from "../ui/button";
import { Comes } from "../ui/comes";
import { SHADE } from "../ui/menu";
import { MS, onFilm, stepAside } from "../ui/motion";
import { reach } from "../ui/toast";
import type { PlayerParts } from "./Controls";
import { above, low } from "./edges";
import { lines, remedy, unseen } from "./lacks";
import { Middle, thumbs } from "./Middle";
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

/** Phones have the button that plays there: the arc turns around that. */
const DISC = touch ? { ground: "size-24", arc: "size-[86px]" } : { ground: "size-16", arc: "size-9" };
/** Where its words are. Below it is the place of the subtitles on a phone, and hardly any other. */
const WORDS = touch ? "bottom-1/2 mb-15" : "top-1/2 mt-11";

/** What holds the film up. `up` is how far above the middle that turns. */
export function Waits(props: PlayerParts & { up: number; onCard: OnCard }) {
  const { session, stage, commands } = props;
  const slow = signal(false);
  effect(() => {
    const waiting = session.waiting();
    const timer = setTimeout(() => slow.set(waiting), waiting ? MS.moment : 0);
    return () => clearTimeout(timer);
  });
  const net = () => session.net();
  /** The seconds it still takes, where that is worth a word. */
  const wait = () => {
    const seconds = net()?.wait ?? 0;
    return seconds > 3 ? seconds : null;
  };
  /** The facts come as far as where the words are on a phone, messages too if it is on its side: these wait for them. */
  const taken = () => touch && (stage.facts() || (low() && reach() > 0));
  /** Without the button all of it draws together. */
  const alone = () => touch && !thumbs(props);
  const closer = (by: string) => `${stepAside(!alone())} ${alone() ? by : ""}`;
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
            <View class={`items-center justify-center rounded-full ${DISC.ground} ${SHADE} ${closer("scale-67")}`}>
              <Busy class={DISC.arc} line={3} />
            </View>
            <If when={net()}>
              <View class={`absolute inset-x-0 items-center px-6 ${WORDS} ${onFilm(!taken())}`}>
                <View class={`max-w-full rounded-panel px-3.5 py-1.5 ${SHADE} ${closer("translate-y-4")}`}>
                  <Text class="text-center text-label text-white">{coming()}</Text>
                </View>
              </View>
            </If>
          </Comes>
        </Middle>
      </If>
      {/* What has no picture says that in the same place. */}
      <If when={slow() && !session.rolling() && !unseen(session) && net()}>
        <Card onCard={props.onCard}>
          {/* In a narrow window the button goes below words that would have less than half of it beside it. */}
          <View
            class={`min-h-[46px] max-w-full flex-row items-center justify-end gap-x-3 gap-y-2 rounded-panel px-4 py-2 ${
              layout() === "narrow" ? "flex-wrap" : ""
            } ${SHADE}`}
          >
            <View
              class={`flex-row items-center gap-3 ${layout() === "narrow" && wait() !== null ? "min-w-52 flex-1" : "min-w-0 shrink"}`}
            >
              <Busy />
              <Text class="min-w-0 shrink text-body text-white">{coming()}</Text>
            </View>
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
