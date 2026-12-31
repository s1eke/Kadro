// How a window opens, on a screen of 1920 × 1080.
import { type App, expect, open, test } from "nsh/test";

async function opened(label: string, id: string, platform: "windows" | "linux" = "windows") {
  const app = await open("./parts/window.tsx", { platform, width: 1180, height: 760 });
  await app.press(`label:${label}`);
  const state = () => app.window(id).state();
  await app.waitUntil(() => state() !== null);
  await app.wait(50);
  return state()!.bounds;
}

test("a window that is larger than the screen becomes smaller", async () => {
  const wide = { origin: { x: 0, y: 200 }, size: { width: 1920, height: 600 } };
  expect(await opened("A large one", "large")).toEqual(wide);
  const high = { origin: { x: 300, y: 0 }, size: { width: 500, height: 1080 } };
  expect(await opened("One that is too high", "high")).toEqual(high);
});

test("others stay where they were", async () => {
  const small = { origin: { x: 300, y: 200 }, size: { width: 500, height: 400 } };
  expect(await opened("A small one", "small")).toEqual(small);
  expect((await opened("A large one", "large", "linux")).size.width).toBe(9000);
});

/** Starts Kadro with what the last time left in its storage, by itself or with a folder of films. */
async function starts(platform: "windows" | "linux" | "macos", storage: Record<string, string>, ...args: string[]) {
  const modules = { "nsh/desktop": { "Application.launch": { args, cwd: null } } };
  const app = await open("../App.tsx", { platform, width: 1180, height: 760, storage, modules });
  await app.waitFor(args.length > 0 ? "id:player" : "id:library");
  return app;
}
const placed = (app: App) => app.window("main").state()!.placement;
const bounds = { origin: { x: 300, y: 200 }, size: { width: 900, height: 600 } };
/** Where NSH keeps how the window is. */
const kept = "nsh.window:main";

test("Kadro that ended while a film filled the screen opens as it was before that", async () => {
  const films = new URL("./films/Lighthouse", import.meta.url).href;
  for (const platform of ["windows", "linux", "macos"] as const) {
    for (const mode of ["normal", "maximized"] as const) {
      const before = { mode, bounds };
      const app = await starts(platform, { [kept]: JSON.stringify(before) });
      expect(placed(app)).toEqual(before);
      await app.dropFiles("id:library", [films]);
      await app.waitFor("id:player");
      await app.keyboard.press("enter");
      expect(placed(app).mode).toBe("fullScreen");
      // The computer goes off, or the user closes the window.
      const lost = app.storage();
      await app.window("main").pressClose();
      expect(placed(await starts(platform, lost))).toEqual(before);
      expect(placed(await starts(platform, app.storage(), films))).toEqual(before);
    }
  }
});

test("the first time, and when nothing is known of the last, it opens in the middle of the screen", async () => {
  const middle = { mode: "normal", bounds: { origin: { x: 370, y: 160 }, size: { width: 1180, height: 760 } } };
  for (const platform of ["windows", "macos"] as const) {
    expect(placed(await starts(platform, {}))).toEqual(middle);
    expect(placed(await starts(platform, { [kept]: JSON.stringify({ mode: "fullScreen", bounds }) }))).toEqual(middle);
  }
});
