// What is said at the lower edge: how long it stays, and where it stands.
import { type App, describe, expect, open, type OpenOptions, test } from "nsh/test";
import { MS } from "../src/ui/motion";

test("a message goes by itself, but not from under the pointer", async () => {
  const app = await open("./parts/messages.tsx", { platform: "linux", width: 800, height: 600, clock: {} });
  await app.press("label:Say one with a button");
  await app.clock!.runFor(500);
  await app.hover("It is gone");
  await app.clock!.runFor(20_000);
  expect(app.shows("It is gone")).toBe(true);
  // It goes when its button is pressed. The pointer is on nothing then, and the next one stays no longer than others.
  await app.press("Bring it back");
  await app.clock!.runFor(1000);
  expect(app.shows("It is gone")).toBe(false);
  await app.press("label:Say one without");
  await app.clock!.runFor(3000);
  expect(app.shows("It is back")).toBe(true);
  await app.clock!.runFor(2000);
  expect(app.shows("It is back")).toBe(false);
});

test("only lines at the lower edge are looked for ahead", async () => {
  // Signs and songs have places of their own. In a typeset script thousands of them come while a message is there.
  const cue = (text: string, start: number, end: number, y: number | null = null) => {
    const span = { text, bold: false, italic: false, underline: false, color: null, scale: 1 };
    return { start, end, align: 2, x: y && 0.5, y, spans: [span], pictures: [] };
  };
  const signs = [1.5, 2, 2.5, 3, 3.5].map((start) => cue(`Sign ${start}`, start, start + 0.5, 0.3));
  const cues = [...signs, cue("Now", 0, 2), cue("Soon", 3.2, 5), cue("With it", 4, 5), cue("Late", 7, 8)];
  const app = await open("./parts/ahead.tsx", {
    platform: "linux",
    clock: {},
    modules: { "kadro-native": { "Subtitles.read": [{ language: null, cues }] } },
  });
  await app.waitFor("text:Now / Sign 3 + Soon / Soon + With it");
});

test("a film without a picture says so in the place of what it waits for", async () => {
  const app = await open("./parts/cards.tsx", { platform: "linux", width: 1180, height: 760, locale: "en-US" });
  await app.waitFor("text:/^Buffering/");
  await app.press("label:There is no picture");
  await app.waitFor("id:unseen");
  // Two would lie on each other.
  await app.waitFor("text:/^Buffering/", { state: "gone" });
  // Subtitles and messages stand above the one that is left.
  const { height } = app.layout("id:unseen")!;
  await app.waitUntil(() => app.texts("id:card")[0] === String(height));
});

