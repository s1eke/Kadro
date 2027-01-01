// What a key or a gesture just did, in a few words on the film. They are gone in less than a second.
import { computed, Text, View, windowSize } from "nsh";
import { speed } from "../store/format";
import { Icon } from "../ui/icon";
import { SHADE } from "../ui/menu";
import { onFilm } from "../ui/motion";
import { reach } from "../ui/toast";
import type { PlayerParts } from "./Controls";
import { kept, TOP } from "./edges";
import { FACTS } from "./FilmFacts";
import type { Note } from "./stage";

/** More than the longest takes. */
const WIDE = 290;
const AWAY = 12;

/** `facts` is how high the card with those is, while it is there. */
export function Word(props: PlayerParts & { facts: number }) {
  const { session, stage } = props;
  /** In the middle it would lie on the facts: it stands beside them then, or where that is too narrow beneath them. */
  const way = () => {
    const taken = 16 + kept().left + FACTS + AWAY;
    const { width } = windowSize();
    if (props.facts === 0 || (width - WIDE) / 2 > taken) return {};
    return width - taken > WIDE ? { paddingLeft: taken } : { marginTop: props.facts + AWAY };
  };
  const now = (): Note | null =>
    session.held() ? { text: speed(session.speed()), icon: "fast-forward" } : stage.note();
  // While it fades, it still says what it said.
  const last = computed<Note | null>((before) => now() ?? before ?? null);
  return (
    <View
      class="pointer-events-none absolute inset-x-0 items-center"
      style={{ top: Math.max(TOP + kept().top + 16, reach() + 8), ...way() }}
    >
      <View
        testID="word"
        accessibilityLiveRegion="polite"
        class={`h-9 flex-row items-center gap-2.5 rounded-full px-4 ${SHADE} ${onFilm(now() !== null, "-translate-y-2")}`}
      >
        <If when={last()?.icon}>{(name) => <Icon name={name()} class="tint-white" />}</If>
        <Text allowFontScaling={false} class="font-mono text-label text-white">
          {last()?.text ?? ""}
        </Text>
        <If when={last()?.level !== undefined}>
          <View class="h-1 w-20 overflow-hidden rounded-full bg-white/25">
            <View class="h-full rounded-full bg-white" style={{ width: `${100 * Math.min(1, last()?.level ?? 0)}%` }} />
          </View>
        </If>
      </View>
    </View>
  );
}
