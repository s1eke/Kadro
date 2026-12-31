// What is still to come at the lower edge, over a film without a `Video`.
import { Subtitles } from "kadro-native";
import { effect, mount, Text } from "nsh";
import { isLow } from "../../src/player/Cues";
import { fromAddress, queue } from "../../src/player/queue";
import { createSession } from "../../src/player/session";
import { createSubtitles } from "../../src/player/subtitles";
import { start, started } from "../../src/store/library";

const LENGTH = 60;

void start();

function Film() {
  queue.set([fromAddress("http://127.0.0.1:18393/First.mp4")]);
  const session = createSession(() => true);
  const subtitles = createSubtitles(session);
  effect(() => {
    if (!session.opened()) return;
    queueMicrotask(() => {
      session.onLoad({ duration: LENGTH, size: { width: 1280, height: 720 } });
      session.onProgress({ currentTime: 1, duration: LENGTH });
      void subtitles.take([Subtitles.byId("file:typeset.ass")!]);
    });
  });
  /** What is on the screen together, each time that this changes. */
  const moments = () => subtitles.ahead(5, isLow).map((cues) => cues.map(({ spans }) => spans[0]!.text).join(" + "));
  return <Text>{moments().join(" / ")}</Text>;
}

mount(() => (
  <If when={started()}>
    <Film />
  </If>
));
