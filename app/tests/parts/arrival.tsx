// What is seen of films before they are there, without a player: the test says when one plays, and when it ends.
import { mount, Text, View } from "nsh";
import { Backdrop, Stills, useArrival } from "../../src/player/Arrival";
import { at, fromAddress, jump, queue } from "../../src/player/queue";
import { createSession } from "../../src/player/session";
import { start, started } from "../../src/store/library";
import { Button } from "../../src/ui/button";

void start();

function Films() {
  queue.set(["First", "Second"].map((name) => fromAddress(`http://127.0.0.1:18393/${name}.mp4`)));
  const session = createSession(() => true);
  const arrival = useArrival(session);
  return (
    <View class="flex-1">
      <Button label="It plays" onPress={() => session.onProgress({ currentTime: 1, duration: 1440 })} />
      <Button label="It ends" onPress={session.onEnd} />
      <Button label="The next" onPress={() => jump(at() + 1)} />
      <Text testID="film">{`${session.item()?.title}, ${session.opened() ? "open" : "not yet"}`}</Text>
      <View class="flex-1">
        <Stills session={session} arrival={arrival} />
        <Backdrop session={session} arrival={arrival} />
      </View>
    </View>
  );
}

mount(() => (
  <If when={started()}>
    <Films />
  </If>
));
