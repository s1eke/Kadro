// The dark room: the picture on the whole window, the rest over it only while
// it is needed.
import { Subtitles } from "kadro-native";
import {
  cleanup,
  computed,
  effect,
  type JSX,
  keymap,
  MediaSession,
  openUrl,
  platform,
  safeArea,
  signal,
  Text,
  Video,
  View,
  windowSize,
} from "nsh";
import { NavPage } from "nsh/base";
import { t } from "nsh/i18n";
import { AppSettings } from "nsh/mobile";
import { roomy, touch } from "../nav";
import { clock, pace, roughly, speed } from "../store/format";
import { serverAsk } from "../store/asks";
import { readAddress, serverAt } from "../store/address";
import { keyOf, serverOf, started, stillOf } from "../store/library";
import { type Dropped, filesOf, playDropped } from "../store/open";
import { whereOf } from "../store/places";
import { countOf } from "../store/playlists";
import { settings } from "../store/settings";
import { ofGuest, ofServer } from "../store/words";
import { Busy } from "../ui/busy";
import { Button } from "../ui/button";
import { Icon } from "../ui/icon";
import { ContextMenu } from "../ui/menu";
import { onFilm } from "../ui/motion";
import { Still } from "../ui/picture";
import { Failed } from "../ui/state";
import { clearInPlayer, say, TALL } from "../ui/toast";
import { beforeClosing } from "../ui/window";
import { BOTTOM, Grounds, LowerBand, type PlayerParts, ThumbControls, TOP, UpperBand } from "./Controls";
import { clearOf, CueLayer, isLow, standing } from "./Cues";
import { createCommands, inPlayer } from "./commands";
import { FilmFacts } from "./FilmFacts";
import { KEYS } from "./keys";
import { around, fitted } from "./picture";
import { QueueStrip } from "./QueuePanel";
import { at, following, jump, leave, origin, playerShown, queue } from "./queue";
import { createSession, playerIsOurs, type Session } from "./session";
import { createSounds } from "./sounds";
import { createStage } from "./stage";
import { createSubtitles } from "./subtitles";
import { Surface } from "./Surface";

