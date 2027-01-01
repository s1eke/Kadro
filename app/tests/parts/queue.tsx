// The queue that a film is in, over films that are never opened.
import { mount, Text, View } from "nsh";
import { at, current, fromAddress, queue } from "../../src/player/queue";
import { QueueStrip } from "../../src/player/QueuePanel";
import { createSession } from "../../src/player/session";
import { start, started } from "../../src/store/library";

void start();

function Films() {
  queue.set(["First", "Second", "Third", "Fourth"].map((name) => fromAddress(`http://127.0.0.1:18393/${name}.mp4`)));
  at.set(1);
  const session = createSession(() => false);
  return (
    <View class="flex-1">
      <Text testID="order">{queue().map((item) => item.title).join(" ")}</Text>
      <Text testID="plays">{`${current()?.title}, ${at() + 1}`}</Text>
      <QueueStrip session={session} shown />
    </View>
  );
}

mount(() => (
  <If when={started()}>
    <Films />
  </If>
));
