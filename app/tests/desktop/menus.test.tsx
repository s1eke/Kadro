// Where menus open, and who has the keyboard after them: only a real window system knows.
import { type App, describe, expect, open, test } from "nsh/test";

const film = (name: string) => new URL(`../films/${encodeURI(name)}`, import.meta.url).href;

const HEIGHT = 760;

async function start() {
  const app = await open("../../App.tsx", { platform: "linux", width: 1180, height: HEIGHT, locale: "en-US", network: "live" });
  await app.waitFor("id:library", { timeout: 20_000 });
  return app;
}

/** Goes on with Tab until a key opens a menu with that entry. */
async function menuByKey(app: App, entry: string) {
  for (let n = 0; n < 20; n++) {
    await app.keyboard.press("tab");
    await app.keyboard.press("shift+f10");
    await app.wait(250);
    if (app.shows(`role:menuitem[${entry}]`)) return;
    if (app.shows("role:menuitem")) await app.keyboard.press("escape");
  }
  throw new Error(`no menu with ${entry}`);
}

describe("a context menu", () => {
  test("shows all there is in it in the middle of a film", async () => {
    const app = await start();
    await app.dropFiles("id:library", [film("Lighthouse")]);
    await app.waitFor("1/4", { timeout: 20_000 });
    await app.keyboard.press("pagedown");
    await app.waitFor("2/4");
    await app.waitFor("id:video", { timeout: 20_000 });
    await app.rightClick("id:video");
    await app.waitFor("role:menuitem[/Full screen/]");
    const first = app.layout("role:menuitem[/Pause|Play/] >> nth=0")!;
    const last = app.layout("role:menuitem[/Full screen/]")!;
    expect(first.y).toBeGreaterThanOrEqual(0);
    expect(last.y + last.height).toBeLessThanOrEqual(HEIGHT);
    expect(first.clipped || last.clipped).toBe(false);
  }, 60_000);

  test("tells who keeps the window on top where the app cannot", async () => {
    // No window manager runs on the screen that nobody sees.
    const app = await start();
    await app.dropFiles("id:library", [film("Lighthouse")]);
    await app.waitFor("id:video", { timeout: 20_000 });
    await app.rightClick("id:video");
    await app.press("role:menuitem[Keep on top…]");
    await app.waitFor("text:/Right-click the title bar/");
  }, 60_000);

  test("opened by a key leaves the keyboard where it was", async () => {
    const app = await start();
    await menuByKey(app, "Remove from the sidebar");
    await app.keyboard.press("escape");
    await app.waitFor("role:menuitem[Remove from the sidebar]", { state: "gone" });
    await app.keyboard.press("enter");
    await app.waitFor("id:folder");
  }, 60_000);

  test("leaves it there too when it asked something", async () => {
    const app = await start();
    await app.press("role:button[/New playlist/]");
    await app.type("label:Name", "Evenings");
    await app.submit("label:Name");
    await app.waitFor("role:link[Evenings]");
    await menuByKey(app, "Rename");
    // There is nothing to play yet: the first entry there is to choose is this one.
    await app.keyboard.press("enter");
    await app.waitFor("label:Name");
    await app.keyboard.press("mod+a");
    await app.keyboard.press("n");
    await app.keyboard.press("enter");
    await app.waitFor("role:link[n]");
    await app.waitFor("label:Name", { state: "gone" });
    await app.wait(300);
    await app.keyboard.press("shift+f10");
    await app.waitFor("role:menuitem[Rename]");
  }, 60_000);
});
