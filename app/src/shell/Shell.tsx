import { computed, effect, Keyboard, keymap, platform, signal, Text, View } from "nsh";
import { NavPage, NavStack } from "nsh/base";
import { t } from "nsh/i18n";
import { BackHandler } from "nsh/mobile";
import { atStart, layout, nav, open, openTab, pageAt, type Route, shellArea, touch, useWaysBack } from "../nav";
import { DevicePage, FilesPage } from "../pages/FilesPage";
import { FolderPage } from "../pages/FolderPage";
import { HistoryPage } from "../pages/HistoryPage";
import { LibraryPage } from "../pages/LibraryPage";
import { NoticesPage } from "../pages/NoticesPage";
import { PlaylistPage } from "../pages/PlaylistPage";
import { PlaylistsPage } from "../pages/PlaylistsPage";
import { SettingsPage } from "../pages/SettingsPage";
import { playerShown } from "../player/queue";
import { addressAsk } from "../store/asks";
import { playlists, useCovers } from "../store/library";
import { addFolder, openFiles, playDropped } from "../store/open";
import { addDropped } from "../store/playlists";
import { HOME, type Homing, homing } from "../ui/flight";
import { Icon, type IconName } from "../ui/icon";
import { Light } from "../ui/light";
import { SURFACE } from "../ui/menu";
import { appear, FADE_AWAY, FLIES, rise, useStay } from "../ui/motion";
import { Ground } from "../ui/page";
import { Still } from "../ui/picture";
import { useMenuBar } from "./menuBar";
import { Sidebar } from "./Sidebar";
import { Tabs } from "./Tabs";

function pageOf(route: Route) {
  switch (route.name) {
    case "library":
      return <LibraryPage />;
    case "history":
      return <HistoryPage />;
    case "files":
      return <FilesPage />;
    case "device":
      return <DevicePage />;
    case "folder":
      return <FolderPage place={route.place} title={route.title} way={route.way} />;
    case "playlists":
      return <PlaylistsPage />;
    case "playlist":
      return <PlaylistPage id={route.id} />;
    case "settings":
      return <SettingsPage />;
    case "notices":
      return <NoticesPage />;
  }
}

/** Everything but the player. */
export function Shell() {
  const dropping = signal(false);
  const held = useStay(dropping);
  /** The playlist that is seen: it takes what is dropped. Elsewhere that plays. */
  const list = computed(() => {
    const route = nav.routes().at(-1)!;
    return route.name === "playlist" ? playlists().find((list) => list.id === route.id) : undefined;
  });
  keymap.bind("mod+o", () => void openFiles());
  keymap.bind("mod+shift+o", () => void addFolder());
  keymap.bind("mod+u", () => addressAsk.set({}));
  keymap.bind("mod+,", () => open({ name: "settings" }));
  useMenuBar();
  useWaysBack();
  useCovers();
  // Back leads to the library first, and out of the app from there.
  effect(() => {
    if (platform.os !== "android" || !atStart() || playerShown()) return;
    return BackHandler.on("press", () => {
      openTab("library");
      return true;
    });
  });
  // The keyboard a search brought up has no business on the page of what was found.
  effect(() => {
    nav.routes();
    playerShown();
    if (touch) Keyboard.dismiss();
  });
  return (
    <NavPage testID="shell" headerVisible={false} class="flex-1">
      <Ground />
      <View
        class="flex-1"
        accessibilityElementsHidden={playerShown()}
        onFileDragEnter={() => dropping.set(true)}
        onFileDragLeave={() => dropping.set(false)}
        onFileDrop={(given) => {
          dropping.set(false);
          const to = list();
          void (to ? addDropped(to, given) : playDropped(given));
        }}
      >
        {/* Behind the sidebar, and behind what a phone keeps for itself at its edges. A page has its own. */}
        <Light />
        <View class="flex-1 flex-row">
          <If when={layout() !== "narrow"}>
            <Sidebar />
          </If>
          {/* The pages' system headers know nothing of a status bar above a stack inside a page. The `env()` of a page
              has its bars only a moment after it shows, at which it would jump: hence `shellArea()`, here and beside. */}
          <View class="min-w-0 flex-1" style={{ paddingTop: shellArea().top, paddingRight: shellArea().right }}>
            <NavStack state={nav} class="flex-1">
              {(route, index) => pageAt(index, () => pageOf(route))}
            </NavStack>
          </View>
        </View>
        <If when={layout() === "narrow"}>
          <Tabs />
        </If>
        <If when={held()}>
          <Held leaving={!dropping()} icon={list() ? "list-plus" : "play"}>
            {list() ? t("playlist.drop", { name: list()!.name }) : t("open.drop")}
          </Held>
        </If>
        <If when={homing()}>{(way) => <Coming way={way()} />}</If>
      </View>
    </NavPage>
  );
}

/** The picture of a film on its way out of the player. Then it makes way for the one that it came down on. */
function Coming(props: { way: Homing }) {
  const look = () => props.way.look();
  return (
    <View
      testID="homing"
      class={`pointer-events-none absolute ${FADE_AWAY} ${props.way.landed ? "opacity-0" : ""}`}
      style={props.way.box}
      accessibilityElementsHidden
    >
      <Still
        src={look().src}
        title={look().title}
        plain={look().plain}
        class={look().class}
        group={HOME}
        shared={props.way.film}
        flies={FLIES}
      />
    </View>
  );
}

/** Says what becomes of the files that are held over the window. */
function Held(props: { leaving: boolean; icon: IconName; children: string }) {
  const [shade, card] = [appear(), rise()];
  return (
    <View class="pointer-events-none absolute inset-0" style={shade}>
      <View class={`flex-1 items-center justify-center bg-scrim px-6 ${FADE_AWAY} ${props.leaving ? "opacity-0" : ""}`}>
        <View class={`max-w-full flex-row items-center gap-3.5 px-6 py-5 ${SURFACE}`} style={{ transform: card }}>
          <Icon name={props.icon} />
          <Text class="min-w-0 shrink text-heading font-semibold text-popover-foreground">{props.children}</Text>
        </View>
      </View>
    </View>
  );
}
