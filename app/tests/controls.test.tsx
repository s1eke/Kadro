// What the player's buttons say, on films that a player of the test plays.
import { type App, describe, expect, open, test } from "nsh/test";

async function start(platform: "linux" | "android", more: { clock?: {}; width?: number } = {}) {
  const app = await open("./parts/controls.tsx", { platform, width: 1180, height: 760, locale: "en-US", network: "live", ...more });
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
    "Mute", "Previous video", "Skip back", "Skip ahead", "Next video", "Stop looping", "Subtitles", "Queue", "More", "Full screen",
  ];
  // The volume's name is on its thumb, which is not to be seen before the pointer is there.
  const ROW = ["id:play", "id:speed-open", "id:time", "id:volume", ...NAMES.map((name) => `label:${name}`)];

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

/** Whether they are on the film. */
const controls = (app: App) => app.texts("id:controls")[0];

describe("the menu of more actions", () => {
  for (const platform of ["linux", "android"] as const) {
    test(`holds the controls it hangs on, on ${platform}`, async () => {
      const app = await start(platform, { clock: {}, width: platform === "android" ? 411 : 1180 });
      await app.press("label:More");
      await app.waitFor("role:menuitem");
      await app.clock!.runFor(10_000);
      expect(controls(app)).toBe("there");
      await app.keyboard.press("escape");
      await app.clock!.runFor(3000);
      expect(controls(app)).toBe("away");
    });
  }
});

describe("a panel whose button goes", () => {
  test("goes with it, and the keys it had", async () => {
    const app = await start("linux");
    const speed = () => app.texts("id:speed-open")[0];
    await app.press("id:speed-open");
    for (let n = 0; n < 24 && speed() === "1×"; n++) {
      await app.keyboard.press("tab");
      await app.keyboard.press("right");
    }
    expect(speed()).toBe("1.05×");
    // Too narrow for the button of the speed.
    await app.setViewport(380, 760);
    await app.waitUntil(() => controls(app) === "away");
    await app.keyboard.press("right");
    await app.setViewport(1180, 760);
    expect([speed(), app.shows("id:speed")]).toEqual(["1.05×", false]);
  });

  test("lets go of the controls on a phone", async () => {
    const app = await start("android", { width: 411 });
    await app.press("label:Queue");
    await app.longPress("role:button[Second]");
    await app.press("role:menuitem[Remove from the queue]");
    await app.waitFor("label:Queue", { state: "gone" });
    await app.waitUntil(() => controls(app) === "away");
  });
});

describe("when a film is over", () => {
  const announced = (app: App) => app.texts("id:countdown >> text:/First|Second|Third/");
  const film = (app: App) => app.texts("id:film")[0]![0];

  /** With the clock held: only what the test lets pass goes by. */
  async function ended() {
    const app = await start("linux", { clock: {} });
    await app.press("label:There is a third");
    await app.clock!.pause();
    await app.press("label:It ends");
    return app;
  }

  test("the next one begins after three seconds, and no other is announced meanwhile", async () => {
    const app = await ended();
    const seen = new Set<string>();
    let began = 0;
    for (let ms = 0; ms < 3600; ms += 16) {
      for (const title of announced(app)) seen.add(title);
      if (!began && film(app) === "2") began = ms;
      await app.clock!.runFor(16);
    }
    expect([...seen]).toEqual(["Second"]);
    expect(began).toBeGreaterThan(2900);
    expect(announced(app)).toEqual([]);
  });

  test("it begins at once for who asks for that, and never for who stays", async () => {
    const [now, never] = [await ended(), await ended()];
    await now.press("id:countdown >> role:button[Play now]");
    expect(film(now)).toBe("2");
    await never.press("id:countdown >> role:button[Stay here]");
    await never.clock!.runFor(5000);
    expect(film(never)).toBe("1");
    expect(announced(never)).toEqual([]);
  });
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
