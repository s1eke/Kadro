// Kadro's window, with the player in it or without. F11 is NSH's own key and none in tests, so a button does what it does.
import { mount, signal, View } from "nsh";
import { currentWindow, Window } from "nsh/desktop";
import type { Session } from "../../src/player/session";
import { createStage } from "../../src/player/stage";
import { Button } from "../../src/ui/button";
import { keepPlace } from "../../src/ui/window";

/** As much of a session as there has to be, with a film that plays on and on. */
const session = { playing: () => true, ended: () => false, scrub: () => null, failure: () => null } as unknown as Session;

function Player() {
  const stage = createStage(session);
  return (
    <>
      <Button label="Enter" onPress={() => stage.setFull(!stage.full())} />
      <Button label="Escape" onPress={() => stage.setFull(false)} />
    </>
  );
}

function Kadro() {
  keepPlace();
  const win = currentWindow();
  const playing = signal(false);
  return (
    <View class="gap-2 p-4">
      <Button label="F11" onPress={() => win.setMode("fullScreen")} />
      <Button label="A film" onPress={() => playing.set(true)} />
      <If when={playing()}>
        <Player />
      </If>
    </View>
  );
}

mount(() => (
  <Window id="main" restoreBounds>
    {Kadro}
  </Window>
));