export function PlayerPage() {
  const session = createSession(playerShown);
  const stage = createStage(session);
  const sounds = createSounds(session);
  const subtitles = createSubtitles(session);
  const commands = createCommands(session, stage, sounds, subtitles);
  const parts: PlayerParts = { session, stage, commands, sounds, subtitles };

  // The picture of where it is left takes some tenths of a second. Phones tell in another way that the app goes.
  if (!touch && started()?.stills) {
    beforeClosing(() => {
      session.pause();
      return session.keep();
    });
  }

  for (const { of } of KEYS) {
    for (const { command, keys, repeat } of of) {
      for (const key of keys) {
        keymap.bind(key, commands.run[command], { when: "notEditing", overFocused: "pointer", repeat });
      }
    }
  }
  queueMicrotask(() => inPlayer.set(commands));
  cleanup(() => {
    queueMicrotask(() => inPlayer() === commands && inPlayer.set(null));
    stage.setFull(false);
  });
  useMediaKeys(session);

  // Where it goes on, and the way back to the start: once it does, and as long as it is this film.
  effect(() => {
    const from = session.resumed();
    if (from === null || !session.rolling()) return;
    let takeBack: (() => void) | undefined;
    queueMicrotask(() => {
      takeBack = say(t("player.resumed", { time: clock(from, session.duration()) }), {
        action: { text: t("action.restart"), run: commands.run.restart },
      });
    });
    return () => queueMicrotask(() => takeBack?.());
  });

  // A picture that is missing is told where it would be.
  const mute = computed(() => (session.failure() ? null : (session.lacking()?.sound ?? null)));
  effect(() => {
    const format = mute();
    if (format) queueMicrotask(() => say(lines(t("player.unheard", { format }), remedy(session)), { bad: true }));
  });

  const title = () => session.opened()?.media.title ?? session.item()?.title ?? "";
  const picture = computed(() => fitted(session.size() ?? { width: 16, height: 9 }, windowSize(), stage.filling()));
  const room = () => ({ left: 0, top: 0, ...windowSize() });
  /** How high the card over the controls is, while there is one. */
  const card = signal(0);
  /** How far up the lower edge is covered while the controls are there, or that card over them. */
  const edge = () => (card() > 0 ? above() + card() : BOTTOM + (touch ? safeArea().bottom : 0)) + 12;
  /** What of the edges is covered now. */
  const covered = () => {
    const { top, bottom } = touch ? safeArea() : { top: 0, bottom: 0 };
    const shown = stage.shown();
    return { above: shown ? TOP + top + 8 : 0, below: shown || card() > 0 ? edge() : bottom };
  };
  /** Messages stand over the controls, there or not, and over the subtitles as they are with them. */
  const clear = (from: number, ms: number) => {
    const { bottom } = safeArea();
    // Without a card it is the time that is pointed at on the seek bar.
    const least = Math.max(from, BOTTOM + (card() > 0 ? 24 + card() + 8 : touch ? 16 : 40));
    const lines = subtitles.ahead(ms / 1000, isLow).flatMap((cues) => standing(cues, picture(), room(), edge()));
    return Math.max(least, Math.min(clearOf(lines, bottom + least, TALL), windowSize().height - TALL) - bottom);
  };
  queueMicrotask(() => clearInPlayer.set(clear));
  cleanup(() => queueMicrotask(() => clearInPlayer() === clear && clearInPlayer.set(null)));

  async function dropped(given: Dropped) {
    const paths = await filesOf(given.uris);
    const files = paths.map((path) => Subtitles.byId(`file:${path}`)).filter((file) => file !== null);
    // Subtitles alone are for the film that is on, or on its way. Among videos they are found by their names.
    const there = session.opened() || !session.failure();
    if (there && files.length > 0 && files.length === paths.length) void commands.takeSubtitles(files);
    else void playDropped(given);
  }

  return (
    <NavPage
      testID="player"
      headerVisible={false}
      animation="shared"
      sharedScope={origin()}
      class="flex-1 bg-black"
      statusBar={{ hidden: touch && !stage.shown(), foreground: "light" }}
      ios={{ supportedOrientations: stage.turned() ? ["landscape"] : undefined }}
      android={{ supportedOrientations: stage.turned() ? ["landscape"] : undefined }}
      // A finger across the picture looks for a place. And while NSH 0.11.1 shows the page below under a
      // back gesture, a stack in there takes the press: Android's back would leave a folder nobody sees.
      popOnSwipe={false}
      // Phones take the page away by themselves, and only tell when it is gone. Elsewhere that would be a fade alone.
      popOnBack={touch && !stage.full() && stage.panel() === null}
      onBackPress={() => {
        if (stage.panel() !== null) return stage.panel.set(null);
        if (stage.full()) return stage.setFull(false);
        session.keep();
        if (!touch) void leave();
      }}
    >
      <View
        class={`flex-1 overflow-hidden bg-black ${stage.shown() || touch ? "" : "cursor-none"}`}
        onMouseMove={(event) => stage.moved(event.pagePosition)}
        onMouseLeave={stage.left}
        // The keyboard comes to a control, and goes on to the next.
        onFocusIn={stage.wake}
        onKeyDown={({ key }) => key === "Tab" && stage.wake()}
        onFileDrop={(given) => void dropped(given)}
      >
        <ContextMenu entries={commands.menu} disabled={touch} fill>
          <Surface {...parts} />
        </ContextMenu>
        <View class="pointer-events-none absolute" style={around(picture(), windowSize())}>
          <Picture session={session} />
        </View>
        <Grounds {...parts} />
        <CueLayer
          cues={subtitles.shown()}
          coming={subtitles.coming()}
          picture={picture()}
          room={room()}
          covered={covered()}
        />
        <If when={stage.facts()}>
          <FilmFacts {...parts} />
        </If>
        <Centre {...parts} onCard={card.set} />
        <If when={unseen(session)}>{(format) => <Unseen {...parts} format={format()} onCard={card.set} />}</If>
        <If when={touch && !session.failure() && session.countdown() === null}>
          <ThumbControls {...parts} />
        </If>
        <Said {...parts} />
        <If when={roomy()}>
          <Drawer {...parts} />
        </If>
        <UpperBand {...parts} title={title()} />
        <LowerBand {...parts} />
      </View>
    </NavPage>
  );
}

/** Where a card over the controls stands. */
const above = () => BOTTOM + safeArea().bottom + 24;

/** What tells its height: subtitles and notices stand above it. */
type OnCard = (height: number) => void;

