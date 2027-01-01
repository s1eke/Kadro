// What folders are called: the system's own in the user's language, and others as they are.
import { platform } from "os";
import { type App, expect, open, test } from "nsh/test";

/** `tools/test.sh` makes the folders: `Videos` with `Series` in it, in the one for downloads. Elsewhere they are the user's. */
const onLinux = platform() === "linux" ? test : test.skip;

async function start(more = {}) {
  const app = await open("../App.tsx", { platform: "linux", width: 1180, height: 760, locale: "zh-CN", ...more });
  await app.waitFor("id:library");
  return app;
}
/** The last two steps on the way to the folder that is shown, itself included. */
const way = (app: App) => [app.texts("id:folder >> role:link").at(-1), app.texts("id:folder >> role:header")[0]];

onLinux("a folder has the same name on the way to it as in the sidebar", async () => {
  const app = await start();
  await app.press("视频");
  await app.waitFor("Series");
  expect(way(app)).toEqual(["下载", "视频"]);
  await app.press("Series");
  await app.waitUntil(() => way(app)[1] === "Series");
  expect(way(app)).toEqual(["视频", "Series"]);
  await app.press("id:folder >> role:link[视频]");
  await app.waitUntil(() => way(app)[1] === "视频");
});

onLinux("in a list it has its own name, which its page does not take from there", async () => {
  const app = await start();
  await app.press("下载");
  await app.press("Videos");
  await app.waitFor("Series");
  expect(way(app)).toEqual(["下载", "视频"]);
  // Nor does its place in the sidebar count.
  await app.press("label:从侧栏移除");
  await app.waitFor("label:固定到侧栏");
  expect(way(app)).toEqual(["下载", "视频"]);
});

onLinux("on a phone it is the title", async () => {
  const app = await start({ platform: "android", width: 412, height: 915 });
  await app.press("role:tab[文件]");
  await app.press("下载");
  await app.press("Videos");
  await app.waitFor("Series");
  expect(app.shows("视频")).toBe(true);
  expect(app.shows("Videos")).toBe(false);
});

onLinux("a card tells a film's size, for its picture tells its length already", async () => {
  const app = await start();
  await app.press("视频");
  // Who hears the page hears the length.
  await app.waitFor("label:Island，1 小时 30 分钟");
  const [shown] = app.texts("id:folder");
  expect(shown).toMatch(/Island\s*[\d.]+\s[kM]B/);
  expect(shown).toContain("1:30:00");
  expect(shown).not.toContain("小时");
});

onLinux("folders alone are cards too, unless a list is wanted", async () => {
  const app = await start({ locale: "en-US" });
  await app.press("Downloads");
  await app.waitFor("Videos >> nth=1");
  // A list has the names of its columns above it.
  expect(app.shows("Length")).toBe(false);
  await app.type("label:Filter", "nowhere");
  await app.waitUntil(() => !app.texts("id:folder")[0]!.includes("Videos"));
  // What the cards are sorted by can be changed meanwhile.
  await app.waitFor("label:Sort");
  await app.press("label:Clear");
  await app.press("label:Show as a list");
  await app.waitFor("Length");
});
