// What folders are called: the system's own in the user's language, and others as they are. And what they show.
import { platform } from "os";
import { type App, describe, expect, open, test } from "nsh/test";
import { pathsOf } from "../src/store/open";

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

describe("a folder with others in it", () => {
  /** The folder of these tests. Some videos are two folders further down. */
  const [tests] = pathsOf([new URL(".", import.meta.url).href.replace(/\/$/, "")]);
  const VIDEOS = [
    "Harbour (2019)", "Lighthouse E01", "Lighthouse E02", "Lighthouse E03", "Lighthouse E10",
    "Regatta E01", "Regatta E02", "Foghorn", "Semaphore",
  ];
  const videos = (app: App) => app.texts().filter((text) => VIDEOS.includes(text));

  async function added(more = {}) {
    const modules = { "nsh/desktop": { "FileDialog.openFolder": tests } };
    const app = await start({ locale: "en-US", modules, ...more });
    await app.keyboard.press("mod+shift+o");
    await app.waitFor("films-tracks");
    return app;
  }

  test("shows all the videos in them when asked, and from then on", async () => {
    const app = await added();
    expect(videos(app)).toEqual([]);
    await app.press("label:Show all videos");
    await app.waitFor("films-tracks", { state: "gone" });
    await app.waitFor("Semaphore");
    expect(videos(app)).toEqual(VIDEOS);
    // Each tells where it is, and is found by that.
    expect(app.texts("id:folder")[0]).toMatch(/Lighthouse E02\s*films \/ Lighthouse · [\d.]+\skB/);
    await app.type("label:Filter", "films-un");
    await app.waitUntil(() => videos(app).length === 2);
    expect(videos(app)).toEqual(["Foghorn", "Semaphore"]);
    await app.press("label:Clear");
    await app.waitUntil(() => videos(app).length === VIDEOS.length);
    // They are one queue.
    await app.press("Lighthouse E10");
    await app.waitFor("id:player");
    await app.keyboard.press("pagedown");
    await app.waitUntil(() => app.texts("id:player")[0]!.includes("Regatta E01"));
    await app.keyboard.press("escape");
    await app.waitFor("id:player", { state: "gone" });
    await app.press("Library");
    await app.press("role:link[tests]");
    await app.waitFor("Semaphore");
    await app.press("label:Show by folder");
    await app.waitFor("films-tracks");
    expect(videos(app)).toEqual([]);
  });

  test("leaves the others as they are", async () => {
    const app = await added();
    await app.press("label:Show all videos");
    await app.waitFor("Semaphore");
    await app.press("label:Show as a list");
    await app.waitFor("Folder");
    expect(app.texts().filter((text) => text === "films / Lighthouse")).toHaveLength(4);
    await app.press("label:Show by folder");
    await app.press("films");
    await app.waitFor("Harbour (2019)");
    expect([app.shows("Folder"), videos(app)]).toEqual([false, ["Harbour (2019)"]]);
    expect(app.shows("label:Show all videos")).toBe(true);
    // There is no folder in this one.
    await app.press("Lighthouse");
    await app.waitFor("Lighthouse E10");
    expect(app.shows("label:Show all videos")).toBe(false);
  });
});
