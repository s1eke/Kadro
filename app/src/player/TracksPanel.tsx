// What is read and heard of a film: its subtitles, and where it has several sounds, those too.
import { signal, View } from "nsh";
import { t } from "nsh/i18n";
import { Comes } from "../ui/comes";
import { Choice } from "../ui/control";
import type { PlayerParts } from "./Controls";
import { SubtitlePanel } from "./SubtitlePanel";
import { TrackList, type TrackRow } from "./TrackList";
import { channelsName, soundName } from "./tracks";

type Kind = "subtitles" | "sounds";

export function TracksPanel(props: PlayerParts) {
  const { session, commands, sounds, subtitles } = props;
  const kind = signal<Kind>("subtitles");
  /** The sounds get as much room as the subtitles, so that the two buttons above stay where they are. */
  const height = signal(0);
  const several = () => sounds.tracks().length > 1;
  const rows = (): TrackRow[] =>
    sounds.tracks().map((track) => ({
      key: track.number,
      text: soundName(track),
      note: [track.codec, track.channels && channelsName(track.channels), !track.playable && t("facts.undecoded")]
        .filter(Boolean)
        .join(" · "),
      on: track.on,
      disabled: !track.playable,
      run: () => void commands.chooseSound(track.number),
    }));
  return (
    <View class="min-h-0 shrink gap-3">
      <If when={several()}>
        <Choice<Kind>
          label={t("player.tracks")}
          value={kind()}
          of={[
            { value: "subtitles", text: t("settings.subtitles") },
            { value: "sounds", text: t("player.sounds") },
          ]}
          onChange={kind.set}
        />
      </If>
      <If
        when={several() && kind() === "sounds"}
        else={
          <View class="min-h-0 shrink" onLayout={({ bounds }) => height.set(bounds.size.height)}>
            <Comes class="min-h-0 shrink">
              <SubtitlePanel session={session} subtitles={subtitles} />
            </Comes>
          </View>
        }
      >
        <View class="min-h-0 shrink" style={{ minHeight: height() }}>
          <Comes class="min-h-0 shrink">
            <TrackList label={t("player.sounds")} rows={rows()} />
          </Comes>
        </View>
      </If>
    </View>
  );
}
