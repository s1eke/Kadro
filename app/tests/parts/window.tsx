// A window that opens another one, as large as the test wants it.
import { mount, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "../../src/ui/button";
import { fitScreen } from "../../src/ui/window";

function Other() {
  fitScreen();
  return <Text>It is open</Text>;
}

const other = (id: string, width: number, height: number) => () =>
  Window.open(Other, { id, defaultSize: { width, height }, defaultPosition: { x: 300, y: 200 } });

mount(() => (
  <Window id="main">
    {() => (
      <View class="gap-2 p-4">
        <Button label="A large one" onPress={other("large", 9000, 600)} />
        <Button label="One that is too high" onPress={other("high", 500, 9000)} />
        <Button label="A small one" onPress={other("small", 500, 400)} />
      </View>
    )}
  </Window>
));
