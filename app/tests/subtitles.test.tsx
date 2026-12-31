// Which subtitles are on the screen: when reading them takes a while, as it does from a server, and when files are
// dropped on a film.
import { type App, expect, open, test } from "nsh/test";

interface Answer {
  arrives(): void;
  fails(): void;
}

/** Plays a film that has these subtitles beside it, as those after it have. What is `slow` comes when the test says so:
 * one of them, the `folder` they are found in, or a `film` after the first. */
async function plays(names: string[], slow: string[]) {
  const files = names.map((name) => ({
    id: `file:/films/${name}.srt`,
    name: `${name}.srt`,
    label: name,
    language: null,
    matching: true,
    inside: false,
    forced: false,
    readable: true,
  }));
  const asked = new Map<string, Answer>();
  let films = 0;
  const answer = (name: string, what: unknown) => {
    if (!slow.includes(name)) return what;
    return new Promise((resolve, reject) => {
      asked.set(name, { arrives: () => resolve(what), fails: () => reject(new Error("It is gone.")) });
    });
  };
  const app = await open("./parts/subtitles.tsx", {
    platform: "linux",
    modules: {
      "kadro-native": {
        "Player.prepare": () => (films++ > 0 ? answer("film", true) : true),
        "Subtitles.find": () => answer("folder", files),
        "Subtitles.read": (_film: unknown, id: string) =>
          answer(files.find((file) => file.id === id)!.label, [{ language: null, cues: [] }]),
      },
    },
  });
  return {
    app,
    isAsked: (name: string) => asked.has(name),
    /** The answer that was asked for last, once it is. */
    async of(name: string) {
      await app.waitUntil(() => asked.has(name));
      const latest = asked.get(name)!;
      asked.delete(name);
      return latest;
    },
  };
}

/** What is on the screen, what is remembered, and what is said to be wrong. */
const state = (app: App) => ["shown", "remembered", "wrong"].map((id) => app.texts(`id:${id}`)[0]).join(", ");

test("whoever chose none sees none, though some were being read", async () => {
  const { app, of } = await plays(["A"], ["A"]);
  const a = await of("A");
  await app.press("Choose none");
  a.arrives();
  await app.wait(100);
  expect(state(app)).toBe("nothing, none, nothing");
});

test("the key turns off what is on its way, and on again", async () => {
  const { app, of, isAsked } = await plays(["A", "B"], ["folder", "B"]);
  const folder = await of("folder");
  await app.press("Press the key");
  folder.arrives();
  await app.wait(100);
  expect(isAsked("A")).toBe(false);
  expect(state(app)).toBe("nothing, none, nothing");

  await app.press("Choose B");
  const before = await of("B");
  await app.press("Press the key twice");
  const after = await of("B");
  before.arrives();
  await app.wait(100);
  expect(state(app)).toBe("nothing, B, nothing");
  after.arrives();
  await app.waitUntil(() => state(app) === "B, B, nothing");
});

/** Plays a film with X, and chooses A, then B, and then C, before any of them was read. */
async function choosesThree() {
  const { app, of } = await plays(["X", "A", "B", "C"], ["A", "B", "C"]);
  await app.waitUntil(() => state(app) === "X, nothing, nothing");
  await app.press("Choose A, B and C");
  return { app, a: await of("A"), b: await of("B"), c: await of("C") };
}

test("the subtitles that were chosen last stay, whatever becomes of those before them", async () => {
  const { app, a, b, c } = await choosesThree();
  c.arrives();
  await app.waitUntil(() => state(app) === "C, C, nothing");
  a.arrives();
  b.fails();
  await app.wait(100);
  expect(state(app)).toBe("C, C, nothing");
});

test("those that were chosen before others that are wrong come in the end, and are remembered", async () => {
  const { app, a, b, c } = await choosesThree();
  b.fails();
  c.fails();
  await app.waitUntil(() => state(app) === "X, nothing, other");
  a.arrives();
  await app.waitUntil(() => state(app) === "A, A, other");
});

