// The queue beside a film: in another order, or with fewer in it, the same film plays on.
import { type App, describe, expect, open, test } from "nsh/test";

async function start(platform: "linux" | "android" = "linux") {
  const app = await open("./parts/queue.tsx", { platform, width: 320, height: 600, locale: "en-US" });
  await app.waitFor("id:order");
  return app;
}

const now = (app: App) => [...app.texts("id:order"), ...app.texts("id:plays")];

async function choose(app: App, title: string, entry: string) {
  await app.rightClick(`role:button[${title}]`);
  await app.press(`role:menuitem[${entry}]`);
  await app.waitFor("role:menuitem", { state: "gone" });
}

describe("a row of the queue", () => {
  test("can be pulled to another place", async () => {
    const app = await start();
    expect(now(app)).toEqual(["First Second Third Fourth", "Second, 2"]);
    // Dropped in the middle of a row, it goes behind that one.
    await app.drag("role:button[First]", "role:button[Third]");
    expect(now(app)).toEqual(["Second Third First Fourth", "Second, 1"]);
    // So does the one that plays.
    await app.drag("role:button[Second]", "role:button[First]");
    expect(now(app)).toEqual(["Third First Second Fourth", "Second, 3"]);
  });

  test("can be pulled by the finger that opened its menu", async () => {
    const app = await start("android");
    await app.longPress("role:button[Fourth]");
    await app.waitFor("role:menuitem[Move up]");
    await app.keyboard.press("escape");
    await app.waitFor("role:menuitem", { state: "gone" });
    // It goes on without lifting: the menu leaves the rows to it.
    await app.dragAndHold("role:button[First]", "role:button[Third]", { hold: 700 });
    await app.waitFor("role:menuitem", { state: "gone" });
    await app.drop();
    expect(now(app)).toEqual(["Second Third First Fourth", "Second, 1"]);
  });

  test("can be moved without pulling", async () => {
    const app = await start();
    await choose(app, "Third", "Move up");
    expect(now(app)).toEqual(["First Third Second Fourth", "Second, 3"]);
    await choose(app, "Second", "Move down");
    expect(now(app)).toEqual(["First Third Fourth Second", "Second, 4"]);
    // The last has nowhere to go but up.
    await app.rightClick("role:button[Second]");
    await app.waitFor("role:menuitem[Move up]");
    expect(app.shows("role:menuitem[Move down]")).toBe(false);
  });

  test("can be taken out, except for the one that plays", async () => {
    const app = await start();
    await choose(app, "First", "Remove from the queue");
    expect(now(app)).toEqual(["Second Third Fourth", "Second, 1"]);
    await app.rightClick("role:button[Second]");
    await app.waitFor("role:menuitem[Move down]");
    expect(app.shows("role:menuitem[Remove from the queue]")).toBe(false);
  });

  test("tells what was seen of a film, as soon as that was left", async () => {
    const app = await start();
    expect(app.texts()).not.toContain("19 min left");
    await app.press("label:The third was watched");
    await app.waitFor("19 min left");
    expect(now(app)).toEqual(["First Second Third Fourth", "Second, 2"]);
  });
});

test("the keyboard passes over a queue that is closed again", async () => {
  const app = await open("./parts/beside.tsx", { platform: "linux", width: 1180, height: 760, locale: "en-US" });
  for (const open of [true, false]) {
    await app.press("label:Above");
    await app.waitUntil(() => (app.viewStyle("text:Queue")!.effectiveOpacity === 1) === open);
  }
  // To the button above it, and from there straight to the one below.
  await app.keyboard.press("tab");
  await app.keyboard.press("tab");
  await app.keyboard.press("enter");
  expect(app.texts("id:pressed")).toEqual(["Below"]);
});

// How much of an end is to be seen hangs on how far it is scrolled. Tests are not told that.
test("the ends of a queue on Linux are only shaded where there is more of it than fits", async () => {
  const shades = (app: App) => app.count("id:above") + app.count("id:below");
  expect(shades(await start())).toBe(0);
  const app = await open("./parts/queue.tsx", { platform: "linux", width: 320, height: 240, locale: "en-US" });
  await app.waitFor("id:order");
  expect(shades(app)).toBe(2);
});
