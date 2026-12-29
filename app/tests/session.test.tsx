// What the page is told of a film, by a player that the test plays.
import { expect, open, test } from "nsh/test";

test("what goes by while a film waits for data is not played", async () => {
  const app = await open("./parts/session.tsx", { platform: "ios", network: "live" });
  await app.waitFor("text:loaded", { timeout: 10_000 });
  const told = () => Number(app.texts("id:told")[0]);
  await app.press("label:It plays at ten seconds");
  await app.press("label:Where is it?");
  const before = told();
  expect(before).toBeGreaterThanOrEqual(10);
  await app.press("label:It waits for data");
  await app.wait(1500);
  await app.press("label:It goes on");
  expect(told()).toBeLessThan(before + 0.3);
  await app.wait(500);
  await app.press("label:Where is it?");
  expect(told()).toBeGreaterThan(10.4);
  expect(told()).toBeLessThan(11.4);
});

test("a film that breaks off is not over", async () => {
  const app = await open("./parts/session.tsx", { platform: "ios", network: "live" });
  await app.waitFor("text:loaded", { timeout: 10_000 });
  const state = () => app.texts("id:state")[0];
  await app.press("label:It plays at ten seconds");
  await app.press("label:Its server loses it");
  await app.press("label:Far on");
  await app.wait(1000);
  expect(state()).toBe("going on");
  // What Android's player says once it has played what it had.
  await app.press("label:It ends");
  expect(state()).toBe("notFound");
  await app.press("label:Where is it?");
  expect(Number(app.texts("id:told")[0])).toBeGreaterThan(3990);
});
