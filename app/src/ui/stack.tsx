// Films one behind the other, as a playlist is shown (DESIGN.md, 播放列表).
import type { Media } from "kadro-native";
import { View } from "nsh";
import { keyOf, stillOf } from "../store/library";
import { Icon } from "./icon";
import { PEEKS } from "./motion";
import { bare, Still } from "./picture";

/** Those behind the first: how far in from its sides, how far out above it, and how dark. */
const BEHIND = [
  { aside: "5%", out: 8, dark: "bg-black/35" },
  { aside: "10%", out: 15, dark: "bg-black/65" },
] as const;

/** The room above the first for those behind it, once they are out as far as they come. */
export const STACKED = 21;

/**
 * What a playlist is made of: its first films, as many as can be seen. With a `group`, the first is one that films fly
 * out of: that is the name of its group of pictures.
 */
export function Stack(props: { films: readonly Media[]; group?: string }) {
  const shared = () => (props.group && props.films[0] ? keyOf(props.films[0].place) : undefined);
  const pictured = (film: Media) => {
    const still = stillOf({ place: film.place, media: film });
    return { src: still, title: film.title, loading: still === undefined };
  };
  /** The last one lies at the bottom. */
  const behind = () => props.films.slice(1, 3).map((film, index) => ({ film, index })).reverse();
  return (
    <View class="flex-1">
      {/* Without the first one, more would be seen of them than is meant to be. */}
      <View class={`absolute inset-0 ${bare(shared(), props.group)}`}>
        <Each of={behind()} key={({ film, index }) => `${index}/${keyOf(film.place)}`}>
          {(one) => {
            const { aside, out, dark } = BEHIND[one().index]!;
            return (
              // Only so much that it reaches under the round corners of the one before it. What is seen of it is out of
              // the middle of its picture: at the upper edge many films are black.
              <View
                class={`absolute h-10 ${PEEKS[one().index]}`}
                style={{ left: aside, right: aside, top: -out }}
              >
                <Still plain {...pictured(one().film)} class="flex-1 rounded-frame" />
                <View class={`absolute inset-0 rounded-frame ${dark}`} />
              </View>
            );
          }}
        </Each>
      </View>
      <If
        when={props.films[0]}
        else={
          <View class="flex-1 items-center justify-center rounded-frame bg-secondary">
            <Icon name="list-video" class="size-7 tint-muted-foreground" />
          </View>
        }
      >
        {(first) => (
          <Still lively {...pictured(first())} shared={shared()} group={props.group} class="flex-1 rounded-frame" />
        )}
      </If>
    </View>
  );
}