/** Something over the controls, for as long as it is needed. */
function Card(props: { onCard: OnCard; children: JSX.Element }) {
  const { onCard } = props;
  cleanup(() => queueMicrotask(() => onCard(0)));
  return (
    <View
      class="pointer-events-box-none absolute inset-x-0 items-center gap-3 px-6"
      style={{ bottom: above() }}
      onLayout={({ bounds }) => onCard(bounds.size.height)}
    >
      {props.children}
    </View>
  );
}

/** The decoders for pictures that Windows may come without, by their numbers in Microsoft's store. */
const EXTENSIONS: Record<string, string> = {
  "H.265": "9NMZLZ57R3T7",
  AV1: "9MVZQVXJBQ9V",
  VP9: "9N4D0MSMP0PT",
  "MPEG-2": "9N95Q1ZZPMH4",
};
const extension = (session: Session) => {
  const format = session.lacking()?.picture;
  return platform.os === "windows" && format ? EXTENSIONS[format] : undefined;
};

/** Where a missing decoder comes from, on systems that have them apart. */
const remedy = (session: Session) => {
  if (platform.os === "linux") return t("error.plugins");
  return extension(session) ? t("error.extension") : "";
};
const lines = (...texts: string[]) => texts.filter(Boolean).join("\n");

/** The format of a picture that is not to be seen while the film goes on. */
const unseen = (session: Session) =>
  session.failure() || session.countdown() !== null ? null : (session.lacking()?.picture ?? null);

/**
 * The picture, and until there is one what is known of it. While it flies in from a list, NSH has it over what stands
 * beside it, and what it flies out of too, then puts them back, or before that if they get another style. On Android a
 * film that is moved so loses its surface, and often shows nothing after. So nothing stands beside it, what it is in is
 * large enough for the way, and its own style stays as it is.
 */
function Picture(props: { session: Session }) {
  const { session } = props;
  const still = () => {
    const item = session.item();
    return item ? stillOf({ ...item, media: session.opened()?.media ?? item.media }) : null;
  };
  /** The film's own picture is there. */
  const seen = () => session.rolling() && session.pictured() && !session.lacking()?.picture;
  return (
    <View sharedElement={session.item() ? keyOf(session.item()!.place) : undefined} class="flex-1 bg-black">
      <Each of={session.opened() ? [session.opened()!] : []} key={(opened) => opened.src}>
        {(opened) => (
          <Video
            testID="video"
            ref={session.attach}
            class="absolute inset-0 object-contain"
            src={opened().src}
            // The system's players tell that they play before they show anything: it would be dark for a moment.
            poster={playerIsOurs ? undefined : (still() ?? undefined)}
            paused={session.paused()}
            muted={settings.muted()}
            volume={settings.volume()}
            rate={playerIsOurs ? undefined : session.speed()}
            progressUpdateInterval={interval(session.duration())}
            audioSession="playback"
            onLoad={session.onLoad}
            onProgress={session.onProgress}
            onBuffer={(event) => session.onBuffer(event.isBuffering)}
            onEnd={session.onEnd}
            onError={session.onError}
          />
        )}
      </Each>
      <View class={`absolute inset-0 transition-opacity duration-200 ${seen() ? "opacity-0" : "opacity-100"}`}>
        <Still
          src={still()}
          title={session.item()?.title ?? ""}
          loading={!session.rolling() && !session.failure()}
          class="flex-1"
        />
      </View>
    </View>
  );
}

/** Milliseconds between two reports: the playhead moves by no more than a point, and never less than four times a second. */
const interval = (duration: number) => Math.round(Math.min(250, Math.max(50, duration)));

