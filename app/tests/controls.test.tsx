// What the player's buttons say, on films that a player of the test plays.
import { type App, describe, expect, open, test } from "nsh/test";

async function start(platform: "linux" | "android") {
  const app = await open("./parts/controls.tsx", { platform, width: 1180, height: 760, locale: "en-US", network: "live" });
  await app.waitFor("text:1, on", { timeout: 10_000 });
  return app;
}

/** The first entry of the menu on the picture. */
async function entry(app: App) {
  await app.rightClick("id:picture");
  await app.waitFor("role:menuitem");
  const [first] = app.texts("role:menuitem >> nth=0");
  await app.keyboard.press("escape");
  await app.waitFor("role:menuitem", { state: "gone" });
  return first;
}

describe("the button that plays and pauses says what it does", () => {
  const says = (app: App) => app.accessibility("id:play")?.label;
  const icon = (app: App) => app.texts("id:icon")[0];

  for (const platform of ["linux", "android"] as const) {
    test(`on ${platform}, at the end of a film too`, async () => {
      const app = await start(platform);
      expect([says(app), icon(app)]).toEqual(["Pause", "pause"]);
      await app.press("id:play");
      expect([says(app), icon(app)]).toEqual(["Play", "play"]);
      await app.press("id:play");
      expect(says(app)).toBe("Pause");

      // Another one follows: it begins at once.
      await app.press("label:It ends");
      expect([says(app), icon(app)]).toEqual(["Play now", "play"]);
      await app.press("id:play");
      await app.waitFor("text:2, on", { timeout: 10_000 });
      expect(says(app)).toBe("Pause");

      // Nothing follows: this one starts over.
      await app.press("label:It ends");
      expect([says(app), icon(app)]).toEqual(["Play", "rotate-ccw"]);
      if (platform === "linux") expect(await entry(app)).toMatch(/^Play/);
      await app.press("id:play");
      expect([says(app), icon(app)]).toEqual(["Pause", "pause"]);
      if (platform === "linux") expect(await entry(app)).toMatch(/^Pause/);
    });
  }
});
