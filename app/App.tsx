// The app: starts the core, then shows the shell, with the player over it.
import "./assets/fonts/MartianMono-CnMd.ttf";
import "./assets/fonts/MartianMono-CnRg.ttf";
import { Player, System } from "kadro-native";
import { effect, lifecycle, mount, platform, setColorScheme, signal, View } from "nsh";
import { NavStack } from "nsh/base";
import { Application, Window } from "nsh/desktop";
import { setLocale, t } from "nsh/i18n";
import { root } from "./src/nav";
import { PlayerPage } from "./src/player/PlayerPage";
import { goesAway, playerShown } from "./src/player/queue";
import { Forms } from "./src/shell/Forms";
import { Shell } from "./src/shell/Shell";
import { speaking } from "./src/store/language";
import { broken, given, start, started, unfinished } from "./src/store/library";
import { opening, playArguments, playHandedOver, playPaths } from "./src/store/open";
import { settings } from "./src/store/settings";
import { Questions } from "./src/ui/dialog";
import { useFonts } from "./src/ui/fonts";
import { led } from "./src/ui/picture";
import { pointerAt, windowOpens } from "./src/ui/pointer";
import { Failed } from "./src/ui/state";
import { Notices, say } from "./src/ui/toast";
import { useTouchSizes } from "./src/ui/touch";
import { fitScreen, keepPlace, leaveFullScreen, show, titleBar } from "./src/ui/window";

useTouchSizes();
void start();

// It has one window: without it there is nothing left of the app, on a Mac too.
Application.setQuitMode("lastWindowClosed");
// The Dock's icon, or a second start of the app.
Application.on("reopen", show);

/** How long the film that Kadro was started for has the window to itself before it is there, in milliseconds. */
const ALONE = 1000;
/** How long the first page waits for its large picture, in milliseconds. */
const PATIENCE = 150;

function App() {
  useFonts();
  fitScreen();
  keepPlace();
  // With the second frame the first one can be seen.
  requestAnimationFrame(() => requestAnimationFrame(windowOpens));
  // The player turns the lights out by itself, as soon as it covers the page. They are on again when that is seen.
  effect(() => {
    if (playerShown() && !goesAway()) return;
    const scheme = opening() ? "dark" : settings.appearance();
    queueMicrotask(() => setColorScheme(scheme));
  });
  // Whoever opens a film with Kadro sees that one first, and not the library for a moment, nor its light.
  effect(() => {
    if (!opening() || !started()) return;
    if (playerShown()) return queueMicrotask(() => opening.set(false));
    const timer = setTimeout(() => opening.set(false), ALONE);
    return () => clearTimeout(timer);
  });
  // The first page is there with its large picture, not with a dark place for it.
  const late = signal(false);
  effect(() => {
    if (!started()) return;
    const timer = setTimeout(() => late.set(true), PATIENCE);
    return () => clearTimeout(timer);
  });
  const waits = () => !late() && !led() && !!unfinished()?.length;
  let chosen = false;
  effect(() => {
    const language = speaking();
    if (language === null && !chosen) return;
    chosen = true;
    queueMicrotask(() => setLocale(language));
  });
  effect(() => {
    if (started()?.hardware) Player.setHardware(settings.hardware());
  });
  effect(() => {
    const now = started();
    queueMicrotask(() => {
      if (now?.forgetful) say(t("state.forgetful"), { bad: true });
      if (now?.missing) say(t("state.missing", { name: now.missing }), { bad: true });
    });
  });
  // A phone may have closed the door behind which streams are served.
  effect(() => {
    if (lifecycle() === "active" && started()) void System.revive().catch(() => {});
  });
  effect(() => {
    if (started()) return Application.on("openFiles", ({ paths }) => void playPaths(paths));
  });
  effect(() => {
    if (!started()) return;
    // What it looks at is no reason to play them once more.
    queueMicrotask(() => void playArguments(Application.launch()));
    return Application.on("secondInstance", (start) => void playArguments(start));
  });
  // It comes to the front for that, or is there already.
  effect(() => {
    if (given() > 0 && lifecycle() === "active" && started()) void playHandedOver();
  });
  return (
    <View
      class="flex-1 bg-background text-body text-foreground"
      onMouseMove={({ pagePosition }) => pointerAt(pagePosition)}
    >
      <If when={started() && !opening()} else={<Beginning />}>
        <NavStack state={root} class={`flex-1 ${waits() ? "opacity-0" : ""}`}>
          {(route) => (route.name === "player" ? <PlayerPage /> : <Shell />)}
        </NavStack>
        <Forms />
        <Questions />
      </If>
      <Notices />
    </View>
  );
}

/** Before the library is open there is nothing to show, unless it will not open. */
function Beginning() {
  return (
    <If when={broken()}>
      {(error) => <Failed error={error()} title={t("state.noStart")} onRetry={() => void start()} />}
    </If>
  );
}

const begin = () =>
  mount(() => (
    <Window id="main" defaultPosition="center" restoreBounds titleBar={titleBar()}>
      {App}
    </Window>
  ));
if (platform.desktop) void leaveFullScreen().catch(() => {}).then(begin);
else begin();
