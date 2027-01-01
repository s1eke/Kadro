// The ground of a film that there is no picture of, until the film is there. Nothing flashes up between two of them.
import { type App, expect, open, test } from "nsh/test";

/** The first film is open. There is no picture of any. */
async function start() {
  const app = await open("./parts/arrival.tsx", { platform: "linux", width: 1180, height: 760, network: "live", clock: {} });
  await app.waitFor("text:First, open", { timeout: 10_000 });
  await app.clock!.pause();
  return app;
}

const ground = (app: App) => app.viewStyle("id:ground")!.opacity;

test("the ground that a film comes with is there from the beginning, and goes as the film plays", async () => {
  const app = await start();
  expect(ground(app)).toBe(1);
  await app.press("label:It plays");
  expect(ground(app)).toBe(0);
});

test("between two films it comes only if the next one takes its time", async () => {
  const app = await start();
  await app.press("label:It plays");
  await app.press("label:The next");
  expect(ground(app)).toBe(0);
  await app.clock!.runFor(300);
  expect(ground(app)).toBe(0);
  await app.clock!.runFor(100);
  expect(ground(app)).toBe(1);
});

test("after the countdown to a film, which shows it already, it stays", async () => {
  const app = await start();
  await app.press("label:It plays");
  await app.press("label:It ends");
  await app.press("label:The next");
  expect(app.texts("id:film")[0]).toContain("Second");
  expect(ground(app)).toBe(1);
});
