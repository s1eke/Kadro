// What is said on a film that takes its time to begin. The test says whether there is a picture to wait for.
import { mount, signal, Text, View } from "nsh";
import { Unseen, Waits } from "../../src/player/Cards";
import type { PlayerParts } from "../../src/player/Controls";
import type { Session } from "../../src/player/session";
import { createStage } from "../../src/player/stage";
import { Button } from "../../src/ui/button";

mount(() => {
  const picture = signal<string | null>(null);
  /** As much of a session as there has to be. */
  const session = {
    playing: () => true, ended: () => false, scrub: () => null, failure: () => null, countdown: () => null, resumed: () => null,
    rolling: () => false, waiting: () => true, net: () => ({ speed: 2_000_000, wait: null, trouble: false }),
    lacking: () => ({ picture: picture(), sound: null }),
  } as unknown as Session;
  const parts = { session, stage: createStage(session) } as unknown as PlayerParts;
  const card = signal(0);
  return (
    <View class="flex-1 bg-black">
      <Button label="There is no picture" onPress={() => picture.set("H.265")} />
      <Text testID="card">{String(card())}</Text>
      <Waits {...parts} up={0} onCard={card.set} />
      <Unseen {...parts} onCard={card.set} />
    </View>
  );
});
