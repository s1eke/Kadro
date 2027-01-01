// Where the keyboard is, on pages and between them: only a real window system moves it.
import { type App, describe, expect, open, test } from "nsh/test";
import { start } from "./start";

/** A server's folder: one film, and another folder with four. `tools/test.sh` starts it. */
async function connected(width?: number) {
  const app = await start({ width });
  await app.press("role:button[Add server] >> nth=0");
  await app.type("label:Address", "http://127.0.0.1:18391");
  await app.press("Connect");
  await app.waitFor("Harbour (2019)", { timeout: 20_000 });
  return app;
}

async function keys(app: App, ...names: string[]) {
  for (const name of names) {
    await app.keyboard.press(name);
    // It arrives a moment after a page or a row does.
    await app.wait(300);
  }
}

/** Goes in by the pointer and out by a key: from there on the keyboard is on the folder. */
async function atFolder(app: App) {
  await app.press("Lighthouse");
  await app.waitFor("Lighthouse E10");
  await keys(app, "alt+left");
  await app.waitFor("Lighthouse E10", { state: "gone" });
}

/** Opens what the keyboard is on, which is the film at that place, and comes back. */
async function plays(app: App, place: string) {
  await keys(app, "enter");
  await app.waitFor(place, { timeout: 20_000 });
  await keys(app, "escape");
  await app.waitFor("id:player", { state: "gone" });
  await app.wait(300);
}

describe("the keyboard", () => {
  test("goes on from where it left a page", async () => {
    const app = await connected();
    await app.press("label:Show as a list");
    await atFolder(app);
    await keys(app, "enter");
    await app.waitFor("Lighthouse E10");
    // On the first row, as nothing was chosen here yet.
    await keys(app, "down");
    await plays(app, "2/4");
    await keys(app, "down");
    await plays(app, "3/4");
    await keys(app, "alt+left");
    await app.waitFor("Lighthouse E10", { state: "gone" });
    await keys(app, "down", "enter");
    await app.waitFor("id:player");
    await app.waitFor("Harbour (2019)");
  }, 90_000);

  test("goes over films as they lie on the page", async () => {
    // Three in a row.
    const app = await connected(960);
    await atFolder(app);
    await keys(app, "enter");
    await app.waitFor("Lighthouse E10");
    await keys(app, "right", "right");
    await plays(app, "3/4");
    // The last row is a short one.
    await keys(app, "down");
    await plays(app, "4/4");
    await keys(app, "up");
    await plays(app, "1/4");
    await keys(app, "end");
    await plays(app, "4/4");
    await keys(app, "home", "alt+left");
    await app.waitFor("Lighthouse E10", { state: "gone" });
    // From the folder to the film below it, and up again.
    await keys(app, "down", "up", "enter");
    await app.waitFor("Lighthouse E10");
  }, 90_000);

  test("is in view at both ends of a long list", async () => {
    const app = await open("../parts/long.tsx", { platform: "linux", width: 800, height: 600 });
    await app.waitFor("Film 1");
    await keys(app, "tab");
    for (const [key, name] of [["end", "Film 300"], ["home", "Film 1"]] as const) {
      await keys(app, key);
      const { y, height } = app.layout(`role:button[${name}]`)!;
      expect(y).toBeGreaterThanOrEqual(0);
      expect(y + height).toBeLessThanOrEqual(600);
      await keys(app, "enter");
      expect(app.texts("id:pressed")).toEqual([name]);
    }
  }, 60_000);

  test("stays on a button that shows the folder in another way", async () => {
    const app = await connected();
    await atFolder(app);
    await keys(app, "enter");
    await app.waitFor("Lighthouse E10");
    // Past the button that plays all.
    await keys(app, "shift+tab", "shift+tab", "enter");
    await app.waitFor("label:Show pictures");
    await keys(app, "enter");
    await app.waitFor("label:Show as a list");
  }, 60_000);
});
