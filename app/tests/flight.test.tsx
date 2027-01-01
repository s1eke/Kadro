// A film's picture flies in from the list it was pressed in. To have it on top meanwhile, NSH takes views out and puts
// them in again. On Android a film in one of them loses its surface so, and often shows nothing from then on.
import { platform } from "os";
import { type App, expect, open, type OpenOptions, test } from "nsh/test";
import { around, fitted } from "../src/player/picture";
import { MS } from "../src/ui/motion";
import { broughtTo, OPENS, pointerAt, windowOpens } from "../src/ui/pointer";

/** Milliseconds: how long the picture flies. */
const FLIGHT = 300;

/** With a film in a playlist that has just been pressed there: on a phone, or in a window. */
async function pressed(where: OpenOptions = { platform: "android", width: 412, height: 915 }) {
  const app = await open("../App.tsx", { ...where, locale: "en-US", clock: {} });
  await app.waitFor("id:library");
  if (where.platform === "android") await app.press("role:tab[Playlists]");
  await app.press("role:button[New playlist…] >> nth=0");
  await app.type("label:Name", "Evenings");
  await app.submit("label:Name");
  await app.waitFor("id:playlist");
  // A form is in front of the page until it has faded.
  await app.clock!.runFor(MS.go);
  await app.press("Add address…");
  await app.type("label:Address", "http://127.0.0.1:18393/Long.mp4");
  await app.submit("label:Address");
  await app.clock!.runFor(MS.go);
  await app.waitFor("label:Address", { state: "gone" });
  await app.clock!.runFor(1000);
  await app.press("Long");
  return app;
}

const WINDOW: OpenOptions = { platform: "linux", width: 1000, height: 800 };

test("on its way back it is over all of the page, where the film is in the list", async () => {
  const app = await pressed(WINDOW);
  await app.waitFor("id:video");
  await app.clock!.runFor(1000);
  await app.keyboard.press("escape");
  await app.waitFor("id:homing");
  const [row, picture] = [app.layout("role:button[Long]")!, app.layout("id:homing")!];
  expect(picture.width / picture.height).toBeCloseTo(16 / 9, 1);
  expect(picture.x).toBeGreaterThan(row.x);
  expect(picture.y).toBeGreaterThan(row.y);
  expect(picture.y + picture.height).toBeLessThan(row.y + row.height);
  // It is there for the way alone.
  await app.waitFor("id:player", { state: "gone" });
  await app.clock!.runFor(MS.come + MS.between + MS.go + 50);
  expect(app.count("id:homing")).toBe(0);
});

test("the way back pressed twice leads out of a film once", async () => {
  const app = await pressed(WINDOW);
  await app.waitFor("id:video");
  await app.clock!.runFor(1000);
  // The second time before the next frame, or the player would be gone: here it does not fade.
  app.clock!.pause();
  await app.press("label:Back");
  await app.press("label:Back");
  app.clock!.resume();
  await app.waitFor("id:player", { state: "gone" });
  await app.clock!.runFor(MS.come + MS.between + MS.go + 50);
  expect(app.count("id:homing")).toBe(0);
  expect(app.count("id:playlist")).toBe(1);
});

/** `tools/test.sh` makes the folder for videos on Linux, with one film in it. Elsewhere it is the user's. */
const ours = platform() === "linux";
const withFilm = ours ? test : test.skip;

/** The library in a window. */
async function library(more: OpenOptions = {}) {
  const app = await open("../App.tsx", { ...WINDOW, locale: "en-US", clock: {}, ...more });
  await app.waitFor(ours ? "role:button[Play, Island]" : "id:library");
  await app.clock!.runFor(1000);
  return app;
}

withFilm("what lies on a picture waits until its film is back", async () => {
  const app = await library();
  const button = "role:button[Play, Island]";
  expect(app.viewStyle(button)!.effectiveOpacity).toBe(1);
  await app.press(button);
  await app.waitFor("id:video");
  await app.clock!.runFor(1000);
  await app.keyboard.press("escape");
  await app.waitFor("id:homing");
  expect(app.viewStyle(button)!.effectiveOpacity).toBe(0);
  await app.clock!.runFor(MS.come / 2);
  expect(app.viewStyle(button)!.effectiveOpacity).toBe(0);
  await app.clock!.runFor(MS.come / 2 + MS.between + 50);
  expect(app.viewStyle(button)!.effectiveOpacity).toBe(1);
});

