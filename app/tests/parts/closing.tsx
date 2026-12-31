// A window with something to do before the app goes. The test says how long that takes.
import { mount, signal, Text, View } from "nsh";
import { Application, Window } from "nsh/desktop";
import { Button } from "../../src/ui/button";
import { beforeClosing, show } from "../../src/ui/window";

/** Milliseconds, or nothing to do. */
const takes = signal<number | null>(100);

Application.setQuitMode("lastWindowClosed");
Application.on("reopen", show);

function Something() {
  beforeClosing(() => new Promise<void>((done) => setTimeout(done, takes() ?? 0)));
  return <Text>There is something to do</Text>;
}

mount(() => (
  <Window id="main">
    {() => (
      <View class="flex-1 gap-2 p-4">
        <If when={takes() !== null}>
          <Something />
        </If>
        <Button label="It takes long" onPress={() => takes.set(60_000)} />
        <Button label="It is done" onPress={() => takes.set(null)} />
      </View>
    )}
  </Window>
));
