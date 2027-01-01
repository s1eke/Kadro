// The controls, on the picture itself: the way back and the title along the top, the seek bar and the buttons along the
// bottom. They come and go together.
import { effect, type JSX, Text, View, windowSize } from "nsh";
import { TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { roomy, touch } from "../nav";
import { clock, pace, speed } from "../store/format";
import { settings } from "../store/settings";
import { Button, Trigger } from "../ui/button";
import { Slider } from "../ui/control";
import { Icon, type IconName } from "../ui/icon";
import { Menu } from "../ui/menu";
import { onFilm } from "../ui/motion";
import { Panel } from "../ui/panel";
import type { Commands } from "./commands";
import { kept, low, TOP } from "./edges";
import { edge, fitting } from "./fits";
import { type Command, keyFor } from "./keys";
import { Middle, thumbs } from "./Middle";
import { QueueStrip } from "./QueuePanel";
import { at, following, leave, queue } from "./queue";
import { SeekBar } from "./SeekBar";
import type { Session } from "./session";
import type { SoundState } from "./sounds";
import { SpeedPanel } from "./SpeedPanel";
import type { Stage } from "./stage";
import type { SubtitleState } from "./subtitles";
import { TracksPanel } from "./TracksPanel";

export interface PlayerParts {
  session: Session;
  stage: Stage;
  commands: Commands;
  sounds: SoundState;
  subtitles: SubtitleState;
}

/** From the sides, which a phone on its side has cut-outs and round corners at. The same at both. */
const edges = () => ({
  paddingHorizontal: touch ? Math.max(16, kept().left, kept().right) : edge(windowSize().width),
});

/** How dark it is on the way in from an edge, up to where nothing darkens it any more. */
const DARK = [[0, 0.78], [0.36, 0.6], [0.46, 0.56], [0.56, 0.46], [0.68, 0.3], [0.8, 0.14], [0.9, 0.04], [1, 0]] as const;
const dark = (angle: number, height: number, kept: number) => ({
  height: height + kept,
  backgroundImage: `linear-gradient(${angle}deg, ${DARK.map(([at, black]) => `rgba(0,0,0,${black}) ${Math.round(kept + at * height)}px`).join(", ")})`,
});

const shownBelow = ({ session, stage }: PlayerParts) => stage.shown() && !session.failure();

/** Beneath them the picture gets dark enough for white words on white. It does so over a long way: no edge is to be seen. */
export function Grounds(props: PlayerParts) {
  return (
    <>
      <View
        class={`absolute inset-x-0 top-0 ${onFilm(props.stage.shown())} pointer-events-none`}
        style={dark(180, 130, kept().top)}
      />
      <View
        class={`absolute inset-x-0 bottom-0 ${onFilm(shownBelow(props))} pointer-events-none`}
        style={dark(0, 190, kept().bottom)}
      />
    </>
  );
}

/** With a mouse one aims at them from the film: they are a little larger than elsewhere. */
const TOOL = touch ? ({ size: "md", class: "" } as const) : ({ size: "lg", class: "size-9" } as const);
/** The icon at the end of a row stands on the edge, and the ground around it reaches over. */
const OVER = touch ? { left: "-ml-3", right: "-mr-3" } : { left: "-ml-2", right: "-mr-2" };
/** Small words beside the title and the time. */
const ASIDE = "text-white/75";

export function UpperBand(props: PlayerParts & { title: string }) {
  const { session, stage } = props;
  const row = () => (
    <View class="h-full min-w-0 flex-1 flex-row items-center gap-2" style={edges()}>
      <Button
        kind="bare"
        size={TOOL.size}
        icon={touch ? "chevron-down" : "arrow-left"}
        label={t("action.back")}
        keys="escape"
        class={`${OVER.left} ${TOOL.class}`}
        onPress={() => void leave()}
      />
      <Text role="header" class="line-clamp-1 min-w-0 shrink text-heading font-semibold text-white">
        {props.title}
      </Text>
      <If when={queue().length > 1}>
        <Text allowFontScaling={false} class={`font-mono text-code ${ASIDE}`}>
          {`${at() + 1}/${queue().length}`}
        </Text>
      </If>
      <View class="flex-1" />
      <CloudState session={session} />
      <If when={touch}>
        <View class={OVER.right}>
          <More {...props} />
        </View>
      </If>
    </View>
  );
  return (
    <View
      class={`absolute inset-x-0 top-0 ${onFilm(stage.shown(), "-translate-y-2")}`}
      style={{ paddingTop: kept().top }}
    >
      <If when={!touch} else={<View style={{ height: TOP }}>{row()}</View>}>
        <TitleBar class="h-13">{row()}</TitleBar>
      </If>
    </View>
  );
}

/** How a video from the network comes in. */
function CloudState(props: { session: Session }) {
  const { session } = props;
  const net = () => session.net();
  return (
    <If when={session.opened()?.cached ? net() : null}>
      <View class="flex-row items-center gap-1.5">
        <Icon name={net()?.trouble ? "cloud-off" : "cloud"} class="size-3.5 tint-cloud" />
        <Text allowFontScaling={false} class={`font-mono text-code ${ASIDE}`}>
          {(net()?.speed ?? 0) > 0 ? pace(net()!.speed) : ""}
        </Text>
      </View>
    </If>
  );
}

export function LowerBand(props: PlayerParts) {
  const { session, stage, commands, sounds, subtitles } = props;
  const length = () => clock(session.duration() || null);
  const row = () =>
    fitting(windowSize().width, { others: queue().length > 1, loop: !!session.loop(), digits: length().length });
  // A panel whose button goes has nothing to hang on. Open all the same, it would hold the controls, and take Back.
  effect(() => {
    const name = stage.panel();
    const gone = name === "speed" ? !touch && !row().speed : name === "queue" && !roomy() && queue().length < 2;
    if (gone) queueMicrotask(() => stage.panel.set(null));
  });
  /** What its panel is for. */
  const tracks = () => t(sounds.tracks().length > 1 ? "player.tracks" : "settings.subtitles");
  const Tool = (tool: { command: Command; icon: IconName; disabled?: boolean; on?: boolean }) => (
    <Button
      kind="bare"
      {...TOOL}
      icon={tool.icon}
      label={t(`command.${tool.command}`)}
      keys={keyFor(tool.command)}
      disabled={tool.disabled}
      on={tool.on}
      onPress={commands.run[tool.command]}
    />
  );
  return (
    <View
      class={`absolute inset-x-0 bottom-0 ${onFilm(shownBelow(props), "translate-y-2")}`}
      style={{ ...edges(), paddingBottom: kept().bottom }}
    >
      <SeekBar session={session} stage={stage} />
      <View
        class={`flex-row items-center ${OVER.right} ${touch ? `${low() ? "h-11" : "h-14"} gap-1` : `mb-3 h-13 ${OVER.left} ${row().speed ? "gap-1" : "gap-0.5"}`}`}
      >
        <If when={!touch}>
          <Volume commands={commands} slider={row().slider} />
        </If>
        <Text
          testID="time"
          allowFontScaling={false}
          class={`font-mono text-label text-white ${touch ? "" : row().slider ? "ml-3" : row().speed ? "ml-1" : "ml-1.5"}`}
        >
          {clock(session.scrub() ?? session.time(), session.duration())}
          <If when={touch || row().total}>
            <Text class={ASIDE}>{` / ${length()}`}</Text>
          </If>
        </Text>
        <If when={!touch}>
          <View class="pointer-events-box-none absolute inset-0 flex-row items-center justify-center gap-2">
            <If when={row().around}>
              <Tool command="previous" icon="skip-back" disabled={at() === 0} />
            </If>
            <If when={row().skip}>
              <Tool command="back" icon="rewind" />
            </If>
            <Play commands={commands} class="mx-1" />
            <If when={row().skip}>
              <Tool command="ahead" icon="fast-forward" />
            </If>
            <If when={row().around}>
              <Tool command="next" icon="skip-forward" disabled={!following()} />
            </If>
          </View>
        </If>
        <View class="flex-1" />
        <If when={session.loop() && (touch || row().speed)}>
          <Tool command="loopOff" icon="repeat" on />
        </If>
        <If when={touch || row().speed}>
          <Panel
            open={stage.panel() === "speed"}
            onChange={(open) => stage.panel.set(open ? "speed" : null)}
            title={t("keys.speed")}
            placement="top"
            trigger={
              <Trigger
                testID="speed-open"
                kind="bare"
                text={speed(session.speed())}
                label={t("keys.speed")}
                on={session.rate() !== 1}
                // As wide for every speed, or its panel would move with it.
                class={`w-14 px-0 font-mono text-label ${touch ? "" : "h-9"}`}
              />
            }
          >
            <SpeedPanel session={session} commands={commands} />
          </Panel>
        </If>
        <Panel
          open={stage.panel() === "subtitles"}
          onChange={(open) => stage.panel.set(open ? "subtitles" : null)}
          title={tracks()}
          placement="top"
          align="end"
          trigger={
            <Trigger
              testID="subtitles-open"
              kind="bare"
              {...TOOL}
              icon={subtitles.track() ? "captions" : "captions-off"}
              label={tracks()}
            />
          }
        >
          <TracksPanel {...props} />
        </Panel>
        <If when={queue().length > 1}>
          <If when={!roomy()} else={<Tool command="queue" icon="list-video" on={stage.panel() === "queue"} />}>
            <Panel
              open={stage.panel() === "queue"}
              onChange={(open) => stage.panel.set(open ? "queue" : null)}
              title={t("command.queue")}
              trigger={<Trigger kind="bare" {...TOOL} icon="list-video" label={t("command.queue")} />}
            >
              <View class="-mx-4 h-[420px] shrink">
                <QueueStrip session={session} shown={stage.panel() === "queue"} />
              </View>
            </Panel>
          </If>
        </If>
        <If when={!touch}>
          <More {...props} speed={!row().speed} />
          <Tool command="fullScreen" icon={stage.full() ? "minimize" : "maximize"} />
        </If>
        <If when={touch}>
          <Button
            kind="bare"
            icon="rotate-cw-square"
            label={t("player.rotate")}
            onPress={() => stage.turned.set(!stage.turned())}
          />
        </If>
      </View>
    </View>
  );
}

/** The one that plays and pauses. */
function Play(props: { commands: Commands; class?: string }) {
  const now = () => props.commands.playButton();
  return (
    <Button
      testID="play"
      kind="white"
      size="xl"
      icon={now().icon}
      label={now().label}
      keys={keyFor("toggle")}
      class={props.class}
      onPress={props.commands.run.toggle}
    />
  );
}

/** Its menu holds the controls open. `speed`: where that has no button of its own. */
function More(props: PlayerParts & { speed?: boolean }): JSX.Element {
  return (
    <Menu
      placement={touch ? "bottom" : "top"}
      align="end"
      trigger={<Trigger kind="bare" {...TOOL} icon="ellipsis" label={t("action.more")} />}
      entries={() => [props.speed && props.commands.pace(), ...props.commands.more()]}
      onOpen={props.stage.menu.set}
    />
  );
}

function Volume(props: { commands: Commands; slider: boolean }) {
  const silent = () => settings.muted() || settings.volume() === 0;
  return (
    <View class="flex-row items-center">
      <Button
        kind="bare"
        {...TOOL}
        icon={silent() ? "volume-x" : settings.volume() < 0.5 ? "volume-1" : "volume-2"}
        label={t("command.mute")}
        keys={keyFor("mute")}
        onPress={props.commands.run.mute}
      />
      <If when={props.slider}>
        <Slider
          testID="volume"
          quiet
          class="ml-1 w-20"
          label={t("player.volumeLabel")}
          value={silent() ? 0 : settings.volume()}
          min={0}
          max={1}
          onChange={(value) => props.commands.setVolume(value)}
        />
      </If>
    </View>
  );
}

/** Phones: what a thumb finds without looking. `up` is how far above the middle. */
export function ThumbControls(props: PlayerParts & { up: number }) {
  const { stage, commands } = props;
  /** On a phone on its side the facts lie where one of them is. */
  const beside = () => onFilm(!(low() && stage.facts()));
  return (
    <Middle
      up={props.up}
      class={`pointer-events-box-none flex-row items-center justify-center gap-9 ${onFilm(thumbs(props))}`}
    >
      <View class={beside()}>
        <Button kind="shade" size="lg" icon="rewind" label={t("command.back")} onPress={commands.run.back} />
      </View>
      {/* Seen on white too. */}
      <Play commands={commands} class="shadow-[0_0_20px_rgba(0,0,0,0.35)]" />
      <View class={beside()}>
        <Button kind="shade" size="lg" icon="fast-forward" label={t("command.ahead")} onPress={commands.run.ahead} />
      </View>
    </Middle>
  );
}
