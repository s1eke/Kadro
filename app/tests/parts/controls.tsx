// The player's controls and its menu over films without a `Video`: the test says what their player would.
import "../../assets/fonts/MartianMono-CnMd.ttf";
import "../../assets/fonts/MartianMono-CnRg.ttf";
import { effect, mount, Text, View } from "nsh";
import { touch } from "../../src/nav";
import { createCommands } from "../../src/player/commands";
import { LowerBand, type PlayerParts, ThumbControls, UpperBand } from "../../src/player/Controls";
import { Countdown } from "../../src/player/Countdown";
import { at, fromAddress, queue } from "../../src/player/queue";
import { createSession } from "../../src/player/session";
import { createSounds } from "../../src/player/sounds";
import { createStage } from "../../src/player/stage";
import { createSubtitles } from "../../src/player/subtitles";
import { start, started } from "../../src/store/library";
import { Button } from "../../src/ui/button";
import { ContextMenu, type Entry } from "../../src/ui/menu";

/** With nothing in them, nothing is decoded: a run that ends while NVIDIA's decoder is at work crashes. */
const [FIRST, SECOND, THIRD] = ["First", "Second", "Third"].map((name) => `http://127.0.0.1:18393/${name}.mp4`) as [string, string, string];
const LENGTH = 1440;
/** Longer than any film: no time takes more room. */
const LONGEST = 36_000;

void start();

/** An entry's icon, which a test cannot see. */
const iconOf = (entry: Entry | undefined) => (entry && entry !== "-" ? entry.icon : undefined) ?? "none";

function Films() {
  queue.set([FIRST, SECOND].map(fromAddress));
  const session = createSession(() => true);
  const stage = createStage(session);
  const sounds = createSounds(session);
  const subtitles = createSubtitles(session);
  const commands = createCommands(session, stage, sounds, subtitles);
  const parts: PlayerParts = { session, stage, commands, sounds, subtitles };
  const plays = (time: number) => session.onProgress({ currentTime: time, duration: LENGTH });
  effect(() => {
    if (!session.opened()) return;
    queueMicrotask(() => {
      session.onLoad({ duration: LENGTH, size: { width: 1280, height: 720 } });
      plays(1);
    });
  });
  /** As much as there can be in the row of buttons. */
  const most = () => {
    session.onLoad({ duration: LONGEST, size: { width: 1280, height: 720 } });
    session.onProgress({ currentTime: LONGEST - 1, duration: LONGEST });
    session.loopFrom();
    commands.setRate(1.25);
  };
  return (
    <View class="flex-1">
      <View class="gap-2 p-4">
        <Button label="It ends" onPress={session.onEnd} />
        <Button label="It is long, fast and repeats" onPress={most} />
        <Button label="There is a third" onPress={() => queue.update((now) => [...now, fromAddress(THIRD)])} />
        <Text testID="film">{`${at() + 1}, ${session.rolling() ? "on" : "not yet"}`}</Text>
        <Text testID="icon">{iconOf(commands.menu()[0])}</Text>
        <Text testID="controls">{stage.shown() ? "there" : "away"}</Text>
      </View>
      <ContextMenu entries={commands.menu} disabled={touch}>
        <View testID="picture" class="h-40">
          <If when={touch}>
            <UpperBand {...parts} title="The film" />
          </If>
        </View>
      </ContextMenu>
      <View class="flex-1">
        <LowerBand {...parts} />
        <If when={touch}>
          <ThumbControls {...parts} up={0} />
        </If>
      </View>
      <View testID="countdown" class="h-80">
        <Countdown {...parts} />
      </View>
    </View>
  );
}

mount(() => (
  <If when={started()}>
    <Films />
  </If>
));
