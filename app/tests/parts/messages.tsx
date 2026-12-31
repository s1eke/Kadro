// A page that says something, once with something to do about it.
import { mount, View } from "nsh";
import { Button } from "../../src/ui/button";
import { Notices, say } from "../../src/ui/toast";

mount(() => (
  <View class="flex-1 gap-2 p-4">
    <Button label="Say one with a button" onPress={() => say("It is gone", { action: { text: "Bring it back", run: () => {} } })} />
    <Button label="Say one without" onPress={() => say("It is back")} />
    <Notices />
  </View>
));
