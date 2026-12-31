// The player's page with nothing on it. The test says when the pointer is on the window's own buttons.
import { mount, signal, Text, View } from "nsh";
import type { Session } from "../../src/player/session";
import { createStage } from "../../src/player/stage";
import { Button } from "../../src/ui/button";

/** As much of a session as there has to be, with a film that plays on and on. */
const session = { playing: () => true, ended: () => false, scrub: () => null, failure: () => null } as unknown as Session;

mount(() => {
  const onButtons = signal(false);
  const stage = createStage(session, onButtons);
  return (
    <View class="flex-1">
      <View
        testID="page"
        class="h-40"
        onMouseMove={(event) => stage.moved(event.pagePosition)}
        onMouseLeave={stage.left}
      >
        <Text testID="shown">{stage.shown() ? "the controls" : "the picture alone"}</Text>
      </View>
      <View testID="beside" class="h-40" />
      <Button label="It is on the buttons" onPress={() => onButtons.set(true)} />
      <Button label="It is nowhere" onPress={() => onButtons.set(false)} />
      <Button label="The next film" onPress={stage.wake} />
    </View>
  );
});
