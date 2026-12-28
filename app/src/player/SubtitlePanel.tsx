import { type SubtitleFile, Subtitles } from "kadro-native";
import { Picker, Text, View } from "nsh";
import { FileDialog } from "nsh/desktop";
import { t } from "nsh/i18n";
import { touch } from "../nav";
import { attempt } from "../store/actions";
import { change, settings } from "../store/settings";
import { say as explain } from "../store/words";
import { Button } from "../ui/button";
import { Line, Slider } from "../ui/control";
import { say } from "../ui/toast";
import { delayText } from "./commands";
import type { Session } from "./session";
import type { SubtitleState } from "./subtitles";
import { TrackList, type TrackRow } from "./TrackList";

/** Those `Subtitles.byId` takes. */
const FORMATS = ["srt", "ass", "ssa", "vtt", "smi", "sami", "sub", "lrc"];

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

/** Where they are, and what they are. */
function noteOf(file: SubtitleFile): string | undefined {
  if (!file.inside) return file.label ? file.name : undefined;
  if (!file.readable) return `${file.name} · ${t("player.noPictures")}`;
  return `${t(file.forced ? "player.forced" : "player.inside")} · ${file.name}`;
}

export function SubtitlePanel(props: { session: Session; subtitles: SubtitleState }) {
  const { session, subtitles } = props;
  const rows = (): TrackRow[] => [
    { key: "", text: t("player.noSubtitles"), on: !subtitles.track(), run: () => void subtitles.choose("") },
    ...subtitles.files().map((file) => ({
      key: file.id,
      text: subtitles.nameOf(file),
      note: noteOf(file),
      on: subtitles.track()?.id === file.id,
      disabled: !file.readable,
      run: () => void subtitles.choose(file.id),
    })),
  ];
  return (
    <View class="min-h-0 shrink gap-3">
      <TrackList label={t("settings.subtitles")} rows={rows()} />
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
