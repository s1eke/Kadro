// When the player's controls show.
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
