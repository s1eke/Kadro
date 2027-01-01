// The queue that a film is in, without a player.
import { Player } from "kadro-native";
import { mount, Text, View } from "nsh";
import { at, current, fromAddress, queue, useNews } from "../../src/player/queue";
import { QueueStrip } from "../../src/player/QueuePanel";
import { createSession } from "../../src/player/session";
import { known } from "../../src/store/actions";
import { start, started } from "../../src/store/library";
import { Button } from "../../src/ui/button";

void start();

/** Somebody saw the first five minutes of 24. */
async function watch(index: number) {
  const { id } = await Player.open(known(queue()[index]!));
  Player.close(id, 300, 1440);
}

function Films() {
  queue.set(["First", "Second", "Third", "Fourth"].map((name) => fromAddress(`http://127.0.0.1:18393/${name}.mp4`)));
  at.set(1);
  const session = createSession(() => false);
  useNews();
  return (
    <View class="flex-1">
      <Text testID="order">{queue().map((item) => item.title).join(" ")}</Text>
      <Text testID="plays">{`${current()?.title}, ${at() + 1}`}</Text>
      <Button label="The third was watched" onPress={() => void watch(2)} />
      <QueueStrip session={session} shown />
    </View>
  );
}

mount(() => (
  <If when={started()}>
    <Films />
  </If>
));
