// Subtitle files that are dropped on a film before it is open: one from a server takes a while.
import { expect, open, test } from "nsh/test";

const here = (name: string) => new URL(`./${name}`, import.meta.url).href;

/** Kadro with films from a server, the first of which is on its way. Each opens, or does not, when the test says so. */
async function waits() {
  const films: { opens(): void; fails(): void }[] = [];
  const addresses = ["First", "Second"].map((name) => `http://127.0.0.1:18393/${name}.mp4`);
  const app = await open("../App.tsx", {
    platform: "linux",
    width: 1180,
    height: 760,
    locale: "en-US",
    clock: {},
    modules: {
      "nsh/desktop": { "Application.launch": { args: addresses, cwd: null } },
      "kadro-native": {
        "Player.prepare": () =>
          new Promise((resolve, reject) => {
            films.push({ opens: () => resolve(true), fails: () => reject(new Error("It is gone.")) });
          }),
      },
    },
  });
  let asked = 0;
  /** The next film, once it is on its way. */
  async function film() {
    await app.waitUntil(() => films.length > asked);
    return films[asked++]!;
  }
  /** What was said, and the list of the subtitles, with a star at those that are on. */
  async function told() {
    await app.clock!.runFor(100);
    const said = app.texts("role:alert");
    // Paused, it keeps its controls.
    await app.keyboard.press("space");
    await app.press("id:subtitles-open");
    await app.clock!.runFor(500);
    const list = app.texts("role:radio").map((name) => {
      const { checked } = app.accessibility(`role:radio[${name}]`)!;
      return checked === "true" ? `${name}*` : name;
    });
    await app.keyboard.press("escape");
    return [...said, ...list];
  }
  return { app, film, told };
}

test("they are there once the film is open", async () => {
  const { app, film, told } = await waits();
  const first = await film();
  await app.dropFiles("id:surface", [here("lines.srt")]);
  expect(app.texts("role:alert")).toEqual([]);
  first.opens();
  expect(await told()).toEqual(["None", "lines.srt*"]);
  // One after the other, too. What is wrong with them is told then.
  await app.keyboard.press("pagedown");
  const second = await film();
  await app.dropFiles("id:surface", [here("lines.srt")]);
  await app.dropFiles("id:surface", [here("wrong/Empty.srt")]);
  second.opens();
  expect(await told()).toEqual(["There is no text in this file.", "None", "Empty.srt", "lines.srt*"]);
});

test("they are not for another film, nor for one that is opened once more", async () => {
  const { app, film, told } = await waits();
  await film();
  await app.dropFiles("id:surface", [here("lines.srt")]);
  await app.keyboard.press("pagedown");
  (await film()).opens();
  expect(await told()).toEqual(["None*"]);
  await app.keyboard.press("pageup");
  const first = await film();
  await app.dropFiles("id:surface", [here("lines.srt")]);
  first.fails();
  await app.waitFor("Try again");
  await app.press("Try again");
  (await film()).opens();
  expect(await told()).toEqual(["None*"]);
});
