// How large a window opens, on a screen of 1920 × 1080.
import { expect, open, test } from "nsh/test";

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
