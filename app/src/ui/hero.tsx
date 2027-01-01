// The film that was left last, large, with the way back into it (DESIGN.md, 横幅).
import { computed, createMotion, effect, signal, Text, untracked, View, type ViewRef, windowSize } from "nsh";
import { t } from "nsh/i18n";
import { touch } from "../nav";
import { labelOf, together } from "../store/format";
import { Button } from "./button";
import { type CardProps, Note } from "./card";
import { flying, isComing, usePlace } from "./flight";
import { ContextMenu, type Entry } from "./menu";
import { come, MS, SCENE_COMES, useTurns } from "./motion";
import { bare, Seen, Still, useHeld } from "./picture";
import type { Table } from "./table";

export interface HeroFilm
  extends Pick<CardProps, "still" | "title" | "loading" | "shared" | "group" | "note" | "seen" | "remote"> {
  key: string;
}

/** As high as 0.36 of its width, within these, and never more than half of the window, if its words fit in there. */
const PART = 0.36;
const LEAST = 232;
const MOST = 380;

/** From the left for the words, and from below, where they are. Small ones are covered with words further to the right. */
const shadeOf = (small: boolean) => {
  const [dark, half, none] = small ? [62, 84, 100] : [40, 64, 88];
  return [
    `linear-gradient(90deg, rgba(0,0,0,0.74), rgba(0,0,0,0.6) ${dark}%, rgba(0,0,0,0.3) ${half}%, rgba(0,0,0,0) ${none}%)`,
    "linear-gradient(0deg, rgba(0,0,0,0.36), rgba(0,0,0,0) 50%)",
  ].join(", ");
};

/** One film after another: each keeps what it was while the next takes its place. */
function useFilm(now: () => HeroFilm, key: string) {
  return computed<HeroFilm>((before) => (now().key === key ? now() : (before ?? untracked(now))));
}

/** The picture of one film. But for the first, it comes over the one before as soon as it is in. */
function Scene(props: { film: HeroFilm; key_: string; first: boolean }) {
  const film = useFilm(() => props.film, props.key_);
  const src = useHeld(() => film().still, () => film().shared, () => film().group);
  const first = untracked(() => props.first);
  const motion = createMotion(first ? undefined : { initial: SCENE_COMES.from });
  let on = first;
  const show = () => {
    if (on) return;
    on = true;
    motion.play(SCENE_COMES.motion);
  };
  // There may be none to wait for.
  effect(() => void (src() || show()));
  return (
    <View class="absolute inset-0" style={motion.style}>
      <Still
        plain
        leads={first}
        src={src()}
        title={film().title}
        loading={film().loading}
        onSettled={first ? undefined : show}
        class="absolute inset-0"
      />
    </View>
  );
}

/** What is said about one film. But for the first, it rises line by line, once the words before it are gone. */
function Words(props: { film: HeroFilm; key_: string; head: string; low: boolean; first: boolean; last: boolean }) {
  const film = useFilm(() => props.film, props.key_);
  const [title, rest] = untracked(() => (props.first ? [] : [come(3), come(4)]));
  return (
    <View
      accessibilityElementsHidden={!props.last}
      class={`absolute inset-x-0 bottom-0 gap-3 transition-opacity duration-${MS.go} ease-leave ${props.last ? "" : "opacity-0"}`}
    >
      <View class="gap-1" style={title}>
        <Text role="header" accessibilityLevel={2} class="text-label font-medium text-white/80">
          {props.head}
        </Text>
        <Text
          accessibilityLabel={film().title}
          class={`text-display font-bold tracking-tight text-white ${props.low ? "line-clamp-1" : "line-clamp-2"}`}
        >
          {together(film().title)}
        </Text>
      </View>
      <View class="h-(--text-label--line-height) flex-row items-center gap-3" style={rest}>
        <If when={film().seen}>{(part) => <Seen part={part()} class="w-2/5" />}</If>
        <Note remote={film().remote}>{film().note ?? ""}</Note>
      </View>
    </View>
  );
}

