// Where the user is. Two stacks: the shell with the player on top of it, and
// the pages inside the shell.
import type { Crumb, Place } from "kadro-native";
import { computed, type Edges, effect, inputModality, platform, safeArea, untracked, type ViewRef, windowSize } from "nsh";
import { createNavStack } from "nsh/base";

export type Route =
  | { name: "library" }
  | { name: "history" }
  /** The places videos come from. */
  | { name: "files" }
  /** Android: every video on the device. */
  | { name: "device" }
  /** `way`: the folders down to it, itself included, where they are known before it is listed. */
  | { name: "folder"; place: Place; title: string; way?: Crumb[] }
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

/** How high the system's bar at the top is over the pages, for each size of the window, and in the player. */
const tops = new Map<string, number>();
let away: number | undefined;

/**
 * What the system keeps for itself at the shell's edges. In the player its bar is away most of the time, and it is back
 * only a moment after the player went. The pages beneath stay as they are with it, or they would jump.
 */
export const shellArea = computed<Edges>(() => {
  const now = safeArea();
  const size = `${windowSize().width} ${windowSize().height}`;
  const inPlayer = root.routes().length > 1;
  if (inPlayer) away = now.top;
  const top = now.top === away ? tops.get(size) : undefined;
  if (top !== undefined) return { ...now, top };
  if (!inPlayer) {
    away = undefined;
    tops.set(size, now.top);
  }
  return now;
});

/** How far from the window's left side its pages begin: behind the sidebar, or behind its icons. */
export const sideWidth = () => {
  const now = layout();
  return now === "narrow" ? 0 : shellArea().left + (now === "wide" ? (touch ? 264 : 224) : touch ? 72 : 64);
};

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

/** The page that is seen. */
const seen = (): object => (root.routes().length > 1 ? root : nav).routes().at(-1)!;

let inStack: () => number = () => 0;

/** Makes a page that knows its place in the stack. */
export function pageAt<T>(index: () => number, make: () => T): T {
  const before = inStack;
  inStack = index;
  try {
    return make();
  } finally {
    inStack = before;
  }
}

/** For a page: whether another one lies below it, to which it leads back. */
export const useDeep = () => untracked(inStack) > 0;

/** For a page: whether another one lies over it. */
export function useCovered() {
  const mine = inStack;
  return () => mine() < nav.routes().length - 1;
}

let last: ViewRef | undefined;
let settled: object | undefined;

/** Says where the user is on a page: with the keyboard, or with a press that may lead to another page. */
export function keyboardOn(view?: ViewRef) {
  last = view;
  settled = seen();
}

export const keyboardAt = () => last;

/**
 * For what a page consists of: tells whether the first of it is to take the keyboard, now that it is there. It is for
 * those who came from another page by a key, once, unless they went elsewhere on the page meanwhile.
 */
export function useArrival() {
  const page = untracked(seen);
  return () =>
    untracked(() => {
      if (touch || page !== seen() || page === settled) return false;
      settled = page;
      return nav.routes().length > 1 && inputModality() === "keyboard";
    });
}

/** Has the keyboard be where it was when the user comes back to a page. Out of sight, nothing can keep it. */
export function useWaysBack() {
  if (touch) return;
  const places = new WeakMap<object, ViewRef>();
  let page = seen();
  const goBackTo = async (view: ViewRef) => {
    const at = await view.measure();
    // What was scrolled out of sight before the user left would scroll the page now.
    if (!at || at.pagePosition.y + at.bounds.size.height <= 0 || at.pagePosition.y >= windowSize().height) return;
    // The player goes, and this is heard, within one frame. NSH 0.11.1 shows the page below at the end of that on
    // Windows, and until then nothing on it takes the keyboard.
    requestAnimationFrame(() => view.focus());
  };
  effect(() => {
    const now = seen();
    if (now === page) return;
    if (last) places.set(page, last);
    last = undefined;
    page = now;
    const view = places.get(now);
    if (view) void goBackTo(view);
  });
}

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