test("the next film has the subtitles that were chosen just before, whatever became of them", async () => {
  const slow = ["film", "B", "C"];
  const { app, of } = await plays(["X", "B", "C"], slow);
  await app.waitUntil(() => state(app) === "X, nothing, nothing");
  for (const [name, comes] of [["B", "arrives"], ["C", "fails"]] as const) {
    await app.press(`Choose ${name} and go on`);
    const chosen = await of(name);
    const film = await of("film");
    // They come at once the next time.
    slow.splice(slow.indexOf(name), 1);
    chosen[comes]();
    film.arrives();
    await app.waitUntil(() => state(app) === `${name}, nothing, nothing`);
  }
});

const here = (name: string) => new URL(`./${encodeURI(name)}`, import.meta.url).href;

/** Kadro with a film that has no subtitles. It is paused, so it keeps its controls. */
async function watches() {
  const app = await open("../App.tsx", { platform: "linux", width: 1180, height: 760, locale: "en-US", clock: {} });
  await app.waitFor("id:library");
  await app.dropFiles("id:library", [here("films/Harbour (2019).mp4")]);
  await app.waitFor("id:player");
  await app.keyboard.press("space");
  return app;
}

test("the key says that subtitles are on when they are, and else why they are not", async () => {
  const app = await watches();
  /** What stands over the picture, and what is said below it, when the key is pressed. */
  async function presses() {
    await app.keyboard.press("alt+h");
    const notes = ["Subtitles on", "Subtitles off"].filter((note) => app.viewStyle(`text:${note}`)?.effectiveOpacity);
    const said = [...notes, ...app.texts("role:alert")];
    // All of it goes by itself.
    await app.clock!.runFor(10_000);
    return said;
  }
  await app.dropFiles("id:surface", [here("wrong/Empty.srt")]);
  await app.clock!.runFor(10_000);
  expect(await presses()).toEqual(["There is no text in this file."]);
  await app.dropFiles("id:surface", [here("lines.srt")]);
  expect(await presses()).toEqual(["Subtitles off"]);
  expect(await presses()).toEqual(["Subtitles on"]);
});

test("subtitle files that are dropped on a film are for that film, whether they can be shown or not", async () => {
  const app = await watches();
  /** What is said when these are dropped, and then the list of the subtitles, with a star at those that are on. */
  async function drops(...names: string[]) {
    await app.dropFiles("id:surface", names.map(here));
    const said = app.texts("role:alert");
    // That goes by itself, and is not there any more when others are dropped.
    await app.clock!.runFor(10_000);
    await app.press("id:subtitles-open");
    await app.clock!.runFor(500);
    const list = app.texts("role:radio").map((name) => {
      const { checked } = app.accessibility(`role:radio[${name}]`)!;
      return checked === "true" ? `${name}*` : name;
    });
    await app.keyboard.press("escape");
    return [...said, ...list];
  }
  expect(await drops("wrong/Empty.srt")).toEqual(["There is no text in this file.", "None*", "Empty.srt"]);
  // The first is shown. Where that cannot be, those that were on before stay.
  expect(await drops("lines.srt", "wrong/Pictures.sub")).toEqual(["None", "lines.srt*", "Pictures.sub", "Empty.srt"]);
  expect(await drops("wrong/Pictures.sub", "wrong/Empty.srt")).toEqual([
    "These subtitles are pictures, which cannot be shown yet.",
    "None",
    "lines.srt*",
    "Pictures.sub",
    "Empty.srt",
  ]);
  expect((await drops("films/Lighthouse/notes.txt"))[0]).toBe("There is no video to play in there");
  // With another film among them they are not for this one.
  await app.dropFiles("id:surface", ["lines.srt", "films/Lighthouse/Lighthouse E01.mkv"].map(here));
  await app.waitFor("text:Lighthouse E01");
});
