// Takes a film away from its server and brings it back: a test itself has no network.
import { mount, signal, Text, View } from "nsh";
import { Button } from "../../src/ui/button";

const FILM = "http://127.0.0.1:18393/Short.mp4";

function Errand() {
  const there = signal("as it was");
  const ask = async (method: string) => there.set((await fetch(FILM, { method })).ok ? method : "refused");
  return (
    <View class="flex-1 gap-2 p-4">
      <Button label="Take it away" onPress={() => void ask("DELETE")} />
      <Button label="Bring it back" onPress={() => void ask("PUT")} />
      <Text>{there()}</Text>
    </View>
  );
}

mount(Errand);
