// A session without a `Video`: the test says what its player would.
import { effect, mount, signal, Text, View } from "nsh";
import { fromAddress, queue } from "../../src/player/queue";
import { createSession } from "../../src/player/session";
import { start, started } from "../../src/store/library";
import { Button } from "../../src/ui/button";

const FILM = "http://127.0.0.1:18393/Long.mp4";
const LENGTH = 5400;

void start();

function Film() {
  queue.set([fromAddress(FILM)]);
  const session = createSession(() => true);
  const told = signal("");
  const at = (time: number) => session.onProgress({ currentTime: time, duration: LENGTH });
  const say = () => told.set(session.now().toFixed(1));
  const loads = () => session.onLoad({ duration: LENGTH, size: { width: 1280, height: 720 } });
  effect(() => {
    if (session.opened()) queueMicrotask(loads);
  });
  return (
    <View class="flex-1 gap-2 p-4">
      <Text>{session.loaded() ? "loaded" : "opening"}</Text>
      <Button label="It plays at ten seconds" onPress={() => at(10)} />
      <Button label="It waits for data" onPress={() => session.onBuffer(true)} />
      <Button
        label="It goes on"
        onPress={() => {
          session.onBuffer(false);
          say();
        }}
      />
      <Button label="Where is it?" onPress={say} />
      <Button label="Its server loses it" onPress={() => void fetch(FILM, { method: "DELETE" })} />
      <Button label="Far on" onPress={() => session.seek(4000)} />
      <Button label="It ends" onPress={session.onEnd} />
      <Text testID="told">{told()}</Text>
      <Text testID="state">{session.failure() ?? (session.ended() ? "ended" : "going on")}</Text>
    </View>
  );
}

mount(() => <If when={started()}>{() => <Film />}</If>);
