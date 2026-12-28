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
