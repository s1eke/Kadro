// The controls: a band along the top with the way back, one along the bottom
// with the seek bar and the buttons. They come and go together.
import { type JSX, safeArea, Text, View, windowSize } from "nsh";
import { TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { root, roomy, touch } from "../nav";
import { clock, pace, speed } from "../store/format";
import { settings } from "../store/settings";
import { Button, Trigger } from "../ui/button";
import { Slider } from "../ui/control";
import { Icon } from "../ui/icon";
import { Menu } from "../ui/menu";
import { Panel } from "../ui/panel";
import type { Commands } from "./commands";
import { type Command, keyFor } from "./keys";
import { QueueStrip } from "./QueuePanel";
import { at, following, queue } from "./queue";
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

/** How high the bands are, without what the system keeps for itself. */
export const TOP = 52;
export const BOTTOM = touch ? 104 : 88;

/** Shown and hidden with the rest. */
export const fade = (shown: boolean) =>
  `transition-opacity ease-settle ${shown ? "opacity-100 duration-150" : "pointer-events-none opacity-0 duration-250"}`;

/** From the sides, which a phone on its side has cut-outs and round corners at. The same at both. */
const edges = () => {
  const least = touch || windowSize().width < 640 ? 16 : 28;
  return { paddingHorizontal: touch ? Math.max(least, safeArea().left, safeArea().right) : least };
};

export function UpperBand(props: PlayerParts & { title: string }) {
  const { session, stage } = props;
  const row = () => (
    <View class="h-full min-w-0 flex-1 flex-row items-center gap-3" style={edges()}>
      <Button
        kind="ghost"
        icon={touch ? "chevron-down" : "arrow-left"}
        label={t("action.back")}
        keys="escape"
        class="-ml-2"
        onPress={() => root.pop()}
      />
      <Text role="header" class="line-clamp-1 min-w-0 shrink text-heading font-semibold text-foreground">
        {props.title}
      </Text>
      <If when={queue().length > 1}>
        <Text allowFontScaling={false} class="font-mono text-code text-muted-foreground">
          {`${at() + 1}/${queue().length}`}
        </Text>
      </If>
      <View class="flex-1" />
      <CloudState session={session} />
      <If when={touch}>
        <More {...props} />
      </If>
    </View>
  );
  return (
    <View
      class={`absolute inset-x-0 top-0 bg-band ${fade(stage.shown())}`}
      style={{ paddingTop: touch ? safeArea().top : 0 }}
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
        <Text allowFontScaling={false} class="font-mono text-code text-cloud">
          {(net()?.speed ?? 0) > 0 ? pace(net()!.speed) : ""}
        </Text>
      </View>
    </If>
  );
}

export function LowerBand(props: PlayerParts) {
  const { session, stage, commands, sounds, subtitles } = props;
  const wide = () => windowSize().width;
  /** What its panel is for. */
  const tracks = () => t(sounds.tracks().length > 1 ? "player.tracks" : "settings.subtitles");
  const Tool = (tool: { command: Command; icon: Parameters<typeof Icon>[0]["name"]; disabled?: boolean; on?: boolean }) => (
    <Button
      kind="ghost"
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
      class={`absolute inset-x-0 bottom-0 bg-band ${fade(stage.shown() && !session.failure())}`}
      style={{ ...edges(), paddingBottom: safeArea().bottom }}
    >
      <SeekBar session={session} stage={stage} />
      <View class={`flex-row items-center gap-1 ${touch ? "h-14" : "h-13 pb-1"}`}>
        <If when={!touch}>
          <View class="-ml-2 flex-row items-center gap-1">
            <Button
              testID="play"
              kind="ghost"
              size="lg"
              icon={session.playing() && !session.ended() ? "pause" : session.ended() ? "rotate-ccw" : "play"}
              label={t(session.playing() && !session.ended() ? "player.pause" : "action.play")}
              keys={keyFor("toggle")}
              onPress={commands.run.toggle}
            />
            <If when={queue().length > 1 && wide() >= 560}>
              <Tool command="previous" icon="skip-back" disabled={at() === 0} />
              <Tool command="next" icon="skip-forward" disabled={!following()} />
            </If>
            <If when={wide() >= 640}>
              <Tool command="back" icon="rewind" />
              <Tool command="ahead" icon="fast-forward" />
            </If>
            <If when={wide() >= 500}>
              <Volume commands={commands} slider={wide() >= 820} />
            </If>
          </View>
        </If>
        <Text allowFontScaling={false} class={`font-mono text-label text-foreground ${touch ? "" : "ml-2"}`}>
          {clock(session.scrub() ?? session.time(), session.duration())}
          <Text class="text-muted-foreground">{` / ${clock(session.duration() || null)}`}</Text>
        </Text>
        <If when={session.loop()}>
          <Button
            size="sm"
            icon="repeat"
            text={t("command.loopOff")}
            class="ml-3"
            onPress={commands.run.loopOff}
          />
        </If>
        <View class="flex-1" />
        <Panel
          open={stage.panel() === "speed"}
          onChange={(open) => stage.panel.set(open ? "speed" : null)}
          title={t("keys.speed")}
          placement="top"
          trigger={
            <Trigger
              testID="speed-open"
              kind="ghost"
              text={speed(session.speed())}
              label={t("keys.speed")}
              on={session.rate() !== 1}
              class="px-2 font-mono"
            />
          }
        >
          <SpeedPanel session={session} commands={commands} />
        </Panel>
        <Panel
          open={stage.panel() === "subtitles"}
          onChange={(open) => stage.panel.set(open ? "subtitles" : null)}
          title={tracks()}
          placement="top"
          trigger={
            <Trigger
              testID="subtitles-open"
              kind="ghost"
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
              trigger={<Trigger kind="ghost" icon="list-video" label={t("command.queue")} />}
            >
              <View class="-mx-4 h-[420px] shrink">
                <QueueStrip />
              </View>
            </Panel>
          </If>
        </If>
        <If when={!touch}>
          <More {...props} />
          <Tool command="fullScreen" icon={stage.full() ? "minimize" : "maximize"} />
        </If>
        <If when={touch}>
          <Button
            kind="ghost"
            icon="rotate-cw-square"
            label={t("player.rotate")}
            onPress={() => stage.turned.set(!stage.turned())}
          />
        </If>
      </View>
    </View>
  );
}

/** Its menu holds the controls open. */
function More(props: PlayerParts): JSX.Element {
  return (
    <Menu
      placement={touch ? "bottom" : "top"}
      align="end"
      trigger={<Trigger kind="ghost" icon="ellipsis" label={t("action.more")} />}
      entries={() => props.commands.more()}
    />
  );
}

function Volume(props: { commands: Commands; slider: boolean }) {
  const silent = () => settings.muted() || settings.volume() === 0;
  return (
    <View class="flex-row items-center">
      <Button
        kind="ghost"
        icon={silent() ? "volume-x" : settings.volume() < 0.5 ? "volume-1" : "volume-2"}
        label={t("command.mute")}
        keys={keyFor("mute")}
        onPress={props.commands.run.mute}
      />
      <If when={props.slider}>
        <Slider
          class="w-20"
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

/** Phones: what a thumb finds without looking. */
export function ThumbControls(props: PlayerParts) {
  const { session, stage, commands } = props;
  const big = "rounded-full bg-band items-center justify-center active:bg-secondary";
  return (
    <View class={`pointer-events-box-none absolute inset-0 flex-row items-center justify-center gap-9 ${fade(stage.shown())}`}>
      <View role="button" accessibilityLabel={t("command.back")} class={`${big} size-14`} onPress={commands.run.back}>
        <Icon name="rewind" />
      </View>
      <View
        testID="play"
        role="button"
        accessibilityLabel={t(session.playing() ? "player.pause" : "action.play")}
        class={`${big} size-18`}
        onPress={commands.run.toggle}
      >
        <Icon name={session.playing() && !session.ended() ? "pause" : session.ended() ? "rotate-ccw" : "play"} class="size-8" />
      </View>
      <View role="button" accessibilityLabel={t("command.ahead")} class={`${big} size-14`} onPress={commands.run.ahead}>
        <Icon name="fast-forward" />
      </View>
    </View>
  );
}