/** What holds playback up, what follows it, or why there is none. */
function Centre(props: PlayerParts & { onCard: OnCard }) {
  const { session, commands } = props;
  const slow = signal(false);
  effect(() => {
    const waiting = session.waiting();
    const timer = setTimeout(() => slow.set(waiting), waiting ? 350 : 0);
    return () => clearTimeout(timer);
  });
  const net = () => session.net();
  /** The seconds it still takes, where that is worth a word. */
  const wait = () => {
    const seconds = net()?.wait ?? 0;
    return seconds > 3 ? seconds : null;
  };
  /** The server it is on, whose login may be what is wrong. */
  const server = () => {
    const item = session.item();
    return item && serverOf(item.place);
  };
  /** Nobody gave a login for it yet: where to add the server. */
  const locked = () => {
    const { kind, path } = session.item()?.place ?? {};
    return kind === "url" && !server() && !readAddress(path!)?.username ? serverAt(path!) : null;
  };
  const guest = () => !!locked() || server()?.user === "";
  /** What it would take to play it, when that is known to be missing. */
  const undecoded = () => {
    const { picture, sound } = session.lacking() ?? {};
    const formats = [picture, sound].filter((format) => !!format);
    if (formats.length === 0) return undefined;
    return lines(t("error.undecoded", { format: formats.join(" + ") }), remedy(session));
  };
  const Coming = () => (
    <Text class="pointer-events-none rounded-control bg-band px-2.5 py-1 text-center text-label text-foreground">
      {lines(
        net()?.trouble ? t("player.mending") : t("player.coming", { speed: pace(net()?.speed ?? 0) }),
        wait() !== null ? t("player.fromStart", { time: roughly(wait()!) }) : "",
      )}
    </Text>
  );
  return (
    <>
      <If when={slow() && session.rolling()}>
        <View class="pointer-events-none absolute inset-0 items-center justify-center">
          <View class="rounded-full bg-band p-3">
            <Busy class="size-10" />
          </View>
        </View>
        <If when={net()}>
          <View class="pointer-events-none absolute inset-x-0 top-1/2 mt-12 items-center px-6">
            <Coming />
          </View>
        </If>
      </If>
      <If when={slow() && !session.rolling() && net()}>
        <Card onCard={props.onCard}>
          <Coming />
          <If when={wait() !== null && session.resumed() !== null}>
            <Button icon="rotate-ccw" text={t("action.restart")} onPress={commands.run.restart} />
          </If>
        </Card>
      </If>
      <If when={session.countdown()}>
        {(left) => <Countdown {...props} left={left()} onCard={props.onCard} />}
      </If>
      <If when={session.failure()}>
        {(code) => (
          <View class="absolute inset-0 justify-center bg-background">
            <Failed
              title={session.rolling() ? t("player.brokeOff") : undefined}
              error={guest() ? ofGuest({ code: code() }) : { code: code() }}
              note={code() === "unplayable" ? undecoded() : undefined}
              onRetry={session.retry}
            >
              <If when={code() === "unauthorized" || code() === "certificate" ? locked() : null}>
                {(address) => (
                  <Button
                    text={t("server.add")}
                    icon="server"
                    onPress={() => serverAsk.set({ address: address(), then: session.retry })}
                  />
                )}
              </If>
              <If when={ofServer({ code: code() }) ? server() : null}>
                {(server) => (
                  <Button
                    text={t("server.edit")}
                    icon="server"
                    onPress={() => serverAsk.set({ server: server(), then: session.retry })}
                  />
                )}
              </If>
              <If when={code() === "unplayable" ? extension(session) : null}>
                {(number) => (
                  <Button
                    icon="download"
                    text={t("open.store")}
                    onPress={() => void openUrl(`ms-windows-store://pdp/?ProductId=${number()}`)}
                  />
                )}
              </If>
              <If when={code() === "denied"}>
                <Button icon="settings" text={t("open.settings")} onPress={() => AppSettings.open()} />
              </If>
              <If when={following()}>
                <Button text={t("command.next")} icon="skip-forward" onPress={() => jump(at() + 1)} />
              </If>
            </Failed>
          </View>
        )}
      </If>
    </>
  );
}

/** Three, two, one: the next film. */
function Countdown(props: PlayerParts & { left: number; onCard: OnCard }) {
  const { session } = props;
  return (
    <View class="absolute inset-0">
      <Still src={following() && stillOf(following()!)} title={following()?.title ?? ""} class="absolute inset-0" />
      <View class="absolute inset-0 items-center justify-center bg-black/70">
        <View class="size-24 items-center justify-center rounded-full border-2 border-white/40">
          <Text class="text-display font-bold text-white">{props.left}</Text>
        </View>
      </View>
      <Card onCard={props.onCard}>
        <View class="max-w-full items-center gap-3 rounded-panel bg-film-frame px-5 py-3">
          <Text class="line-clamp-1 text-body text-foreground">
            {t("player.upNext", { title: following()?.title ?? "" })}
          </Text>
          <View class="flex-row gap-2">
            <Button kind="primary" icon="play" text={t("player.playNow")} onPress={session.play} />
            <Button text={t("player.stay")} onPress={session.stay} />
          </View>
        </View>
      </Card>
    </View>
  );
}

