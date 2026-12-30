// Where the keyboard is, on pages and between them: only a real window system moves it.
import { type App, describe, open, test } from "nsh/test";

/** A server's folder: one film, and another folder with four. `tools/test.sh` starts it. */
async function start(width = 1180) {
  const app = await open("../../App.tsx", { platform: "linux", width, height: 760, locale: "en-US", network: "live" });
  await app.waitFor("id:library", { timeout: 20_000 });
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
    const app = await start();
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
    const app = await start(960);
    await app.press("label:Show pictures");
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

  test("stays on a button that shows the folder in another way", async () => {
    const app = await start();
    await atFolder(app);
    await keys(app, "enter");
    await app.waitFor("Lighthouse E10");
    // Past the columns' names, and the button that plays all.
    await keys(app, "shift+tab", "shift+tab", "shift+tab", "shift+tab", "shift+tab", "enter");
    await app.waitFor("label:Show as a list");
    await keys(app, "enter");
    await app.waitFor("label:Show pictures");
  }, 60_000);
});