describe("over a film", () => {
  const here = (name: string) => new URL(`./${encodeURI(name)}`, import.meta.url).href;
  const HEIGHT = 760;

  /** What `lines.srt` has in the first seconds, with half a second of nothing before each. */
  const LINES = [
    "One line.",
    "Two lines,\nthe second below the first.",
    "Here is one that nobody divided: it is too long for the picture, so it goes on in another line and, long as it is, in a third.",
  ];

  /** A film that nothing decodes, with those lines. */
  async function plays(more: OpenOptions = {}) {
    const app = await open("../App.tsx", { platform: "linux", width: 1180, height: HEIGHT, locale: "en-US", ...more });
    await app.waitFor("id:library");
    await app.dropFiles("id:library", [here("films/Harbour (2019).mp4")]);
    await app.waitFor("id:player");
    await app.dropFiles("id:play", [here("lines.srt")]);
    return app;
  }
  /** Has it say that there is no film in there. */
  async function says(app: App) {
    await app.dropFiles("id:play", [here("messages.test.tsx")]);
    await app.waitFor("role:alert");
  }
  /** How far above the window's lower edge the message is. */
  const above = (app: App) => {
    const { y, height } = app.layout("role:alert")!;
    return HEIGHT - y - height;
  };
  /** How high a text is. It is there nine times: eight are its outline. */
  const high = (app: App, text: string) => app.layout(`text:${text} >> nth=0`)!.height;

  test("a message stands over the controls, and over the lines that are there", async () => {
    const app = await plays();
    await says(app);
    const free = above(app);
    expect(free).toBe(140);
    // With the controls lines begin 112 points above the edge. The message goes up for them, and never down.
    let up = free;
    for (const text of LINES) {
      // They come half a second earlier.
      await app.keyboard.press(",");
      await app.waitFor(`text:${text}`);
      await app.waitUntil(() => above(app) > up);
      up = 112 + high(app, text) + 12;
      expect(above(app)).toBe(up);
      await app.keyboard.press(",");
      await app.waitFor(`text:${text}`, { state: "gone" });
      expect(above(app)).toBe(up);
    }
    expect(up).toBeGreaterThan(200);
    // A window of another size has other places.
    await app.setViewport(1180, HEIGHT - 60);
    expect(above(app)).toBe(free + 60);
  });

  test("a message lies on no controls while the player goes or comes", async () => {
    const app = await plays({ clock: {} });
    await says(app);
    expect(above(app)).toBe(140);
    await app.keyboard.press("escape");
    await app.waitFor("id:player", { state: "gone" });
    expect(above(app)).toBe(140);
    // Then it stands at the edge of the page, until there is a film again.
    await app.clock!.runFor(MS.go + 50);
    expect(above(app)).toBe(24);
    await app.dropFiles("id:library", [here("films/Harbour (2019).mp4")]);
    await app.waitFor("id:player");
    await app.clock!.runFor(50);
    expect(above(app)).toBe(140);
  });

  /** A phone with a film that is paused at its start, two seconds into its one line. */
  async function onPhone() {
    const app = await open("../App.tsx", { platform: "android", width: 412, height: 915, locale: "en-US", network: "live" });
    await app.waitFor("id:library");
    // The library asks for one only while no films are on this computer.
    await app.press("Files");
    await app.press("Open address");
    await app.type("label:Address", "http://127.0.0.1:18391/Lighthouse/Lighthouse%20E01.mkv");
    await app.submit("label:Address");
    await app.waitFor("id:player");
    // A form has the keyboard until it has faded.
    await app.waitFor("label:Address", { state: "gone" });
    // Paused, it keeps its controls.
    await app.keyboard.press("space");
    for (let n = 0; n < 4; n++) await app.keyboard.press(",");
    await app.waitFor("text:Good morning.", { timeout: 10_000 });
    return app;
  }
  const boxOf = (app: App, what: string) => {
    const { y, height } = app.layout(what)!;
    return { top: y, bottom: y + height, high: height };
  };
  const LINE = "text:Good morning. >> nth=0";

  test("on a phone it stands beneath the line, and on its side above all that is pressed", async () => {
    const app = await onPhone();
    await app.keyboard.press("i");
    await app.waitFor("text:Network");
    // The facts end above the button that plays, if the phone is small too.
    await app.setViewport(412, 640);
    expect(boxOf(app, "id:facts").bottom).toBeLessThan(boxOf(app, "id:play").top);
    await app.setViewport(412, 915);
    await app.press("label:Copy");
    await app.waitFor("role:status");
    expect(boxOf(app, "role:status").top).toBeGreaterThan(boxOf(app, LINE).bottom);
    // The phone is turned while it is there. Then it stands between the title and the button that plays.
    await app.setViewport(915, 412);
    await app.waitUntil(() => boxOf(app, "role:status").bottom < boxOf(app, "id:play").top);
    expect(boxOf(app, "role:status").top).toBeGreaterThanOrEqual(boxOf(app, "role:header[Lighthouse E01]").bottom);
    // Nor does it lie on the facts, and they end before that button, above the seek bar and above two lines.
    const facts = app.layout("id:facts")!;
    expect(app.layout("role:status")!.x).toBeGreaterThanOrEqual(facts.x + facts.width);
    expect(app.layout("id:play")!.x).toBeGreaterThanOrEqual(facts.x + facts.width);
    expect(app.layout("id:seek")!.y).toBeGreaterThanOrEqual(facts.y + facts.height);
    expect(facts.y + facts.height).toBeLessThanOrEqual(412 - 88 - 2 * boxOf(app, LINE).high);
  });

  test("on a small phone on its side a message leaves the button that plays free", async () => {
    const app = await onPhone();
    await app.keyboard.press("i");
    await app.press("label:Copy");
    await app.waitFor("role:status");
    await app.keyboard.press("i");
    await app.setViewport(568, 320);
    // The button has made way for two lines, so the message goes up over the row of the title.
    await app.waitUntil(() => boxOf(app, "role:status").bottom <= boxOf(app, "id:play").top);
    expect(boxOf(app, "role:status").top).toBeGreaterThan(0);
  });

  test("on a small phone the button that plays leaves room for two lines", async () => {
    const app = await onPhone();
    const plays = () => boxOf(app, "id:play");
    // Upright they are at the lower edge of the picture, which is not high there.
    await app.setViewport(320, 568);
    const line = boxOf(app, LINE);
    expect(plays().bottom).toBeLessThan(line.bottom - 2 * line.high - 4);
    await app.setViewport(568, 320);
    const there = plays();
    // With the controls lines begin 88 points above the edge there.
    expect(there.bottom).toBeLessThanOrEqual(320 - 88 - 2 * boxOf(app, LINE).high);
    expect(there.top).toBeGreaterThanOrEqual(52);
    // It is where it is while nobody speaks, too.
    await app.keyboard.press("/");
    await app.waitFor("text:Good morning.", { state: "gone" });
    expect(plays()).toEqual(there);
    // Without subtitles it has the middle.
    await app.keyboard.press("alt+h");
    await app.waitUntil(() => plays().top + plays().high / 2 === 160);
  });
});
