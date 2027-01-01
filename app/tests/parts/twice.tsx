// What opens something: a card, a plate and a row. Each tells how often it was asked to.
import { mount, signal, Text, View } from "nsh";
import { Card } from "../../src/ui/card";
import { Plate } from "../../src/ui/plate";
import { Row } from "../../src/ui/row";

const asked = signal({ Card: 0, Plate: 0, Row: 0 });
const ask = (name: keyof ReturnType<typeof asked>) => () => asked.update((now) => ({ ...now, [name]: now[name] + 1 }));

mount(() => (
  <View class="flex-1">
    <Text testID="asked">{Object.values(asked()).join(" ")}</Text>
    <Card still={null} title="Card" onPress={ask("Card")} />
    <Plate icon="folder" title="Plate" onPress={ask("Plate")} />
    <Row title="Row" onPress={ask("Row")} />
  </View>
));
