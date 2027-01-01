// A session without a `Video`: the test says what its player would.
import { effect, mount, signal, Text, View } from "nsh";
import { at, fromAddress, jump, queue } from "../../src/player/queue";
import { createSession } from "../../src/player/session";
import { placeAt, start, started, unfinished } from "../../src/store/library";
import { change } from "../../src/store/settings";
import { Button } from "../../src/ui/button";
import { Notices } from "../../src/ui/toast";

const LENGTH = 5400;
/** By their servers: the second one sends them from their beginning only, a megabyte a second. */
const FILMS = {
  "A long film": "http://127.0.0.1:18393/Long.mp4",
  "One its server loses": "http://127.0.0.1:18393/Lost.mp4",
  "One that comes in order": "http://127.0.0.1:18395/Short.mp4",
  "One there is no room for": "http://127.0.0.1:18395/Long.mp4",
};
const film = signal<string | null>(null);

void start();

function Film(props: { address: string }) {
  queue.set([fromAddress(props.address)]);
  const session = createSession(() => true);
  const told = signal("");
  const is = (time: number) => session.onProgress({ currentTime: time, duration: LENGTH });
  const say = () => told.set(session.now().toFixed(1));
  const loads = () => session.onLoad({ duration: LENGTH, size: { width: 1280, height: 720 } });
  effect(() => {
    if (session.opened()) queueMicrotask(loads);
  });
  return (
    <View class="flex-1 gap-2 p-4">
      <Text>{session.loaded() ? "loaded" : "opening"}</Text>
      <View class="flex-row flex-wrap gap-2">
        <Button label="It plays at one second" onPress={() => is(1)} />
        <Button label="It plays at ten seconds" onPress={() => is(10)} />
        <Button label="It plays far on" onPress={() => is(4000)} />
        <Button label="Its credits roll" onPress={() => is(LENGTH - 30)} />
        <Button label="It waits for data" onPress={() => session.onBuffer(true)} />
        <Button
          label="It goes on"
          onPress={() => {
            session.onBuffer(false);
            say();
          }}
        />
        <Button label="Where is it?" onPress={say} />
        <Button label="Its server loses it" onPress={() => void fetch(props.address, { method: "DELETE" })} />
        <Button label="Far on" onPress={() => session.seek(4000)} />
        <Button label="From the start" onPress={session.restart} />
        <Button label="Nearer" onPress={() => session.seek(2000)} />
        <Button label="Play or pause" onPress={session.toggle} />
        <Button label="Twice as fast" onPress={() => session.setRate(2)} />
        <Button label="It ends" onPress={session.onEnd} />
        <Button label="It gives up" onPress={() => void session.onError({ message: "no decoder" })} />
        <Button label="Leave it" onPress={() => film.set(null)} />
        <Button label="Open it once more" onPress={() => jump(at())} />
        <Button label="Open it from the start" onPress={() => jump(at(), { from: 0 })} />
        <Button
          label="The next is called otherwise in its list"
          onPress={() => {
            queue.update((now) => [...now, { place: placeAt("http://127.0.0.1:18393/First.mp4"), title: "F%69rst" }]);
            jump(at() + 1);
          }}
        />
        <Button
          label="The next is the same"
          onPress={() => {
            queue.update((now) => [...now, ...now]);
            jump(at() + 1);
          }}
        />
        <Button label="Films begin at their start" onPress={() => change("resume", false)} />
      </View>
      <Text testID="told">{told()}</Text>
      <Text testID="state">{session.failure() ?? (session.ended() ? "ended" : "going on")}</Text>
      <Text testID="playing">{session.playing() ? "playing" : "paused"}</Text>
      <Text testID="picture">{session.rolling() ? "its own" : "none yet"}</Text>
      <Text testID="waits">{session.waiting() ? "yes" : "no"}</Text>
      <Text testID="resumed">{session.resumed()?.toFixed(0) ?? "no"}</Text>
      <Text testID="speed">{session.speed()}</Text>
      <Text testID="opened">{session.opened()?.id ?? ""}</Text>
      <Text testID="title">{session.opened()?.media.title ?? ""}</Text>
      <Text testID="begun">{unfinished()?.[0]?.title ?? "none"}</Text>
    </View>
  );
}

mount(() => (
  <View class="flex-1">
    <If when={started() && film()} else={
      <View class="gap-2 p-4">
        <Each of={Object.entries(FILMS)}>
          {(entry) => <Button text={entry()[0]} onPress={() => film.set(entry()[1])} />}
        </Each>
      </View>
    }>
      {(address) => <Film address={address()} />}
    </If>
    <Notices />
  </View>
));
