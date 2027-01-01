// What is read and heard of a film: its subtitles, and where it has several sounds, those too.
import { type JSX, signal, View } from "nsh";
import { t } from "nsh/i18n";
import { Choice } from "../ui/control";
import { appear } from "../ui/motion";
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
            <Half>
              <SubtitlePanel session={session} subtitles={subtitles} />
            </Half>
          </View>
        }
      >
        <View class="min-h-0 shrink" style={{ minHeight: height() }}>
          <Half>
            <TrackList label={t("player.sounds")} rows={rows()} />
          </Half>
        </View>
      </If>
    </View>
  );
}

/** One comes softly where the other was. */
function Half(props: { children: JSX.Element }) {
  return (
    <View class="min-h-0 shrink" style={appear()}>
      {props.children}
    </View>
  );
}
