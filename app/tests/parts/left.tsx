// The app in a window, and another window that tells what the library knew of the last film as the first one closed.
// What comes later is too late for the app, which goes with its window.
import { Library, type Media } from "kadro-native";
import { mount, signal, Text, View } from "nsh";
import { NavStack } from "nsh/base";
import { Window } from "nsh/desktop";
import { root } from "../../src/nav";
import { PlayerPage } from "../../src/player/PlayerPage";
import { Shell } from "../../src/shell/Shell";
import { start, started } from "../../src/store/library";

const last = signal<Media | null>(null);

void start();

mount(() => (
  <>
    <Window id="memory">
      {() => (
        <View class="flex-1 p-4">
          <Text testID="position">{last()?.position ?? "none"}</Text>
          <Text testID="picture">{last()?.still ?? "none"}</Text>
        </View>
      )}
    </Window>
    <Window id="main" onOpenChange={() => void Library.history("", 1).then(([media]) => last.set(media ?? null))}>
      {() => (
        <If when={started()}>
          <NavStack state={root} class="flex-1">
            {(route) => (route.name === "player" ? <PlayerPage /> : <Shell />)}
          </NavStack>
        </If>
      )}
    </Window>
  </>
));
