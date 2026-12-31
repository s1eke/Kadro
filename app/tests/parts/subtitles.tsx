// The subtitles of a film without a `Video`: which are on the screen, and which are remembered.
import { mount, Text, View } from "nsh";
import { at, fromAddress, jump, queue } from "../../src/player/queue";
import { createSession } from "../../src/player/session";
import { createSubtitles } from "../../src/player/subtitles";
import { start, started } from "../../src/store/library";
import { Button } from "../../src/ui/button";

void start();

/** `A` for `file:/films/A.srt`. */
const nameOf = (id: string | null | undefined) => (id === "" ? "none" : (id?.match(/(\w+)\.srt$/)?.[1] ?? "nothing"));

function Film() {
  queue.set(["First", "Second", "Third"].map((name) => fromAddress(`http://127.0.0.1:18393/${name}.mp4`)));
  const session = createSession(() => true);
  const subtitles = createSubtitles(session);
  const choose = (...names: string[]) => () => {
    for (const name of names) void subtitles.choose(name && `file:/films/${name}.srt`);
  };
  const chooseAndGoOn = (name: string) => () => {
    choose(name)();
    jump(at() + 1);
  };
  return (
    <View class="gap-2 p-4">
      <Button label="Choose none" onPress={choose("")} />
      <Button label="Choose B" onPress={choose("B")} />
      <Button label="Choose A, B and C" onPress={choose("A", "B", "C")} />
      <Button label="Choose B and go on" onPress={chooseAndGoOn("B")} />
      <Button label="Choose C and go on" onPress={chooseAndGoOn("C")} />
      <Button label="Press the key" onPress={subtitles.toggle} />
      <Button
        label="Press the key twice"
        onPress={() => {
          subtitles.toggle();
          subtitles.toggle();
        }}
      />
      <Text testID="shown">{nameOf(subtitles.track()?.id)}</Text>
      <Text testID="remembered">{nameOf(session.subtitle())}</Text>
      <Text testID="wrong">{subtitles.failure() ?? "nothing"}</Text>
    </View>
  );
}

mount(() => (
  <If when={started()}>
    <Film />
  </If>
));
