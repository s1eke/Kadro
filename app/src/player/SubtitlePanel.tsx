import { type SubtitleFile, Subtitles } from "kadro-native";
import { cleanup, Picker, platform, Text, View } from "nsh";
import { FileDialog } from "nsh/desktop";
import { t } from "nsh/i18n";
import { touch } from "../nav";
import { change, settings } from "../store/settings";
import { codeOf, say as explain } from "../store/words";
import { Button } from "../ui/button";
import { Line, Slider } from "../ui/control";
import { delayText } from "./commands";
import type { Session } from "./session";
import type { SubtitleState } from "./subtitles";
import { TrackList, type TrackRow } from "./TrackList";

/** Those `Subtitles.byId` takes. */
const FORMATS = ["srt", "ass", "ssa", "vtt", "smi", "sami", "sub", "lrc"];

/** What the user picks on a phone, with its name. */
async function pickOnPhone(session: Session) {
  // NSH's picker shows no storage of the device on Android 10, and starts elsewhere than at the film.
  if (platform.os === "android") return Subtitles.chooseBeside(session.opened()?.media.place ?? null);
  const [picked] = await Picker.pickFiles({ maxSize: 24 * 1024 * 1024 });
  return picked && { name: picked.name, data: await picked.file?.bytes() };
}

/** The subtitle file the user picks on this device: `null` for one that is none, `undefined` when they went back. */
async function pickFile(session: Session): Promise<SubtitleFile | null | undefined> {
  if (touch) {
    const picked = await pickOnPhone(session);
    if (!picked) return undefined;
    // A phone lets no app go back to a file by itself: Kadro keeps the text.
    return picked.data ? Subtitles.keep(picked.name, picked.data) : null;
  }
  const [path] = await FileDialog.openFiles({
    title: t("player.chooseFile"),
    filters: [{ name: t("settings.subtitles"), extensions: FORMATS }],
  });
  return path ? Subtitles.byId(`file:${path}`) : undefined;
}

/** Asks for a subtitle file. The panel tells what is wrong with it: on phones it covers what `say` says. */
async function pickSubtitle(session: Session, subtitles: SubtitleState) {
  try {
    const file = await pickFile(session);
    if (file) await subtitles.take(file);
    else if (file === null) subtitles.failure.set("notSubtitles");
  } catch (error) {
    if (!codeOf(error)) console.warn(error);
    subtitles.failure.set(codeOf(error) ?? "other");
  }
}

/** What is wrong with the last file that was chosen. */
function wrong(code: string): string {
  if (code === "notSubtitles") return t("player.notSubtitles");
  if (code === "empty") return t("player.noText");
  return code === "pictures" ? t("player.noPictures") : explain(code);
}

/** Where they are, and what they are. */
function noteOf(file: SubtitleFile): string | undefined {
  if (!file.inside) return file.label ? file.name : undefined;
  if (!file.readable) return `${file.name} · ${t("player.noPictures")}`;
  return `${t(file.forced ? "player.forced" : "player.inside")} · ${file.name}`;
}

export function SubtitlePanel(props: { session: Session; subtitles: SubtitleState }) {
  const { session, subtitles } = props;
  cleanup(() => subtitles.failure.set(null));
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
            {wrong(code())}
          </Text>
        )}
      </If>
      <Button icon="folder-open" text={t("player.chooseFile")} onPress={() => void pickSubtitle(session, subtitles)} />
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
