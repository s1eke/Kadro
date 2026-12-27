// What people do with the app, on the real core with an empty library. Nothing decodes in these runs: what plays is
// tested in `crates/kadro-gst`.
import { type App, describe, expect, open, test } from "nsh/test";

/** The address of a sample film, or of a folder of them. */
const film = (name: string) => new URL(`./films/${encodeURI(name)}`, import.meta.url).href;

const EPISODES = ["Lighthouse E01", "Lighthouse E02", "Lighthouse E03", "Lighthouse E10"];

async function start(more = {}) {
  const app = await open("../App.tsx", { platform: "linux", width: 1180, height: 760, locale: "en-US", ...more });
  await app.waitFor("id:library");
  return app;
}

/** The titles among the texts, in the order they stand in. */
const titles = (app: App) => app.texts().filter((text) => text.startsWith("Lighthouse"));

async function choose(app: App, title: string, ...path: string[]) {
  await app.rightClick(title);
  for (const entry of path) {
    await app.waitFor(`role:menuitem[${entry}]`);
    await app.press(`role:menuitem[${entry}]`);
  }
}

describe("the queue", () => {
  test("is a folder dropped on the window, in the order people count", async () => {
    const app = await start();
    await app.dropFiles("id:library", [film("Lighthouse")]);
    await app.waitFor("1/4");
    await app.keyboard.press("l");
    await app.waitFor("Lighthouse E10");
    expect(titles(app).slice(0, 4)).toEqual(EPISODES);
    await app.keyboard.press("pagedown");
    await app.waitFor("2/4");
    await app.press("Lighthouse E10");
    await app.waitFor("4/4");
    // There is nothing after the last.
    await app.keyboard.press("pagedown");
    expect(app.shows("4/4")).toBe(true);
    await app.keyboard.press("escape");
    await app.keyboard.press("escape");
    await app.waitFor("id:library");
  });

  test("is what lies beside a film that is dropped alone", async () => {
    const app = await start();
    await app.dropFiles("id:library", [film("Lighthouse/Lighthouse E03.mkv")]);
    await app.waitFor("3/4");
    expect(titles(app)).toContain("Lighthouse E03");
  });

  test("lets a film come next, and another go", async () => {
    const app = await start();
    await app.dropFiles("id:library", [film("Lighthouse")]);
    await app.waitFor("1/4");
    await app.keyboard.press("l");
    await app.waitFor("Lighthouse E10");
    await choose(app, "Lighthouse E10", "Play next");
    await app.waitFor("1/5");
    expect(titles(app).slice(0, 5)).toEqual(["Lighthouse E01", "Lighthouse E10", ...EPISODES.slice(1)]);
    await choose(app, "Lighthouse E02", "Remove from the queue");
    await app.waitFor("1/4");
    expect(titles(app)).not.toContain("Lighthouse E02");
  });

  test("stays empty for what is no video", async () => {
    const app = await start();
    await app.dropFiles("id:library", [film("Lighthouse/notes.txt")]);
    await app.waitFor("There is no video to play in there");
    expect(app.shows("id:player")).toBe(false);
  });
});

test("the speed follows its keys, and stays within its bounds", async () => {
  const app = await start();
  await app.dropFiles("id:library", [film("Harbour (2019).mp4")]);
  await app.waitFor("Harbour (2019)");
  const shown = () => app.texts("id:speed-open")[0];
  expect(shown()).toBe("1×");
  await app.keyboard.press("c");
  await app.keyboard.press("c");
  await app.waitUntil(() => shown() === "1.2×");
  await app.keyboard.press("z");
  await app.waitUntil(() => shown() === "1×");
  for (let n = 0; n < 12; n++) await app.keyboard.press("x");
  await app.waitUntil(() => shown() === "0.25×");
});

