// What people do with the app, on the real core with an empty library. Nothing decodes in these runs: what plays is
// tested in `crates/kadro-gst`.
import { type App, describe, expect, open, test } from "nsh/test";
import { pathsOf } from "../src/store/open";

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
  // The menu before this one may still be leaving, and has the same entries.
  await app.waitFor("role:menuitem", { state: "gone" });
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

  test("stays empty for what is no video, or not there", async () => {
    const app = await start();
    await app.dropFiles("id:library", [film("Lighthouse/notes.txt")]);
    await app.waitFor("There is no video to play in there");
    await app.dropFiles("id:library", [film("Gone.mp4")]);
    await app.waitFor("There is no such file. It may have been renamed or deleted.");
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

describe("a speed that was set", () => {
  const shown = (app: App) => app.texts("id:speed-open")[0];
  async function plays(app: App, name: string) {
    await app.dropFiles("id:library", [film(name)]);
    await app.waitFor("id:speed-open");
  }
  async function leaves(app: App) {
    await app.keyboard.press("escape");
    await app.waitFor("id:player", { state: "gone" });
  }

  test("is that of the films after it, but for those that had another", async () => {
    const app = await start();
    await plays(app, "Lighthouse");
    for (let n = 0; n < 5; n++) await app.keyboard.press("c");
    await app.waitUntil(() => shown(app) === "1.5×");
    // The next of the queue, and one that is opened by itself.
    await app.keyboard.press("pagedown");
    await app.waitFor("2/4");
    await app.waitUntil(() => shown(app) === "1.5×");
    await leaves(app);
    await plays(app, "Harbour (2019).mp4");
    await app.waitUntil(() => shown(app) === "1.5×");
    for (let n = 0; n < 5; n++) await app.keyboard.press("c");
    await app.waitUntil(() => shown(app) === "2×");
    await leaves(app);
    await plays(app, "Lighthouse/Lighthouse E02.mkv");
    await app.waitUntil(() => shown(app) === "1.5×");
    await leaves(app);
    await plays(app, "Lighthouse/Lighthouse E03.mkv");
    await app.waitUntil(() => shown(app) === "2×");
    // The usual one is one as well, when it is asked for. In a queue it goes for those that had another, too.
    await app.keyboard.press("z");
    await app.waitUntil(() => shown(app) === "1×");
    await app.waitFor("3/4");
    await app.keyboard.press("pageup");
    await app.waitFor("2/4");
    await app.waitUntil(() => shown(app) === "1×");
    await leaves(app);
    await plays(app, "Harbour (2019).mp4");
    await app.waitUntil(() => shown(app) === "2×");
  });

  test("goes for its film alone where none is to be remembered", async () => {
    const app = await start();
    await app.press("Settings");
    await app.press("role:switch[Remember the speed]");
    await app.press("Library");
    await app.waitFor("id:library");
    await plays(app, "Lighthouse");
    await app.keyboard.press("c");
    await app.waitUntil(() => shown(app) === "1.1×");
    await app.keyboard.press("pagedown");
    await app.waitFor("2/4");
    await app.waitUntil(() => shown(app) === "1×");
    await app.keyboard.press("pageup");
    await app.waitFor("1/4");
    expect(shown(app)).toBe("1×");
  });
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
    // Read from the files: none of them was played to a point where the library knows it.
    await app.waitFor("23:30");
    expect(app.texts()).toContain("4 videos · 1 h 37 min");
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

  test("is played from the button above its rows, and marks what was on last", async () => {
    const app = await filled();
    const marked = () => EPISODES.filter((title) => app.accessibility(`role:button[/^${title}/]`)?.selected);
    await app.press("Lighthouse E01");
    await app.waitFor("1/4");
    await app.keyboard.press("pagedown");
    await app.waitFor("2/4");
    await app.keyboard.press("escape");
    await app.waitFor("id:playlist");
    await app.waitUntil(() => marked().length === 1);
    expect(marked()).toEqual(["Lighthouse E02"]);
    // The keyboard is where the film was pressed: in the first row.
    await app.keyboard.press("up");
    await app.keyboard.press("enter");
    await app.waitFor("1/4");
  });

  test("opens when it is made, and takes what is dropped there", async () => {
    const app = await start();
    await app.press("role:button[New playlist…] >> nth=0");
    await app.type("label:Name", "Evenings");
    await app.submit("label:Name");
    await app.waitFor("Add files…");
    await app.dropFiles("id:playlist", [film("Lighthouse")]);
    await app.waitUntil(() => titles(app).length === 4);
    expect(titles(app)).toEqual(EPISODES);
    expect(app.shows("id:player")).toBe(false);
    await app.dropFiles("id:playlist", [film("Harbour (2019).mp4")]);
    await app.waitFor("Harbour (2019)");
    await app.dropFiles("id:playlist", [film("Lighthouse/notes.txt")]);
    await app.waitFor("There is no video to play in there");
  });

  test("lies among the others where no sidebar has room, and opens from there", async () => {
    const app = await start({ width: 412 });
    await app.press("role:tab[Playlists]");
    await app.press("role:button[New playlist…] >> nth=0");
    await app.type("label:Name", "Evenings");
    await app.submit("label:Name");
    await app.waitFor("id:playlist");
    await app.press("role:button[Back]");
    await app.press("role:button[Evenings, Empty]");
    await app.dropFiles("id:playlist", [film("Lighthouse")]);
    await app.waitUntil(() => titles(app).length === 4);
    await app.press("role:button[Back]");
    await app.press("role:button[/^Evenings, 4 videos/]");
    await app.waitFor("id:playlist");
    expect(titles(app)).toEqual(EPISODES);
  });

  test("has its name in the bar as soon as the large one is out of sight", async () => {
    const app = await start({ width: 412, height: 500 });
    await app.press("role:tab[Playlists]");
    await app.press("role:button[New playlist…] >> nth=0");
    await app.type("label:Name", "Evenings");
    await app.submit("label:Name");
    await app.waitFor("id:playlist");
    for (const count of [4, 8]) {
      await app.dropFiles("id:playlist", [film("Lighthouse")]);
      await app.waitUntil(() => app.texts().some((text) => text.startsWith(`${count} videos`)));
    }
    const bar = "role:header[Evenings] >> nth=0";
    const name = () => app.layout("role:header[Evenings] >> nth=1")!;
    const { y, height } = app.layout(bar)!;
    const upTo = (edge: number) => app.scroll("text:/^8 videos/", edge - (y + height));
    await upTo(name().y);
    expect(app.viewStyle(bar)!.opacity).toBe(0);
    await upTo(name().y + name().height);
    expect(app.viewStyle(bar)!.opacity).toBe(1);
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

test("the titles in the sidebar lead to all that stands under them, by keyboard too", async () => {
  const app = await start();
  const open = (title: string) => app.accessibility(`role:link[${title}]`)?.selected;
  // Past the button that opens films, the library and the history.
  for (let n = 0; n < 4; n++) await app.keyboard.press("tab");
  await app.keyboard.press("enter");
  await app.waitFor("id:files");
  expect([open("This device"), open("Network"), open("Playlists")]).toEqual([true, true, false]);
  await app.press("role:link[Playlists]");
  await app.waitFor("id:playlists");
  expect([open("This device"), open("Network"), open("Playlists")]).toEqual([false, false, true]);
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
    await app.waitFor("This address is not complete. It starts with https://, http://, smb:// or nfs://.");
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

test("subtitles beside a film are found, moved in time and hidden", async () => {
  const app = await start();
  await app.dropFiles("id:library", [film("Lighthouse")]);
  await app.waitFor("1/4");
  await app.press("id:subtitles-open");
  await app.waitFor("Lighthouse E01.en.srt");
  expect(app.shows("In sync")).toBe(true);
  await app.keyboard.press("escape");
  await app.keyboard.press(".");
  await app.keyboard.press(".");
  await app.waitFor("Subtitles 1 s later");
  await app.keyboard.press("/");
  await app.waitFor("Subtitles back in sync");
  await app.keyboard.press("alt+h");
  await app.waitFor("Subtitles off");
  await app.keyboard.press("alt+h");
  await app.waitFor("Subtitles on");
  // The next film has none of its own. What else lies there can be chosen.
  await app.keyboard.press("pagedown");
  await app.waitFor("2/4");
  await app.press("id:subtitles-open");
  await app.waitFor("Lighthouse E01.en.srt");
  expect(app.accessibility("role:radio[None]")?.checked).toBe("true");
});

test("the subtitle panel says one thing of a file that it cannot show, and it is the right one", async () => {
  for (const [name, said] of [
    ["wrong/Empty.srt", "There is no text in this file."],
    // As they are on a DVD: this is how the file begins.
    ["wrong/Pictures.sub", "These subtitles are pictures, which cannot be shown yet."],
    ["flows.test.tsx", "This is not a subtitle file."],
  ] as const) {
    const chosen = pathsOf([new URL(`./${name}`, import.meta.url).href]);
    const app = await start({ modules: { "nsh/desktop": { "FileDialog.openFiles": chosen } } });
    await app.dropFiles("id:library", [film("Harbour (2019).mp4")]);
    await app.waitFor("id:player");
    await app.press("id:subtitles-open");
    await app.press("Choose a file…");
    await app.waitFor(`text:${said}`);
    expect(app.texts("role:alert")).toEqual([said]);
  }
});

test("the menu of the picture tells why a subtitle file is not shown, as the panel would", async () => {
  const chosen = pathsOf([new URL("./wrong/Pictures.sub", import.meta.url).href]);
  const app = await start({ modules: { "nsh/desktop": { "FileDialog.openFiles": chosen } } });
  await app.dropFiles("id:library", [film("Harbour (2019).mp4")]);
  await app.waitFor("id:player");
  await app.press("id:subtitles-open");
  await app.press("Choose a file…");
  await app.waitFor("role:alert");
  const said = app.texts("role:alert");
  await app.keyboard.press("escape");
  await app.waitUntil(() => app.texts("role:alert").length === 0);
  await choose(app, "id:surface", "Subtitles");
  await app.waitFor("role:menuitemradio[Pictures.sub]");
  await app.press("role:menuitemradio[Pictures.sub]");
  await app.waitFor("role:alert");
  expect(app.texts("role:alert")).toEqual(said);
});

test("a subtitle file that cannot be shown changes nothing about what was chosen before it", async () => {
  const chosen = pathsOf([new URL("./wrong/Empty.srt", import.meta.url).href]);
  const app = await start({ modules: { "nsh/desktop": { "FileDialog.openFiles": chosen } } });
  const on = (row: string) => app.accessibility(`role:radio[${row}]`)?.checked === "true";
  /** Chooses these, and then tries the file. */
  async function choosesBoth(row: string) {
    await app.press("id:subtitles-open");
    await app.waitFor(`role:radio[${row}]`);
    await app.press(`role:radio[${row}]`);
    await app.press("Choose a file…");
    await app.waitFor("text:There is no text in this file.");
    await app.keyboard.press("escape");
  }
  async function opens() {
    await app.dropFiles("id:library", [film("../films-tracks/Regatta E01.mkv")]);
    await app.waitFor("1/2");
  }

  await opens();
  await choosesBoth("German");
  await app.press("role:button[Back]");
  await app.waitFor("id:library");
  await opens();
  await app.press("id:subtitles-open");
  await app.waitUntil(() => on("German"));
  await app.keyboard.press("escape");

  // The film after it is played like it.
  await choosesBoth("None");
  await app.keyboard.press("pagedown");
  await app.waitFor("2/2");
  await app.press("id:subtitles-open");
  await app.waitFor("role:radio[English]");
  // Those that Kadro takes by itself would be on by then.
  await app.wait(300);
  expect(on("None")).toBe(true);
});

test("subtitles inside a film are listed too, those the user can read first", async () => {
  const app = await start();
  await app.dropFiles("id:library", [film("../films-tracks/Regatta E01.mkv")]);
  await app.waitFor("1/2");
  await app.press("id:subtitles-open");
  await app.waitFor("In the video · ASS");
  const rows = ["None", "English", "German", "Simplified Chinese", "French"];
  expect(app.texts().filter((text) => rows.includes(text))).toEqual(rows);
  // Japanese is spoken in it.
  expect(app.accessibility("role:radio[English]")?.checked).toBe("true");
});

describe("on a phone", () => {
  const phone = () => start({ platform: "android", width: 412, height: 915 });
  /** Plays a film from the network. The library offers that only while it knows no films, the page of files always. */
  async function opensAddress(app: App) {
    await app.press("role:tab[Files]");
    await app.press("Open address");
    await app.type("label:Address", "http://127.0.0.1:18393/Long.mp4");
    await app.submit("label:Address");
    await app.waitFor("id:player");
    // A form is in front of everything until it has faded.
    await app.waitFor("label:Address", { state: "gone" });
  }

  test("the ways through the app are at the bottom, and back leads to the library", async () => {
    const app = await phone();
    for (const [tab, seen] of [
      ["Files", "Choose files…"],
      ["Playlists", "New playlist…"],
      ["Settings", "Seconds to skip"],
    ] as const) {
      await app.press(`role:tab[${tab}]`);
      await app.waitFor(seen);
    }
    await app.back();
    await app.waitFor("id:library");
  });

  test("a tab begins with a title of its own, also when it was left further in", async () => {
    const app = await phone();
    await app.press("role:tab[Library]");
    await app.press("History");
    await app.waitFor("id:history");
    await app.press("role:tab[Files]");
    await app.waitFor("role:header[Files]");
    await app.press("role:tab[Library]");
    await app.back();
    await app.waitFor("role:header[Library]");
  });

  test("the player closes a panel first, then itself", async () => {
    const app = await phone();
    await opensAddress(app);
    await app.press("id:speed-open");
    await app.waitFor("id:speed");
    await app.back();
    await app.waitFor("id:speed", { state: "gone" });
    expect(app.shows("id:player")).toBe(true);
    await app.back();
    await app.waitFor("id:player", { state: "gone" });
  });

  test("what is wrong with a chosen subtitle file is said in the panel, which covers the notices", async () => {
    // Android has a chooser of its own, which a test cannot answer.
    const app = await start({ platform: "ios", width: 412, height: 915 });
    let name = "Harbour.mkv";
    app.onPick(() => [{ name, data: new TextEncoder().encode("1\n00:00:01,000 --> 00:00:02,000\nAhoy\n") }]);
    await opensAddress(app);
    await app.press("id:subtitles-open");
    await app.press("Choose a file…");
    await app.waitFor("role:dialog[Subtitles] >> text:This is not a subtitle file.");
    // The library of a test is kept nowhere, and neither are subtitles.
    name = "Harbour.srt";
    await app.press("Choose a file…");
    await app.waitFor("role:dialog[Subtitles] >> text:The disk cannot be written to. Check whether it is full.");
    expect(app.shows("This is not a subtitle file.")).toBe(false);
  });
});

test("what is set stays set", async () => {
  const app = await start();
  const chosen = () => app.accessibility("role:radio[30]")?.checked;
  await app.press("Settings");
  await app.waitFor("Seconds to skip");
  expect(chosen()).toBe("false");
  await app.press("role:radio[30]");
  await app.press("Library");
  await app.waitFor("id:library");
  await app.press("Settings");
  await app.waitFor("Seconds to skip");
  expect(chosen()).toBe("true");
});

describe("on a Mac", () => {
  const mac = (more = {}) => start({ platform: "macos", ...more });

  test("the menu bar leads to the pages, out of the player too", async () => {
    const app = await mac();
    // These keys are the menu's alone.
    await app.keyboard.press("mod+2");
    await app.waitFor("Nothing played yet");
    await app.keyboard.press("mod+1");
    await app.waitFor("id:library");
    await app.dropFiles("id:library", [film("Lighthouse")]);
    await app.waitFor("1/4");
    await app.keyboard.press("mod+2");
    await app.waitFor("id:player", { state: "gone" });
    await app.waitFor("id:history");
  });

  test("the sidebar keeps its names, for its window's buttons need the room", async () => {
    const app = await mac({ width: 760, height: 600 });
    expect(app.texts()).toContain("History");
    await app.setViewport(560, 600);
    await app.waitFor("role:tab[Files]");
  });
});

test("the licenses of what is built in are there to read", async () => {
  const app = await start();
  await app.press("role:link[Settings]");
  await app.waitFor("id:settings");
  await app.press("Open-source licenses");
  await app.waitUntil(() => app.texts().some((text) => /\bserde \d/.test(text)));
  expect(app.texts().join("\n")).toContain("Permission is hereby granted");
  await app.press("role:button[Back]");
  await app.waitFor("id:settings");
});