/** Why there is nothing to see of a film that plays. */
function Unseen(props: PlayerParts & { format: string; onCard: OnCard }) {
  const { session } = props;
  return (
    <Card onCard={props.onCard}>
      <View
        testID="unseen"
        accessibilityLiveRegion="polite"
        class="max-w-full items-center gap-3 rounded-panel bg-film-frame px-5 py-3"
      >
        <View class="max-w-96 items-center gap-1">
          <Text class="text-center text-body text-foreground">{t("player.unseen", { format: props.format })}</Text>
          <If when={remedy(session)}>
            {(hint) => <Text class="text-center text-label text-muted-foreground">{hint()}</Text>}
          </If>
        </View>
        <View class="flex-row gap-2">
          <Button icon="refresh-cw" text={t("action.retry")} onPress={session.retry} />
          <If when={following()}>
            <Button text={t("command.next")} icon="skip-forward" onPress={() => jump(at() + 1)} />
          </If>
        </View>
      </View>
    </Card>
  );
}

/** A word on what a key or a gesture just did. */
function Said(props: PlayerParts) {
  const { session, stage } = props;
  const now = () =>
    session.held() ? { text: speed(session.speed()), icon: "fast-forward" as const } : stage.note();
  // While it fades, it still says what it said.
  const last = computed<ReturnType<typeof now>>((before) => now() ?? before ?? null);
  return (
    <View
      class="pointer-events-none absolute inset-x-0 items-center"
      style={{ top: TOP + (touch ? safeArea().top : 0) + 16 }}
    >
      <View
        accessibilityLiveRegion="polite"
        class={`h-9 flex-row items-center gap-2 rounded-control bg-band px-3 ${onFilm(now() !== null)}`}
      >
        <If when={last()?.icon}>{(name) => <Icon name={name()} />}</If>
        <Text allowFontScaling={false} class="font-mono text-label text-foreground">
          {last()?.text ?? ""}
        </Text>
      </View>
    </View>
  );
}

/** The queue, at the side of the picture. */
function Drawer(props: PlayerParts) {
  const { stage } = props;
  const open = () => stage.panel() === "queue";
  // Made when it is first asked for, and kept from then on.
  const made = computed<boolean>((before) => before || open());
  return (
    <View
      class={`absolute right-0 w-80 max-w-full border-l border-line bg-background transition duration-150 ease-settle ${
        open() ? "" : "pointer-events-none translate-x-1 opacity-0"
      }`}
      style={{
        top: TOP + (touch ? safeArea().top : 0),
        bottom: BOTTOM + (touch ? safeArea().bottom : 0),
        paddingRight: touch ? safeArea().right : 0,
      }}
      accessibilityElementsHidden={!open()}
    >
      <View class="h-11 flex-row items-center gap-2 pl-4 pr-1.5">
        <Text class="text-heading font-semibold text-foreground">{t("command.queue")}</Text>
        <Text class="flex-1 text-label text-muted-foreground">{countOf(queue().length)}</Text>
        <Button kind="ghost" icon="x" label={t("action.close")} onPress={() => stage.panel.set(null)} />
      </View>
      <If when={made()}>
        <QueueStrip />
      </If>
    </View>
  );
}

/** The keys on keyboards and headphones, and what the system shows of what plays. */
function useMediaKeys(session: Session) {
  effect(() => {
    const media = session.opened()?.media;
    const playing = session.playing() && !session.ended();
    try {
      // The line below the title is the artist's. Where there is none, systems say "unknown" or worse.
      MediaSession.metadata = media ? { title: media.title, artist: whereOf(media.place) } : null;
      MediaSession.playbackState = media ? (playing ? "playing" : "paused") : "none";
    } catch (error) {
      console.warn("no media session", platform.os, error);
    }
  });
  try {
    MediaSession.setActionHandler("play", session.play);
    MediaSession.setActionHandler("pause", session.pause);
    MediaSession.setActionHandler("stop", () => void leave());
  } catch {
    return;
  }
  cleanup(() => {
    MediaSession.metadata = null;
    MediaSession.playbackState = "none";
    for (const action of ["play", "pause", "stop"] as const) MediaSession.setActionHandler(action, null);
  });
}