withFilm("a film that is in before its picture has grown to its place waits behind it", async () => {
  const app = await library();
  app.clock!.pause();
  await app.press("role:button[Play, Island]");
  await app.waitFor("id:video");
  expect(app.viewStyle("id:video")!.opacity).toBe(0);
  await app.clock!.runFor(FLIGHT);
  expect(app.viewStyle("id:video")!.opacity).toBe(0);
  await app.clock!.runFor(MS.come - FLIGHT + 50);
  expect(app.viewStyle("id:video")!.opacity).toBe(1);
});

withFilm("the page does not get dark before the player covers it", async () => {
  const app = await library({ colorScheme: "light" });
  const light = app.spanStyle("text:Library >> nth=0").color;
  app.clock!.pause();
  await app.press("role:button[Play, Island]");
  await app.waitFor("id:video");
  // The page is out of sight for a test. The panel with the queue, which is not open, has the colours of the same look.
  const colour = () => app.spanStyle("text:Queue").color;
  await app.clock!.runFor(FLIGHT);
  expect(colour()).toBe(light);
  await app.clock!.runFor(MS.come - FLIGHT + 50);
  expect(colour()).not.toBe(light);
  app.clock!.resume();
  await app.keyboard.press("escape");
  await app.waitFor("id:player", { state: "gone" });
  expect(app.spanStyle("text:Library >> nth=0").color).toBe(light);
});

test("nor on a tablet, and not for good if that never tells that the player is there", async () => {
  const where: OpenOptions = { platform: "android", width: 1180, height: 820, colorScheme: "light" };
  const app = await open("../App.tsx", { ...where, locale: "en-US", clock: {} });
  await app.waitFor("id:library");
  const light = app.spanStyle("text:Library >> nth=0").color;
  await app.keyboard.press("mod+u");
  await app.type("label:Address", "http://127.0.0.1:18393/Long.mp4");
  app.clock!.pause();
  await app.submit("label:Address");
  await app.waitFor("id:video");
  const colour = () => app.spanStyle("text:Queue").color;
  await app.clock!.runFor(FLIGHT);
  expect(colour()).toBe(light);
  await app.clock!.runFor(1000);
  expect(colour()).not.toBe(light);
  app.clock!.resume();
  await app.back();
  await app.waitFor("id:player", { state: "gone" });
  expect(app.spanStyle("text:Library >> nth=0").color).toBe(light);
});

test("why a film does not play is told in the dark from the first moment on", async () => {
  const app = await library({ colorScheme: "light" });
  const light = app.spanStyle("text:Library >> nth=0").color;
  await app.keyboard.press("mod+u");
  await app.type("label:Address", "http://127.0.0.1:18391/Nowhere.mp4");
  app.clock!.pause();
  await app.submit("label:Address");
  await app.waitFor("Try again");
  expect(app.spanStyle("text:Try again").color).not.toBe(light);
});

test("a film that comes from nowhere on the page waits for nothing", async () => {
  const app = await library();
  app.clock!.pause();
  await app.dropFiles("id:library", [new URL("./films/Lighthouse/Lighthouse%20E01.mkv", import.meta.url).href]);
  await app.waitFor("id:video");
  expect(app.viewStyle("id:video")!.opacity).toBe(1);
});

test("without motion there is no picture on its way", async () => {
  const app = await pressed({ ...WINDOW, reducedMotion: true });
  await app.waitFor("id:video");
  await app.keyboard.press("escape");
  await app.waitFor("id:player", { state: "gone" });
  expect(app.count("id:homing")).toBe(0);
});

test("a pointer that rests points at nothing that comes beneath it", async () => {
  const place = { x: 40, y: 60 };
  // All that is known of it first is where it is.
  expect(broughtTo({ x: 0, y: 0 })).toBe(false);
  pointerAt({ x: 0, y: 0 });
  expect(broughtTo({ x: 0, y: 0 })).toBe(false);
  pointerAt(place);
  // Who hears of the same move first is not known.
  expect(broughtTo(place)).toBe(true);
  await new Promise((resolve) => setTimeout(resolve, 80));
  pointerAt(place);
  expect(broughtTo(place)).toBe(false);
  expect(broughtTo({ x: 41, y: 60 })).toBe(true);
});

