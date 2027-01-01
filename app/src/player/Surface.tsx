// The picture as something to press. A mouse plays, pauses and fills the
// screen with it; fingers find a place, the volume and the light on it too.
import { System } from "kadro-native";
import { cleanup, type GestureResponderEvent, type PressEvent, View, windowSize } from "nsh";
import { t } from "nsh/i18n";
import { touch } from "../nav";
import type { PlayerParts } from "./Controls";

export function Surface(props: PlayerParts) {
  return touch ? <Fingers {...props} /> : <Mouse {...props} />;
}

function Mouse(props: PlayerParts) {
  const { session, stage, commands } = props;
  let single: ReturnType<typeof setTimeout> | undefined;
  /** The system counts clicks at a place: the first of two may have been on what opened the film. */
  let first = false;
  cleanup(() => clearTimeout(single));

  function click(event: PressEvent) {
    clearTimeout(single);
    const second = first && event.clickCount === 2;
    first = event.clickCount <= 1;
    if (second) {
      commands.run.fullScreen();
    } else if (first) {
      if (stage.panel() !== null) stage.panel.set(null);
      // The first of two clicks must not stop the film.
      else single = setTimeout(commands.run.toggle, 220);
    }
  }

  let rolled = 0;
  return (
    <View
      testID="surface"
      class="absolute inset-0"
      focusable={false}
      accessibilityElementsHidden
      delayLongPress={450}
      onPress={click}
      onLongPress={() => session.hold(true)}
      onPressUp={() => session.hold(false)}
      onWheel={(event) => {
        rolled += -event.delta.y / (event.deltaMode === "lines" ? 1 : 24);
        const steps = Math.trunc(rolled);
        rolled -= steps;
        if (steps > 0) commands.run.louder();
        else if (steps < 0) commands.run.softer();
      }}
    />
  );
}

/** What a finger that moves does, and what that was when it began. */
interface Drag {
  way: "place" | "volume" | "light" | "size" | null;
  from: number;
}

/** So close to the upper and the lower edge a drag is the system's: its notices, the way home. */
const SYSTEMS = 40;

/** How far apart two fingers are. */
function span({ touches: [a, b] }: GestureResponderEvent): number {
  return a && b ? Math.max(1, Math.hypot(a.pageX - b.pageX, a.pageY - b.pageY)) : 1;
}

function Fingers(props: PlayerParts) {
  const { session, stage, commands } = props;

  let single: ReturnType<typeof setTimeout> | undefined;
  let last = { at: 0, x: 0 };
  function tap(event: PressEvent) {
    if (dragged) return;
    clearTimeout(single);
    const { x } = event.pagePosition;
    const again = performance.now() - last.at < 300 && Math.abs(x - last.x) < 80;
    last = { at: performance.now(), x };
    if (!again) {
      single = setTimeout(() => {
        if (stage.panel() !== null) stage.panel.set(null);
        else if (stage.shown()) stage.putAway();
        else stage.wake();
      }, 260);
      return;
    }
    const share = x / windowSize().width;
    if (share < 0.35) commands.run.back();
    else if (share > 0.65) commands.run.ahead();
    else commands.run.toggle();
  }

  let drag: Drag = { way: null, from: 0 };
  let start = { x: 0, y: 0 };
  /** This touch became a drag. Some systems tell of its press all the same. */
  let dragged = false;
  /** How light the user made it for this film. */
  let light: number | null = null;
  cleanup(() => {
    clearTimeout(single);
    if (light !== null) System.setLight(null);
  });

  function begin(event: GestureResponderEvent): Drag {
    if (event.touches.length > 1) return { way: "size", from: span(event) };
    const { width, height } = windowSize();
    if (Math.abs(event.pageX - start.x) > Math.abs(event.pageY - start.y)) {
      return { way: "place", from: session.now() };
    }
    if (start.y < SYSTEMS || start.y > height - SYSTEMS) return { way: null, from: 0 };
    const { volume, light: lit } = System.levels();
    if (start.x > width / 2 && volume != null) return { way: "volume", from: volume };
    const from = light ?? lit;
    return from == null ? { way: null, from: 0 } : { way: "light", from };
  }

  function go(event: GestureResponderEvent) {
    const { width, height } = windowSize();
    if (drag.way === "place") {
      // The whole width is a minute and a half, or all of a short one.
      const across = Math.min(90, session.duration()) / width;
      session.scrubTo(drag.from + (event.pageX - start.x) * across, across * 4);
    } else if (drag.way === "size") {
      const grown = span(event) / drag.from;
      if (event.touches.length > 1 && (grown > 1.15 || grown < 0.87)) commands.fill(grown > 1);
    } else if (drag.way !== null) {
      const up = (start.y - event.pageY) / (height * 0.6);
      const level = Math.min(1, Math.max(0, drag.from + up));
      const percent = Math.round(level * 100);
      if (drag.way === "volume") {
        System.setVolume(level);
        stage.tell(t("player.volume", { percent }), level > 0 ? "volume-2" : "volume-x", level);
      } else {
        light = level;
        System.setLight(level);
        stage.tell(t("player.light", { percent }), "sun", level);
      }
    }
  }

  function end(kept: boolean) {
    if (drag.way === "place") session.scrubEnd(kept);
    drag = { way: null, from: 0 };
  }

  return (
    <View
      testID="surface"
      class="absolute inset-0"
      focusable={false}
      accessibilityElementsHidden
      delayLongPress={450}
      onPress={tap}
      onLongPress={() => {
        if (!dragged) session.hold(true);
      }}
      onPressUp={() => session.hold(false)}
      onStartShouldSetResponder={(event) => {
        if (event.touches.length <= 1) dragged = false;
        return false;
      }}
      onMoveShouldSetResponder={(_, gesture) => {
        if (session.held() || Math.hypot(gesture.dx, gesture.dy) < 12 && gesture.numberActiveTouches < 2) return false;
        start = { x: gesture.x0, y: gesture.y0 };
        return true;
      }}
      onResponderGrant={(event) => {
        clearTimeout(single);
        dragged = true;
        drag = begin(event);
      }}
      onResponderMove={go}
      onResponderRelease={() => end(true)}
      onResponderTerminate={() => end(false)}
    />
  );
}
