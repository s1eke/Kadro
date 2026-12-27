import { Subtitles } from "kadro-native";
import { type Bounds, Picker, Scroll, type ScrollRef, Text, View } from "nsh";
import { FileDialog } from "nsh/desktop";
import { t } from "nsh/i18n";
import { touch } from "../nav";
import { attempt } from "../store/actions";
import { change, settings } from "../store/settings";
import { say as explain } from "../store/words";
import { Button, RING } from "../ui/button";
import { Line, Slider } from "../ui/control";
import { Icon } from "../ui/icon";
import { say } from "../ui/toast";
import { delayText } from "./commands";
import type { Session } from "./session";
import { calledOf, type SubtitleState } from "./subtitles";

const FORMATS = ["srt", "ass", "ssa", "vtt", "sub", "smi", "sami", "lrc", "ttml", "dfxp", "xml", "txt"];

/** Asks for a subtitle file on this device. */
export async function pickSubtitle(subtitles: SubtitleState) {
  if (touch) {
    // A phone lets no app go back to a file by itself: Kadro keeps the text.
    const [picked] = (await attempt(() => Picker.pickFiles({ maxSize: 24 * 1024 * 1024 }))) ?? [];
    if (!picked) return;
    const text = await picked.file?.bytes();
    const file = text ? await attempt(() => Subtitles.keep(picked.name, text)) : null;
    if (file !== undefined && !(await subtitles.take(file))) say(t("player.notSubtitles"), { bad: true });
    return;
  }
  const [path] = await FileDialog.openFiles({
    title: t("player.chooseFile"),
    filters: [{ name: t("settings.subtitles"), extensions: FORMATS }],
  });
  if (path && !(await subtitles.add(path))) say(t("player.notSubtitles"), { bad: true });
}

export function SubtitlePanel(props: { session: Session; subtitles: SubtitleState }) {
  const { session, subtitles } = props;
  let list: ScrollRef | undefined;
  /** How high the list is, and where in it the chosen one is. */
  let room = 0;
  let chosen: Bounds | undefined;
  let brought = false;
  /** When the panel opens the chosen one is in view. After that the list stays where it is. */
  const bring = () => {
    if (brought || !chosen || room === 0) return;
    brought = true;
    const { origin, size } = chosen;
    if (origin.y + size.height > room) list?.scrollTo({ y: origin.y - (room - size.height) / 2, animated: false });
  };
  return (
    <View class="min-h-0 shrink gap-3">
      <Scroll
        ref={(node) => (list = node)}
        class="max-h-52 min-h-20 shrink grow-0"
        onLayout={({ bounds }) => {
          room = bounds.size.height;
          bring();
        }}
      >
        <View role="radiogroup" accessibilityLabel={t("settings.subtitles")} class="gap-0.5">
          <Choice text={t("player.noSubtitles")} on={!subtitles.track()} onPress={() => void subtitles.choose("")} />
          <Each of={subtitles.files()} key={(file) => file.id}>
            {(file) => (
              <Choice
                text={calledOf(file())}
                note={file().label ? file().name : undefined}
                on={subtitles.track()?.id === file().id}
                onPlace={(bounds) => {
                  chosen = bounds;
                  bring();
                }}
                onPress={() => void subtitles.choose(file().id)}
              />
            )}
          </Each>
        </View>
      </Scroll>
      <If when={subtitles.failure()}>
        {(code) => (
          <Text role="alert" class="text-label text-destructive">
            {code() === "empty" ? t("player.noText") : code() === "pictures" ? t("player.noPictures") : explain(code())}
          </Text>
        )}
      </If>
      <Button icon="folder-open" text={t("player.chooseFile")} onPress={() => void pickSubtitle(subtitles)} />
      <View class="border-t border-line pt-1">
        <Line title={t("player.timing")} note={delayText(session.delay())}>
          <View class="flex-row items-center gap-1">
            <If when={session.delay() !== 0}>
              <Button
                kind="ghost"
                icon="rotate-ccw"
                label={t("command.subtitlesInTime")}
                keys="/"
                onPress={() => session.setDelay(0)}
              />
            </If>
            <Button
              icon="minus"
              label={t("command.subtitlesEarlier")}
              keys=","
              onPress={() => session.setDelay(session.delay() - 0.5)}
            />
            <Button
              icon="plus"
              label={t("command.subtitlesLater")}
              keys="."
              onPress={() => session.setDelay(session.delay() + 0.5)}
            />
          </View>
        </Line>
        <Line title={t("subtitle.size")}>
          <Slider
            label={t("subtitle.size")}
            class="w-36"
            value={settings.subtitleSize()}
            min={0.6}
            max={2}
            step={0.05}
            onChange={(value) => change("subtitleSize", value)}
          />
        </Line>
      </View>
    </View>
  );
}

function Choice(props: {
  text: string;
  note?: string;
  on: boolean;
  /** It is the chosen one, and laid out. */
  onPlace?: (bounds: Bounds) => void;
  onPress: () => void;
}) {
  return (
    <View
      onLayout={({ bounds }) => {
        if (props.on) props.onPlace?.(bounds);
      }}
      role="radio"
      accessibilityLabel={props.text}
      accessibilityState={{ checked: props.on }}
      class={`min-h-(--control) flex-row items-center gap-2 rounded-control px-2 py-1 hover:bg-hover active:bg-press ${RING}`}
      onPress={() => props.onPress()}
    >
      <View class="w-4">
        <If when={props.on}>
          <Icon name="check" class="size-4" />
        </If>
      </View>
      <View class="min-w-0 flex-1">
        <Text class={`line-clamp-1 text-body text-popover-foreground ${props.on ? "font-medium" : ""}`}>{props.text}</Text>
        <If when={props.note}>
          <Text class="line-clamp-1 text-label text-muted-foreground">{props.note}</Text>
        </If>
      </View>
    </View>
  );
}