test("a window that opens beneath a pointer does not move it", async () => {
  windowOpens();
  pointerAt({ x: 40, y: 61 });
  expect(broughtTo({ x: 40, y: 61 })).toBe(false);
  // The next one is heard of by others first.
  expect(broughtTo({ x: 40, y: 62 })).toBe(false);
  await new Promise((resolve) => setTimeout(resolve, OPENS + 20));
  expect(broughtTo({ x: 40, y: 61 })).toBe(false);
  pointerAt({ x: 40, y: 63 });
  expect(broughtTo({ x: 40, y: 63 })).toBe(true);
});

// The second falls on what the first has opened. The system counts clicks by their place, and tests by what is clicked.
test("of two clicks on a card, a plate or a row the first one counts", async () => {
  const app = await open("./parts/twice.tsx", { platform: "linux", width: 600, height: 500 });
  for (const name of ["Card", "Plate", "Row"]) {
    await app.press(`role:button[${name}]`);
    await app.press(`role:button[${name}]`);
  }
  expect(app.texts("id:asked")).toEqual(["1 1 1"]);
  await app.press("role:button[Plate]");
  expect(app.texts("id:asked")).toEqual(["1 2 1"]);
});

type Views = ReturnType<App["layoutTree"]>;

/** Which one the film is among the views beside it, as the system has them, and so on for all that it is in. */
function places(views: Views): number[] | null {
  for (const [place, view] of views.entries()) {
    const within = view.testID === "video" ? [] : places(view.children);
    if (within) return [place, ...within];
  }
  return null;
}

test("a film that flies in stays where it is among the views", async () => {
  const app = await pressed();
  const first = places(app.layoutTree());
  expect(first).not.toBeNull();
  for (let time = 0; time < FLIGHT + 200; time += 20) {
    await app.clock!.runFor(20);
    expect(places(app.layoutTree())).toEqual(first);
  }
});

test("a film is not put in anew when its size changes on the way", async () => {
  const work = async (time: number) => {
    const app = await pressed();
    await app.clock!.runFor(time);
    const before = app.workCounts();
    await app.setViewport(400, 900);
    return app.workCounts().mountItems - before.mountItems;
  };
  expect(await work(FLIGHT / 3)).toBe(await work(FLIGHT + 50));
});

test("what a film is in holds its way from a card that the window cuts off", () => {
  const room = { width: 412, height: 915 };
  for (const filling of [false, true]) {
    const box = around(fitted({ width: 16, height: 9 }, room, filling), room);
    // No card is larger than the window, and something of it was there to press.
    expect(box.left).toBeLessThanOrEqual(-room.width);
    expect(box.top).toBeLessThanOrEqual(-room.height);
    expect(box.left + box.width).toBeGreaterThanOrEqual(2 * room.width);
    expect(box.top + box.height).toBeGreaterThanOrEqual(2 * room.height);
  }
});

test("the picture is as large as the window lets it be, or fills it", async () => {
  const app = await open("../App.tsx", { platform: "linux", width: 1000, height: 800, locale: "en-US" });
  await app.waitFor("id:library");
  await app.dropFiles("id:library", [new URL("./films/Lighthouse/Lighthouse%20E01.mkv", import.meta.url).href]);
  await app.waitFor("id:video");
  expect(app.layout("id:video")).toMatchObject({ x: 0, y: 119, width: 1000, height: 563 });
  await app.rightClick("id:surface");
  await app.press("Fill the screen");
  expect(app.layout("id:video")).toMatchObject({ x: -211, y: 0, width: 1422, height: 800 });
});

// On Android NSH shows a covered page again as soon as the style of that page itself changes. The system's back then goes
// to the pages under the player, where nobody sees it.
test("another look for the app is no other style for its pages", async () => {
  const app = await open("../App.tsx", {
    platform: "android",
    width: 412,
    height: 915,
    locale: "en-US",
    colorScheme: "light",
  });
  await app.waitFor("id:library");
  const pages = () => ["id:shell", "id:library"].map((page) => app.viewStyle(page));
  const ink = () => app.spanStyle("text:Library >> nth=0").color;
  const [before, light] = [pages(), ink()];
  expect(before[0]).not.toBeNull();
  await app.setColorScheme("dark");
  await app.waitUntil(() => ink() !== light);
  expect(pages()).toEqual(before);
});
