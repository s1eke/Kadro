// Which subtitles are on the screen when reading them takes a while, as it does from a server.
import { type App, expect, open, test } from "nsh/test";

interface Answer {
  arrives(): void;
  fails(): void;
}

/** Plays a film that has these subtitles beside it. What is `slow` comes when the test says so: one of them, or the
 * `folder` they are found in. */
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
