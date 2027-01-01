// Above the seek bar: the picture of the moment that is pointed at, with its time.
import { Player } from "kadro-native";
import { computed, effect, Image, signal, Text, untracked, View } from "nsh";
import { clock } from "../store/format";
import { appear } from "../ui/motion";
import { Shade } from "../ui/picture";
import type { Session } from "./session";

/** How large the picture is at most, in points. It has the shape of the film. */
const MOST = { width: 192, height: 144 };

interface Pointed {
  session: Session;
  time: number;
  /** The seconds that make no difference. */
  slack: number;
  /** Where that is on the line, and how long the line is. */
  x: number;
  room: number;
  /** From the lower edge of the bar. */
  above: number;
}

export function Preview(props: Pointed) {
  const { session } = props;
  const picture = signal<string | null>(null);
  /** As far apart as makes a difference to see. */
  const moment = computed(() => {
    const step = Math.max(0.5, session.duration() / Math.max(200, props.room / 3));
    return Math.min(Math.round(props.time / step) * step, Math.max(0, session.duration() - 0.5));
  });
  /** From some servers a moment comes only after all before it: this one has, or will in a second. */
  const here = computed(() => {
    const now = session.opened();
    // It is looked at again as more comes in.
    if (!session.net() || !now?.cached) return true;
    return (Player.comes(now.id, session.landing(moment(), props.slack)) ?? 0) <= 1;
  });
  const able = () => !!session.opened()?.stills && here();

  effect(() => {
    const now = session.opened();
    const time = moment();
    if (!now?.stills || !here()) return;
    untracked(() => {
      // While the video itself waits for the network, it goes first.
      if (now.remote && session.waiting()) return;
      // What it shows is where it will go on.
      void Player.preview(now.id, session.landing(time, props.slack))
        .then((path) => {
          if (path && session.opened() === now) picture.set(path);
        })
        .catch(() => {});
    });
  });

  const time = () => clock(props.time, session.duration());
  const box = () => {
    // The time alone: as wide as its digits.
    if (!able()) return { width: Math.ceil(time().length * 7.2) + 24, height: 28 };
    const { width, height } = session.size() ?? { width: 16, height: 9 };
    const scale = Math.min(MOST.width / width, MOST.height / height);
    return { width: Math.round(width * scale), height: Math.round(height * scale) };
  };
  const left = () => Math.round(Math.min(Math.max(0, props.room - box().width), Math.max(0, props.x - box().width / 2)));
  const Time = () => (
    <Text allowFontScaling={false} class="font-mono text-code font-medium text-white">
      {time()}
    </Text>
  );
  return (
    <View
      testID="preview"
      class="pointer-events-none absolute left-0"
      style={{ bottom: props.above, ...box(), translate: [left(), 0] }}
    >
      <View class="flex-1" style={appear()}>
        <If
          when={able()}
          else={
            <View class="flex-1 items-center justify-center rounded-full border border-white/15 bg-shade">
              <Time />
            </View>
          }
        >
          <View
            class="flex-1 items-center justify-end overflow-hidden rounded-frame pb-1.5 shadow-[0_0_0_1px_rgba(255,255,255,0.16),0_10px_28px_rgba(0,0,0,0.5)]"
          >
            <Pictures src={picture()} />
            <Shade of="words" />
            <Time />
          </View>
        </If>
      </View>
    </View>
  );
}

/**
 * One picture after another in one place. A view is empty while its source loads, and the film would show through: so
 * the picture that is there stays until the next one is in.
 */
function Pictures(props: { src: string | null }) {
  const shown = signal<string | null>(null);
  const lost = signal<string | null>(null);
  const settled = (path?: string | null) => !path || path === shown() || path === lost();
  /** One at a time: a quick pointer would get to see none of them. */
  const coming = computed<string | null>((before) => {
    if (!settled(before)) return before!;
    return settled(props.src) ? null : props.src;
  });
  return (
    <>
      <If when={shown() === null}>
        <View class="absolute inset-0 bg-frame" />
      </If>
      <Each of={[shown(), coming()].filter((path) => path !== null)} key={(path) => path}>
        {(path) => (
          <Image
            src={path()}
            fadeDuration={0}
            onLoad={() => shown.set(path())}
            onError={() => lost.set(path())}
            class="absolute inset-0 object-cover"
          />
        )}
      </Each>
    </>
  );
}
