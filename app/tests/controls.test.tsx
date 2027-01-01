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

describe("the button that plays stands in the middle of the window", () => {
  const NAMES = [
    "Mute", "Volume", "Previous video", "Skip back", "Skip ahead", "Next video", "Stop looping", "Subtitles", "Queue", "More",
    "Full screen",
  ];
  const ROW = ["id:play", "id:speed-open", "id:time", ...NAMES.map((name) => `label:${name}`)];

  for (const most of [false, true]) {
    test(`whatever there is at its sides${most ? ", and that is as much as there can be" : ""}`, async () => {
      const app = await start("linux");
      if (most) await app.press("label:It is long, fast and repeats");
      // Nothing repeats, so there is nothing to stop.
      let before = ROW.length - (most ? 0 : 1);
      await app.setViewport(1600, 760);
      expect(ROW.filter((name) => app.shows(name))).toHaveLength(before);
      for (let width = 1600; width >= 380; width -= 7) {
        await app.setViewport(width, 760);
        const there = ROW.flatMap((name) => app.layout(name) ?? []).sort((one, other) => one.x - other.x);
        const play = app.layout("id:play")!;
        expect(Math.abs(play.x + play.width / 2 - width / 2)).toBeLessThanOrEqual(0.5);
        // No two touch, and none leaves the window.
        let end = 0;
        for (const { x, width } of there) {
          expect(x).toBeGreaterThanOrEqual(end);
          end = x + width;
        }
        expect(end).toBeLessThanOrEqual(width);
        // What has gone does not come back in a window that is narrower still.
        expect(there.length).toBeLessThanOrEqual(before);
        before = there.length;
      }
      expect(app.shows("id:speed-open")).toBe(false);
      await app.press("label:More");
      await app.press("role:menuitem[/^Speed/]");
      await app.press("role:menuitemradio[2×]");
      await app.setViewport(1180, 760);
      expect(app.texts("id:speed-open")).toEqual(["2×"]);
    });
  }
});

describe("the seek bar", () => {
  test("tells the moment that is pointed at, above the line", async () => {
    const app = await start("linux");
    for (const width of [1180, 400]) {
      await app.setViewport(width, 760);
      expect(app.shows("id:preview")).toBe(false);
      await app.hover("id:seek");
      // The middle of 24 minutes.
      expect(app.texts("id:preview")).toEqual(["12:00"]);
      const { y, height } = app.layout("id:preview")!;
      expect(y + height).toBeLessThanOrEqual(app.layout("id:seek")!.y);
      await app.hover("id:picture");
      expect(app.shows("id:preview")).toBe(false);
    }
  });
});
