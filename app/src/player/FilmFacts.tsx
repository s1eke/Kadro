// What the film is and how it is played: a card on the picture, which stays there while it plays.
import { type Facts, Player } from "kadro-native";
import { cleanup, Clipboard, computed, effect, locale, Scroll, signal, Text, View, windowSize } from "nsh";
import { t, type TranslationKey } from "nsh/i18n";
import { touch } from "../nav";
import { plainAddress } from "../store/address";
import { bytes, clock, pace, speed } from "../store/format";
import { addressOf } from "../store/library";
import { Button } from "../ui/button";
import { SHADE } from "../ui/menu";
import { onFilm } from "../ui/motion";
import { FADED } from "../ui/page";
import { say } from "../ui/toast";
import type { PlayerParts } from "./Controls";
import { kept, low, PLAY, TOP } from "./edges";
import { keyFor } from "./keys";
import { FASTEST } from "./session";
import { channelsName } from "./tracks";

interface Fact {
  name: TranslationKey;
  text: string;
  note?: string | false | null;
  /** Where the film is concerns nobody but the user: it is not copied. */
  own?: boolean;
}

const count = (number: number, digits = 0) => number.toLocaleString(locale(), { maximumFractionDigits: digits });
/** Lines break between the parts, never between a number and its unit. */
const joined = (...parts: (string | false | null | undefined)[]) =>
  parts.flatMap((part) => (part ? [part.replaceAll(" ", "\u00a0")] : [])).join(" · ");

/** From the side of the window, and how wide the card is where there is room, and where there is none. */
const SIDE = 16;
const [WIDE, NARROW] = [360, 256];
/** What makes way for the card is so far from it, and it from the button that plays. */
const AWAY = 12;
/** No lower than this, whatever there is beneath it: the title and a row. */
const LEAST = 88;

const start = () => SIDE + kept().left;
/** On a phone on its side it leaves the button that plays free. */
function wide() {
  const { width } = windowSize();
  const room = low() ? width / 2 - PLAY / 2 - AWAY : width - SIDE - kept().right;
  return Math.min(WIDE, Math.max(NARROW, room - start()));
}
/** Where there is room beside the card, from the left side of the window. */
export const besideFacts = () => start() + wide() + AWAY;

/**
 * `under` is how much of the window is taken at its lower edge, and `up` how far above the middle the button that plays
 * is. `onHeight` takes how high the card is, and nought when it goes: short words make way for it.
 */
