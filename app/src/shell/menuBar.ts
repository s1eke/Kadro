// A Mac's menu bar, where people look for what an app can do and which keys do
// it. The other desktops have no such place: the app's own menus and the list
// in the settings tell the same there.
import { effect, platform } from "nsh";
import { Menu, type MenuItem } from "nsh/desktop";
import { t } from "nsh/i18n";
import { open, root, type Route } from "../nav";
import { type Commands, inPlayer } from "../player/commands";
import { KEYS } from "../player/keys";
import { startPlaylist } from "../store/actions";
import { addressAsk, serverAsk } from "../store/asks";
import { addFolder, openFiles } from "../store/open";
import type { Entry } from "../ui/menu";

/** The keys a menu may take. It comes before text fields, which need the others for themselves. */
const ITS_OWN = /^mod\+(?:shift\+)?[a-z0-9,]$/;

const LINE: MenuItem = { type: "separator" };

/** Entries of the app's menus as the system's. */
function told(entries: Entry[]): MenuItem[] {
  return entries.flatMap((entry) => {
    if (!entry) return [];
    if (entry === "-") return [LINE];
    const { label, keys, checked, disabled, run, more } = entry;
    if (more) return [{ label, disabled, submenu: told(more()) }];
    return [{ label, checked, disabled, onSelect: run, shortcut: keys && ITS_OWN.test(keys) ? keys : undefined }];
  });
}

/** What a group of the player's keys does. Without a player there is nothing to do it to. */
function group(title: (typeof KEYS)[number]["title"], player: Commands | null): Entry[] {
  return KEYS.filter((group) => group.title === title).flatMap(({ of }) =>
    of.map(({ command, keys }) => ({
      label: t(`command.${command}`),
      keys: keys[0],
      disabled: !player?.can(command),
      run: () => player?.run[command](),
    })),
  );
}

export function useMenuBar() {
  if (platform.os !== "macos") return;
  const asks = (label: string) => t("menu.asks", { label });
  const show = (route: Route) => () => {
    root.popToRoot();
    open(route);
  };
  effect(() => {
    const player = inPlayer();
    Menu.setApplicationMenu([
      {
        label: "Kadro",
        submenu: [
          { role: "about" },
          LINE,
          { label: asks(t("nav.settings")), shortcut: "mod+,", onSelect: show({ name: "settings" }) },
          LINE,
          { role: "hide" },
          { role: "hideOthers" },
          { role: "showAll" },
          LINE,
          { role: "quit" },
        ],
      },
      {
        label: t("menu.file"),
        submenu: told([
          { label: asks(t("open.file")), keys: "mod+o", run: () => void openFiles() },
          { label: asks(t("open.address")), keys: "mod+u", run: () => addressAsk.set({}) },
          "-",
          { label: asks(t("open.folder")), keys: "mod+shift+o", run: () => void addFolder() },
          { label: asks(t("server.add")), run: () => serverAsk.set({}) },
          { label: t("playlist.newMenu"), run: () => void startPlaylist() },
        ]),
      },
      {
        label: t("menu.view"),
        submenu: told([
          { label: t("nav.library"), keys: "mod+1", run: show({ name: "library" }) },
          { label: t("nav.history"), keys: "mod+2", run: show({ name: "history" }) },
        ]),
      },
      {
        label: t("keys.play"),
        submenu: told([
          ...group("keys.play", player),
          "-",
          ...group("keys.move", player),
          "-",
          {
            label: t("keys.speed"),
            disabled: !player,
            more: () => [...group("keys.speed", player), "-", ...(player?.speeds() ?? [])],
          },
        ]),
      },
      {
        label: t("keys.picture"),
        submenu: told([...group("keys.picture", player), "-", ...(player?.toggles() ?? [])]),
      },
      {
        label: t("keys.subtitles"),
        submenu: told([...group("keys.subtitles", player), "-", ...(player?.tracks() ?? [])]),
      },
    ]);
  });
}
