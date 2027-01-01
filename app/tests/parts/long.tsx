// A list that is longer than its window by far, and which row of it was pressed.
import { mount, signal, Text, View } from "nsh";
import { Row } from "../../src/ui/row";
import { Rows } from "../../src/ui/rows";

const pressed = signal("");
const NAMES = Array.from({ length: 300 }, (_, index) => `Film ${index + 1}`);

mount(() => (
  <View class="flex-1">
    <Text testID="pressed">{pressed()}</Text>
    <Rows each={NAMES} keyOf={(name) => name}>
      {(name, _index, ref) => <Row ref={ref} title={name()} onPress={() => pressed.set(name())} />}
    </Rows>
  </View>
));