export function FilmFacts(props: PlayerParts & { under: number; up: number; onHeight: (height: number) => void }) {
  const { session, stage, onHeight } = props;
  cleanup(() => queueMicrotask(() => onHeight(0)));
  const told = signal<Facts | null>(null);
  effect(() => {
    const opened = session.opened();
    if (!opened) return;
    let gone = false;
    const ask = async () => {
      const facts = await Player.facts(opened.id, opened.src).catch(() => null);
      if (!gone) told.set(facts);
    };
    void ask();
    const timer = setInterval(() => void ask(), 1000);
    return () => {
      gone = true;
      clearInterval(timer);
    };
  });

  /** The playing time that is here from this moment on. */
  const ahead = () => {
    const now = session.time();
    const stretch = session.net()?.buffered.find(({ start, end }) => start <= now + 0.5 && end > now);
    return stretch ? stretch.end - now : 0;
  };

  const facts = computed<Fact[]>(() => {
    const now = told();
    const { picture, sound, size } = now ?? {};
    // Of a format it does not know, a container tells the name alone.
    const seen = picture?.width ? picture : session.size();
    const net = session.opened()?.cached ? session.net() : null;
    const place = session.item()?.place;
    const address = place && addressOf(place);
    const range = picture?.range === "pq" ? "HDR10" : picture?.range === "hlg" ? "HLG" : null;
    const lacks = session.lacking();
    const format = picture?.codec ?? lacks?.picture;
    const rate = size && session.duration() > 0 ? (size * 8) / session.duration() : 0;
    const able = net?.fastest;
    const all: (Fact | false | null | undefined)[] = [
      seen && {
        name: "facts.picture",
        text: joined(`${seen.width} × ${seen.height}`, !!now?.frameRate && `${count(now.frameRate, 2)} fps`),
      },
      !!format && {
        name: "facts.format",
        text: joined(format, picture?.bits != null && `${picture.bits} bit`, range),
        note: lacks?.picture && t("facts.undecoded"),
      },
      picture?.hardware != null && !lacks?.picture && {
        name: "facts.decoding",
        text: joined(t(picture.hardware ? "facts.card" : "facts.processor"), picture.decoder),
        note: picture.fellBack && t("facts.fellBack"),
      },
      picture?.lost != null && !lacks?.picture && {
        name: "facts.lost",
        text: `${count(picture.lost)} / ${count((picture.shown ?? 0) + picture.lost)}`,
      },
      (!!sound || !!lacks?.sound) && {
        name: "facts.sound",
        text: sound
          ? joined(
              sound.codec,
              !!sound.channels && channelsName(sound.channels),
              !!sound.sampleRate && `${count(sound.sampleRate / 1000, 1)} kHz`,
            )
          : lacks!.sound!,
        note: lacks?.sound && t("facts.undecoded"),
      },
      !!size && { name: "facts.file", text: joined(bytes(size), rate > 0 && `${count(rate / 1e6, 1)} Mbit/s`) },
      net && {
        name: "facts.line",
        text: joined(pace(net.speed), t("facts.ahead", { time: clock(ahead()) })),
        note:
          able != null &&
          (able >= FASTEST ? t("player.smoothAll") : t("player.smooth", { speed: speed(Math.floor(able * 10) / 10) })),
      },
      place && { name: "facts.place", text: address ? plainAddress(address) : place.path, own: true },
    ];
    return all.filter((fact): fact is Fact => !!fact);
  });

  const copy = () => {
    const lines = facts().filter((fact) => !fact.own);
    const text = lines.map((fact) => `${t(fact.name)}: ${joined(fact.text, fact.note)}`).join("\n");
    void Clipboard.writeText(text.replaceAll("\u00a0", " "));
    say(t("state.copied"), { icon: "check" });
  };

  const top = () => TOP + kept().top + 16;
  /** It ends above the controls and the subtitles, and above the button that plays if that is beneath it. Then it scrolls. */
  const room = () => {
    const { width, height } = windowSize();
    const button = PLAY / 2 + AWAY;
    const over = touch && start() + wide() > width / 2 - button;
    return Math.max(LEAST, Math.min(height - props.under - 8, over ? height / 2 - props.up - button : height) - top());
  };
  /** How high all of them are, and how much of that there is room for. */
  const all = signal(0);
  const seen = signal(0);
  return (
    <View
      testID="facts"
      class="pointer-events-box-none absolute"
      style={{ top: top(), left: start(), width: wide(), maxHeight: room() }}
      onLayout={({ bounds }) => onHeight(bounds.size.height)}
    >
      <View class={`pointer-events-box-none min-h-0 shrink rounded-panel pl-4 pr-2 pt-2 ${SHADE}`}>
        <View class="pointer-events-box-none h-(--control) flex-row items-center gap-1">
          <Text role="header" class="pointer-events-none flex-1 text-body font-semibold text-white">
            {t("command.facts")}
          </Text>
          <View class={`flex-row gap-1 ${onFilm(stage.shown())}`}>
            <Button kind="bare" size="sm" icon="copy" label={t("action.copy")} onPress={copy} />
            <Button
              kind="bare"
              size="sm"
              icon="x"
              label={t("action.close")}
              keys={keyFor("facts")}
              onPress={() => stage.facts.set(false)}
            />
          </View>
        </View>
        <Scroll
          // With nothing to scroll, presses and the wheel are for the film.
          class={`min-h-0 shrink ${all() > seen() + 1 ? "" : "pointer-events-none"}`}
          fadingEdgeLength={FADED}
          onLayout={({ bounds }) => seen.set(bounds.size.height)}
        >
          <View class="gap-1.5 pb-3.5 pr-2 pt-1.5" onLayout={({ bounds }) => all.set(bounds.size.height)}>
            <Each of={facts()} key={(fact) => fact.name}>
              {(fact) => (
                <View class="flex-row gap-3">
                  <Text class="line-clamp-1 w-20 text-label text-white/75">{t(fact().name)}</Text>
                  <View class="min-w-0 flex-1">
                    <Text class={`text-white ${fact().own ? "line-clamp-2 text-label" : "font-mono text-code"}`}>
                      {fact().text}
                    </Text>
                    <If when={fact().note}>
                      {(note) => <Text class="text-label text-white/75">{note()}</Text>}
                    </If>
                  </View>
                </View>
              )}
            </Each>
          </View>
        </Scroll>
      </View>
    </View>
  );
}