export function Hero(props: {
  film: HeroFilm;
  /** What the arrow keys walk through: its buttons are a row of it. */
  table: Table;
  /** What part of the library it stands at the head of. */
  head: string;
  /** What its button says. */
  action: string;
  /** What a secondary click on it offers. */
  entries?: () => Entry[];
  onPlay: () => void;
  onRestart?: () => void;
}) {
  const key = () => props.film.key;
  // A picture may take a moment to come in: until then the one before stays.
  const scenes = useTurns(key, 2 * MS.scene, () => true);
  const words = useTurns(key, MS.scene);
  const buttons = untracked(() => props.table)(() => (props.onRestart ? 2 : 1));
  let play: ViewRef | undefined;
  buttons.lay(() => play, () => 0);
  const size = signal({ width: 0, height: 0 });
  const small = () => size().width < 700;
  /** On a phone on its side there is no room for a second line of the name. */
  const low = () => touch && size().height < 260;
  const place = usePlace(
    () => props.film.shared,
    () => props.film.group,
    () => ({ src: props.film.still, title: props.film.title, plain: true, class: "flex-1 rounded-hero" }),
  );
  return (
    <ContextMenu entries={() => props.entries?.() ?? []} disabled={!props.entries} of={() => play}>
      <View
        class="overflow-hidden rounded-hero shadow-[0_16px_28px_-12px_var(--umbra)]"
        style={{ minHeight: LEAST, maxHeight: Math.max(LEAST, Math.min(MOST, windowSize().height / 2)) }}
        onLayout={({ bounds }) => size.set(bounds.size)}
      >
        {/* It gives the height. A limit of its own height would take its width down with it. */}
        <View style={{ aspectRatio: 1 / PART }} />
        <View
          ref={place}
          sharedScope={props.film.group}
          {...flying(props.film.shared)}
          class={`absolute inset-0 overflow-hidden rounded-hero ${isComing(props.film.shared, props.film.group) ? "opacity-0" : ""}`}
        >
          <Each of={scenes()} key={({ turn }) => turn}>
            {(scene) => <Scene film={props.film} key_={scene().it} first={scene().turn === 0} />}
          </Each>
        </View>
        {/* The picture is for the mouse. The keyboard and screen readers have the button. */}
        <View
          class={`absolute inset-0 ${bare(props.film.shared, props.film.group)}`}
          style={{ backgroundImage: shadeOf(small()) }}
          focusable={false}
          accessibilityElementsHidden
          onPress={() => props.onPlay()}
        />
        {/* As large as the picture: while it fades, Android cuts off what sticks out of it. */}
        <View
          class={`pointer-events-box-none absolute inset-0 justify-end ${small() || low() ? "p-6" : "p-10"} ${bare(props.film.shared, props.film.group)}`}
        >
          <View class={`pointer-events-none ${small() ? "w-[66%]" : "w-[56%]"}`}>
            <Each of={words()} key={({ turn }) => turn}>
              {(one, index) => (
                <Words
                  film={props.film}
                  key_={one().it}
                  head={props.head}
                  low={low()}
                  first={one().turn === 0}
                  last={index() === words().length - 1}
                />
              )}
            </Each>
          </View>
          <View {...buttons.keys} class="pointer-events-box-none flex-row items-center gap-2 pt-4">
            <Button
              ref={(view) => (play = view)}
              leads
              kind="white"
              size="lg"
              icon="play"
              text={props.action}
              label={labelOf(props.action, props.film.title)}
              onPress={() => props.onPlay()}
            />
            <If when={props.onRestart}>
              {(restart) => {
                let again: ViewRef | undefined;
                buttons.lay(() => again, () => 1);
                return (
                  <Button
                    ref={(view) => (again = view)}
                    leads
                    kind="veil"
                    size="lg"
                    icon="rotate-ccw"
                    label={t("action.restart")}
                    onPress={() => restart()()}
                  />
                );
              }}
            </If>
          </View>
        </View>
      </View>
    </ContextMenu>
  );
}
