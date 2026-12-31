// What happens when the user closes the window.
import { type App, expect, open, test } from "nsh/test";

const start = () => open("./parts/closing.tsx", { platform: "linux", width: 1180, height: 760, clock: {} });
const seen = (app: App) => app.window("main").state()?.visible ?? false;

test("the window goes at once, and the app when all is done", async () => {
  const app = await start();
  expect(seen(app)).toBe(true);
  await app.window("main").pressClose();
  expect(seen(app)).toBe(false);
  expect(app.quit()).toBe(false);
  await app.clock!.runFor(150);
  expect(app.quit()).toBe(true);
});

test("the app does not stay for what takes long", async () => {
  const app = await start();
  await app.press("label:It takes long");
  await app.window("main").pressClose();
  await app.clock!.runFor(1900);
  expect(app.quit()).toBe(false);
  await app.clock!.runFor(200);
  expect(app.quit()).toBe(true);
});

test("who asks for the app meanwhile gets it back", async () => {
  const app = await start();
  await app.window("main").pressClose();
  await app.reopen();
  expect(seen(app)).toBe(true);
  await app.clock!.runFor(5000);
  expect(app.quit()).toBe(false);
  await app.window("main").pressClose();
  await app.clock!.runFor(150);
  expect(app.quit()).toBe(true);
});

test("with nothing to do the window closes by itself", async () => {
  const app = await start();
  await app.press("label:It is done");
  await app.window("main").pressClose();
  expect(app.quit()).toBe(true);
});
