// Where the user is. Two stacks: the shell with the player on top of it, and
// the pages inside the shell.
import type { Place } from "kadro-native";
import { computed, platform, windowSize } from "nsh";
import { createNavStack } from "nsh/base";

export type Route =
  | { name: "library" }
  | { name: "history" }
  /** Phones: the places videos come from. */
  | { name: "files" }
  /** Android: every video on the device. */
  | { name: "device" }
  | { name: "folder"; place: Place; title: string }
  | { name: "playlists" }
  | { name: "playlist"; id: number }
  | { name: "settings" }
  /** What others made that is in Kadro. */
  | { name: "notices" };

export const root = createNavStack<{ name: "shell" } | { name: "player" }>([{ name: "shell" }]);
export const nav = createNavStack<Route>([{ name: "library" }]);

/** `narrow`: a bar at the bottom. `rail`: icons at the side, as on a phone on its side. `wide`: names too. */
export const layout = computed<"narrow" | "rail" | "wide">(() => {
  const { width, height } = windowSize();
  // A Mac's window buttons stand where the sidebar begins, and are wider than a rail.
  if (platform.os === "macos") return width < 700 ? "narrow" : "wide";
  return width < 640 ? "narrow" : width < 900 || height < 480 ? "rail" : "wide";
});

/** Phones and tablets: larger targets, sheets, the system's headers. */
export const touch = !platform.desktop;

/** Room for things next to what they belong to: a menu at its button, the queue beside the picture. On phones they come up from the lower edge. */
export const roomy = () => !touch || layout() === "wide";

/** Shows a page as the start of a way of its own. Without a sidebar, that way begins at the tab it belongs to. */
export function open(route: Route) {
  const start = TABS[route.name];
  const way = layout() === "narrow" && start !== route.name ? [{ name: start }, route] : [route];
  if (JSON.stringify(nav.routes()) !== JSON.stringify(way)) nav.setRoutes(way);
}

export type Tab = "library" | "files" | "playlists" | "settings";

const TABS: Record<Route["name"], Tab> = {
  library: "library",
  history: "library",
  files: "files",
  device: "files",
  folder: "files",
  playlists: "playlists",
  playlist: "playlists",
  settings: "settings",
  notices: "settings",
};

export const tab = computed<Tab>(() => TABS[nav.routes()[0]!.name]);

/** There is no way back from here but to the library, or out of the app. */
export const atStart = () => nav.routes().length === 1 && nav.routes()[0]!.name !== "library";

const left = new Map<Tab, readonly Route[]>();

/** Changes the tab. Each is found where it was left; the one that is open goes back to its start. */
export function openTab(next: Tab) {
  const now = tab();
  if (next === now) {
    // What a window with a sidebar opened need not start there.
    if (nav.routes()[0]!.name === next) nav.popToRoot();
    else nav.setRoutes([{ name: next }]);
    return;
  }
  left.set(now, nav.routes());
  nav.setRoutes([...(left.get(next) ?? [{ name: next }])]);
}
