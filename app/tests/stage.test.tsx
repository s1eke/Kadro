// When the player's controls show, and what the window is after it filled the screen.
import { type App, expect, open, test } from "nsh/test";

const start = () => open("./parts/stage.tsx", { platform: "windows", width: 1180, height: 760, clock: {} });
const shown = (app: App) => app.texts("id:shown")[0];
async function pointAt(app: App, what: string) {
  await app.hover(what);
  // A move is told with the next picture of the screen.
  await app.clock!.runFor(50);
}

test("the controls go with the pointer, or when it rests", async () => {
  const app = await start();
  await pointAt(app, "id:page");
  expect(shown(app)).toBe("the controls");
  await pointAt(app, "id:beside");
  expect(shown(app)).toBe("the picture alone");
  await pointAt(app, "id:shown");
  expect(shown(app)).toBe("the controls");
  await app.clock!.runFor(3000);
  expect(shown(app)).toBe("the picture alone");
});

test("the window's buttons stay while the pointer is on them", async () => {
  const app = await start();
  await pointAt(app, "id:page");
  // The app hears of it as if it left the window.
  await app.press("label:It is on the buttons");
  await pointAt(app, "id:beside");
  await app.clock!.runFor(20_000);
  expect(shown(app)).toBe("the controls");
  // Not only its leaving shows the controls.
  await app.press("label:The next film");
  await app.clock!.runFor(20_000);
  expect(shown(app)).toBe("the controls");
  await app.press("label:It is nowhere");
  await app.clock!.runFor(300);
  expect(shown(app)).toBe("the picture alone");
});

test("a pointer that is back already did not leave", async () => {
  const app = await start();
  await app.press("label:The system takes its time");
  await pointAt(app, "id:page");
  await pointAt(app, "id:beside");
  await pointAt(app, "id:shown");
  await app.clock!.runFor(1000);
  expect(shown(app)).toBe("the controls");
  await pointAt(app, "id:beside");
  await app.clock!.runFor(1000);
  expect(shown(app)).toBe("the picture alone");
});

test("the window is as it was before it filled the screen, whoever took it there", async () => {
  const bounds = { origin: { x: 300, y: 200 }, size: { width: 900, height: 600 } };
  for (const mode of ["normal", "maximized"] as const) {
    for (const way of [
      ["A film", "Enter", "Enter"],
      ["A film", "Enter", "Escape"],
      ["A film", "F11", "Enter"],
      ["A film", "F11", "Escape"],
      ["F11", "A film", "Enter"],
      ["F11", "A film", "Escape"],
    ]) {
      const storage = { "nsh.window:main": JSON.stringify({ mode, bounds }) };
      const app = await open("./parts/full.tsx", { platform: "windows", storage });
      const modes = [];
      for (const label of way) {
        await app.press(`label:${label}`);
        modes.push(app.window("main").state()!.mode);
      }
      expect([...way, ...modes]).toEqual([...way, way[0] === "F11" ? "fullScreen" : mode, "fullScreen", mode]);
    }
  }
});

test("the keyboard goes through controls that can be seen", async () => {
  const app = await open("../App.tsx", { platform: "linux", width: 1180, height: 760, locale: "en-US" });
  await app.waitFor("id:library");
  await app.dropFiles("id:library", [new URL("./films/Harbour%20(2019).mp4", import.meta.url).href]);
  await app.waitFor("id:play");
  const seen = () => app.viewStyle("id:play")!.effectiveOpacity;
  // It comes to the first of them from outside, and to the next from there.
  for (let n = 0; n < 2; n++) {
    await app.waitUntil(() => seen() === 0);
    await app.keyboard.press("tab");
    expect(seen()).toBe(1);
  }
});