describe("a playlist", () => {
  /** With all four in it, on its page. */
  async function filled() {
    const app = await start();
    await app.dropFiles("id:library", [film("Lighthouse")]);
    await app.waitFor("1/4");
    await app.keyboard.press("l");
    await app.waitFor("Lighthouse E10");
    await choose(app, "Lighthouse E01", "Add to playlist", "New playlist…");
    await app.type("label:Name", "Evenings");
    await app.submit("label:Name");
    await app.waitFor("Added to Evenings");
    for (const title of EPISODES.slice(1)) {
      await choose(app, title, "Add to playlist", "Evenings");
      await app.waitFor("Added to Evenings");
    }
    await app.keyboard.press("escape");
    await app.keyboard.press("escape");
    await app.waitFor("id:library");
    await app.press("Evenings");
    await app.waitFor("id:playlist");
    await app.waitUntil(() => titles(app).length === 4);
    return app;
  }

  test("is made from the queue, and keeps its order", async () => {
    const app = await filled();
    expect(titles(app)).toEqual(EPISODES);
    expect(app.texts().join(" ")).toContain("4 videos");
    await choose(app, "Lighthouse E10", "Move up");
    await app.waitUntil(() => titles(app)[2] === "Lighthouse E10");
    await app.drag("Lighthouse E01", "Lighthouse E03");
    await app.waitUntil(() => titles(app)[0] !== "Lighthouse E01");
    const order = titles(app);
    // It is kept, not only shown.
    await app.press("Library");
    await app.press("Evenings");
    await app.waitUntil(() => titles(app).length === 4);
    expect(titles(app)).toEqual(order);
    await app.press("Play all");
    await app.waitFor("1/4");
    expect(titles(app)).toContain(order[0]!);
  });

  test("loses a film, its name, and is gone after a question", async () => {
    const app = await filled();
    await choose(app, "Lighthouse E02", "Remove from playlist");
    await app.waitUntil(() => titles(app).length === 3);
    await app.rightClick("role:link[Evenings]");
    await app.press("role:menuitem[Rename]");
    await app.keyboard.press("mod+a");
    await app.type("label:Name", "Nights");
    await app.submit("label:Name");
    await app.waitFor("role:link[Nights]");
    await app.rightClick("role:link[Nights]");
    await app.press("role:menuitem[Delete]");
    await app.waitFor("Delete “Nights”?");
    await app.press("Cancel");
    expect(app.shows("role:link[Nights]")).toBe(true);
    await app.rightClick("role:link[Nights]");
    await app.press("role:menuitem[Delete]");
    await app.press("role:button[Delete]");
    await app.waitFor("role:link[Nights]", { state: "gone" });
    expect(app.shows("id:playlist")).toBe(false);
  });
});

describe("an address", () => {
  test("is named by what it ends with", async () => {
    const app = await start();
    await app.keyboard.press("mod+u");
    await app.type("label:Address", "https://example.com/films/The%20Harbour.mkv?key=1");
    await app.submit("label:Address");
    await app.waitFor("id:player");
    expect(app.texts()).toContain("The Harbour");
  });

  test("that is not complete is not opened", async () => {
    const app = await start();
    await app.keyboard.press("mod+u");
    await app.type("label:Address", "ftp:/films");
    await app.waitFor("This address is not complete. It starts with https:// or http://.");
    await app.submit("label:Address");
    expect(app.shows("id:player")).toBe(false);
  });
});

test("a server that does not answer keeps the form open, and says so", async () => {
  const app = await start();
  await app.press("role:button[Add server] >> nth=0");
  await app.type("label:Address", "http://127.0.0.1:9/dav");
  await app.press("Connect");
  await app.waitFor("The server cannot be reached. Check the address and the network.", { timeout: 20_000 });
  // The message goes as soon as something changes.
  await app.type("label:User name", "k");
  expect(app.texts().join(" ")).not.toContain("cannot be reached");
  await app.press("Cancel");
  await app.waitFor("Connect", { state: "gone" });
});
