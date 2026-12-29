import { effect, Keyboard, keymap, platform, signal, Text, View } from "nsh";
import { NavPage, NavStack } from "nsh/base";
import { t } from "nsh/i18n";
import { BackHandler } from "nsh/mobile";
import { atStart, layout, nav, open, openTab, touch, useWaysBack } from "../nav";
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
import { addFolder, openFiles, pathsOf, playPaths } from "../store/open";
import { Icon } from "../ui/icon";
import { SURFACE } from "../ui/menu";
import { useMenuBar } from "./menuBar";
import { Sidebar } from "./Sidebar";
import { Tabs } from "./Tabs";

/** Everything but the player. */
export function Shell() {
  const dropping = signal(false);
  keymap.bind("mod+o", () => void openFiles());
  keymap.bind("mod+shift+o", () => void addFolder());
  keymap.bind("mod+u", () => addressAsk.set(true));
  keymap.bind("mod+,", () => open({ name: "settings" }));
  useMenuBar();
  useWaysBack();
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
    <NavPage headerVisible={false} class="flex-1 bg-background">
      <View
        class="flex-1"
        onFileDragEnter={() => dropping.set(true)}
        onFileDragLeave={() => dropping.set(false)}
        onFileDrop={({ uris }) => {
          dropping.set(false);
          void playPaths(pathsOf(uris));
        }}
      >
        <View class="flex-1 flex-row">
          <If when={layout() !== "narrow"}>
            <Sidebar />
          </If>
          {/* The pages' system headers know nothing of a status bar above a stack inside a page. */}
          <View class="min-w-0 flex-1 pr-[env(safe-area-inset-right)] pt-[env(safe-area-inset-top)]">
            <NavStack state={nav} class="flex-1">
              {(route) => {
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
                    return <FolderPage place={route.place} title={route.title} />;
                  case "playlists":
                    return <PlaylistsPage />;
                  case "playlist":
                    return <PlaylistPage id={route.id} />;
                  case "settings":
                    return <SettingsPage />;
                  case "notices":
                    return <NoticesPage />;
                }
              }}
            </NavStack>
          </View>
        </View>
        <If when={layout() === "narrow"}>
          <Tabs />
        </If>
        <If when={dropping()}>
          <View class="pointer-events-none absolute inset-0 items-center justify-center bg-scrim">
            <View class={`flex-row items-center gap-3 rounded-panel px-5 py-4 ${SURFACE}`}>
              <Icon name="play" />
              <Text class="text-heading font-semibold text-popover-foreground">{t("open.drop")}</Text>
            </View>
          </View>
        </If>
      </View>
    </NavPage>
  );
}
