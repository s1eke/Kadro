// The dark room: the picture on the whole window, the rest over it only while it is needed.
import { Subtitles } from "kadro-native";
import { cleanup, computed, effect, keymap, MediaSession, platform, signal, untracked, Video, View, windowSize } from "nsh";
import { NavPage } from "nsh/base";
import { t } from "nsh/i18n";
import { roomy, touch } from "../nav";
import { clock } from "../store/format";
import { keyOf, started, stillOf } from "../store/library";
import { type Dropped, filesOf, playDropped } from "../store/open";
import { whereOf } from "../store/places";
import { settings } from "../store/settings";
import { flying } from "../ui/flight";
import { ContextMenu } from "../ui/menu";
import { CLEARS, MS } from "../ui/motion";
import { Still } from "../ui/picture";
import { clearInPlayer, say, TALL } from "../ui/toast";
import { beforeClosing } from "../ui/window";
import { Broken } from "./Broken";
import { Unseen, Waits } from "./Cards";
import { Grounds, LowerBand, type PlayerParts, ThumbControls, UpperBand } from "./Controls";
import { Countdown } from "./Countdown";
import { clearOf, CueLayer, isLow, standing, twoLines } from "./Cues";
import { createCommands, inPlayer } from "./commands";
import { above, bottom, cleared, kept, low, PLAY, TOP } from "./edges";
import { besideFacts, FilmFacts } from "./FilmFacts";
import { KEYS } from "./keys";
import { lines, remedy } from "./lacks";
import { around, fitted } from "./picture";
import { QueuePanel } from "./QueuePanel";
import { current, leave, origin, playerShown, setsOut, useNews } from "./queue";
import { createSession, playerIsOurs, type Session } from "./session";
import { createSounds } from "./sounds";
import { createStage } from "./stage";
import { createSubtitles } from "./subtitles";
import { Surface } from "./Surface";
import { Word } from "./Word";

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
  useNews();
  const arrival = useArrival(session);

  // Where it goes on, and the way back to the start: once it does, and as long as it is this film.
  let takeBack: (() => void) | undefined;
  effect(() => {
    const from = session.resumed();
    if (from === null || !session.rolling()) return;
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
  /** How high the card over the controls is, while there is one, and the one with the facts. */
  const card = signal(0);
  const facts = signal(0);
  /** How far up the lower edge is covered while the controls are there, or that card over them. */
  const edge = () => (card() > 0 ? above() + card() + 12 : cleared());
  /** What of the edges is covered now. */
  const covered = () => {
    const shown = stage.shown();
    return { above: shown ? TOP + kept().top + 8 : 0, below: shown || card() > 0 ? edge() : kept().bottom };
  };
  /**
   * How far up two lines of subtitles reach then, if there are any at all. What makes way for them does not wait for the
   * lines, or it would move with each.
   */
  const spoken = () => (subtitles.track() ? twoLines(picture(), room(), edge()) : 0);
  /** How far up the lower edge is taken, by whatever is there. */
  const taken = () => Math.max(bottom() + kept().bottom, card() > 0 ? above() + card() : 0, spoken());
  /** How far the round buttons go up on a phone on its side: above a card, or above the lines. */
  const up = () => {
    const below = card() > 0 ? above() + card() : spoken();
    if (!low() || below === 0) return 0;
    const middle = windowSize().height / 2;
    return Math.max(0, Math.min(below + 8 + PLAY / 2 - middle, middle - PLAY / 2 - TOP - kept().top));
  };
  /** Messages stand over the controls, there or not, and over the subtitles as they are with them. */
  const clear = (from: number, ms: number) => {
    // There the button that plays would be under them: they stand beneath the title, and beside the facts.
    if (low()) return { down: TOP + kept().top + 8, left: facts() > 0 ? besideFacts() : 0 };
    const under = kept().bottom;
    // Without a card it is the time that is pointed at on the seek bar.
    const least = Math.max(from, bottom() + (card() > 0 ? 24 + card() + 8 : touch ? 16 : 40));
    const lines = subtitles.ahead(ms / 1000, isLow).flatMap((cues) => standing(cues, picture(), room(), edge()));
    return { up: Math.max(least, Math.min(clearOf(lines, under + least, TALL), windowSize().height - TALL) - under) };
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
        takeBack?.();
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
          <Picture session={session} arrival={arrival} />
        </View>
        <If when={!stillIn(session)}>
          {/* Nothing tells its shape: the ground has none that would have to change. */}
          <View class={`pointer-events-none absolute inset-0 ${CLEARS} ${arrival.seen() ? "opacity-0" : ""}`}>
            <Still
              src={null}
              // The one that its card has, or the colour would change when its server tells another.
              title={filmIn(session)?.title ?? ""}
              loading={!session.rolling() && !session.failure()}
              plain
              class="flex-1"
            />
          </View>
        </If>
        <Grounds {...parts} />
        <Countdown {...parts} />
        <CueLayer
          cues={subtitles.shown()}
          coming={subtitles.coming()}
          picture={picture()}
          room={room()}
          covered={covered()}
        />
        <If when={stage.facts()}>
          <FilmFacts {...parts} under={taken()} onHeight={facts.set} />
        </If>
        <Waits {...parts} up={up()} onCard={card.set} />
        <Unseen {...parts} onCard={card.set} />
        <If when={session.failure()}>{(code) => <Broken session={session} code={code()} />}</If>
        <If when={touch && !session.failure() && session.countdown() === null}>
          <ThumbControls {...parts} up={up()} />
        </If>
        <Word {...parts} facts={facts()} />
        <If when={roomy()}>
          <QueuePanel {...parts} />
        </If>
        <UpperBand {...parts} title={title()} />
        <LowerBand {...parts} />
      </View>
    </NavPage>
  );
}

/** The film that is on. While the page is made, the session has not taken it up yet. */
const filmIn = (session: Session) => session.item() ?? current();

/** What is known of its picture. */
function stillIn(session: Session) {
  const item = filmIn(session);
  return item ? stillOf({ ...item, media: session.opened()?.media ?? item.media }) : null;
}

/** When the film takes over from what is known of it. */
function useArrival(session: Session) {
  /**
   * The still is where it belongs. A film that is in before that would be seen beside it: it is put in while the still
   * grows, so it does not grow with it. Phones move the two as one.
   */
  const landed = signal(touch || !untracked(setsOut));
  let landing: ReturnType<typeof setTimeout> | undefined;
  // Its way begins with the first frame, and until that is drawn some time may pass.
  const first = requestAnimationFrame(() => (landing = setTimeout(() => landed.set(true), MS.come)));
  cleanup(() => {
    cancelAnimationFrame(first);
    clearTimeout(landing);
  });
  /** The film's own picture is there. */
  const seen = () => landed() && session.rolling() && session.pictured() && !session.lacking()?.picture;
  return { landed, seen };
}

/**
 * The picture, and until there is one what is known of it. While it flies in from a list, NSH has it over what stands
 * beside it, and what it flies out of too, then puts them back, or before that if they get another style. On Android a
 * film that is moved so loses its surface, and often shows nothing after. So nothing stands beside it, what it is in is
 * large enough for the way, and its own style stays as it is.
 */
function Picture(props: { session: Session; arrival: ReturnType<typeof useArrival> }) {
  const { session } = props;
  const { landed, seen } = props.arrival;
  const still = () => stillIn(session);
  const film = () => filmIn(session);
  return (
    <View {...flying(film() ? keyOf(film()!.place) : undefined)} class="flex-1 bg-black">
      <Each of={session.opened() ? [session.opened()!] : []} key={(opened) => opened.src}>
        {(opened) => (
          <Video
            testID="video"
            ref={session.attach}
            class={`absolute inset-0 object-contain ${landed() ? "" : "opacity-0"}`}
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
      <View class={`absolute inset-0 ${CLEARS} ${seen() ? "opacity-0" : "opacity-100"}`}>
        <Still leads src={still()} title={film()?.title ?? ""} plain class="flex-1" />
      </View>
    </View>
  );
}

/** Milliseconds between two reports: the playhead moves by no more than a point, and never less than four times a second. */
const interval = (duration: number) => Math.round(Math.min(250, Math.max(50, duration)));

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
