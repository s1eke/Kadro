// The queue at the side of a film, between two buttons, without a player.
import { mount, signal, Text, View } from "nsh";
import type { PlayerParts } from "../../src/player/Controls";
import { fromAddress, queue } from "../../src/player/queue";
import { QueuePanel } from "../../src/player/QueuePanel";
import type { Session } from "../../src/player/session";
import { createStage } from "../../src/player/stage";
import { start, started } from "../../src/store/library";
import { Button } from "../../src/ui/button";

void start();

function Page() {
  queue.set(["First", "Second"].map((name) => fromAddress(`http://127.0.0.1:18393/${name}.mp4`)));
  /** As much of a session as there has to be. */
  const session = {
    playing: () => true, ended: () => false, scrub: () => null, failure: () => null, running: () => false,
    duration: () => 0, time: () => 0,
  } as unknown as Session;
  const stage = createStage(session);
  const pressed = signal("nothing");
  return (
    <View class="flex-1 justify-between">
      <Button label="Above" onPress={() => stage.toggle("queue")} />
      <QueuePanel {...({ session, stage } as unknown as PlayerParts)} />
      <View>
        <Button label="Below" onPress={() => pressed.set("Below")} />
        <Text testID="pressed">{pressed()}</Text>
      </View>
    </View>
  );
}

mount(() => (
  <If when={started()}>
    <Page />
  </If>
));
