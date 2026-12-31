// What is said at the lower edge: how long it stays, and where it stands.
import { expect, open, test } from "nsh/test";

test("a message goes by itself, but not from under the pointer", async () => {
  const app = await open("./parts/messages.tsx", { platform: "linux", width: 800, height: 600, clock: {} });
  await app.press("label:Say one with a button");
  await app.clock!.runFor(500);
  await app.hover("It is gone");
  await app.clock!.runFor(20_000);
  expect(app.shows("It is gone")).toBe(true);
  // It goes when its button is pressed. The pointer is on nothing then, and the next one stays no longer than others.
  await app.press("Bring it back");
  await app.clock!.runFor(1000);
  expect(app.shows("It is gone")).toBe(false);
  await app.press("label:Say one without");
  await app.clock!.runFor(3000);
  expect(app.shows("It is back")).toBe(true);
  await app.clock!.runFor(2000);
  expect(app.shows("It is back")).toBe(false);
});
