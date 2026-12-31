// The languages: which one the app starts in, that each has all it needs, and what it is written with.
import { availableLocales, t } from "nsh/i18n";
import { type App, describe, expect, open, type OpenOptions, test } from "nsh/test";

const start = (languages: string[], more: OpenOptions = {}) =>
  open("../App.tsx", {
    platform: "linux",
    width: 1180,
    height: 760,
    locale: languages[0]!,
    localeSettings: { languages },
    ...more,
  });

/** Texts that are a key of their own, for want of a translation: `de.nav.library`. */
const bare = (app: App) => app.texts().filter((text) => /^[a-z]{2}(?:-\w+)*\.\w+\.\w+$/.test(text));

describe("the app starts in", () => {
  const library: [string[], string][] = [
    [["zh-CN"], "zh"],
    [["zh-Hans-SG"], "zh"],
    [["zh-TW"], "zh-Hant"],
    [["zh-Hant-HK"], "zh-Hant"],
    [["zh-HK", "en-HK"], "zh-Hant"],
    [["de-AT"], "de"],
    [["pt-PT"], "pt"],
    [["en-GB"], "en"],
    // It has no Norwegian: the next one the user reads.
    [["nb-NO", "fr-FR"], "fr"],
    [["nb-NO"], "en"],
  ];
  for (const [languages, own] of library) {
    test(`${own} for ${languages.join(", ")}`, async () => {
      const app = await start(languages);
      await app.waitFor(t("nav.library", { locale: own }));
      expect(app.shows(t("nav.settings", { locale: own }))).toBe(true);
    });
  }
});

describe("nothing is left untranslated in", () => {
  for (const tag of availableLocales()) {
    test(tag, async () => {
      const app = await start([tag]);
      const go = (to: "library" | "history" | "settings") => app.press(t(`nav.${to}`, { locale: tag }));
      await app.waitFor(t("nav.library", { locale: tag }));
      expect(bare(app)).toEqual([]);
      await go("history");
      expect(bare(app)).toEqual([]);
      await go("settings");
      await app.waitFor(t("settings.language", { locale: tag }));
      expect(bare(app)).toEqual([]);
    });
  }
});

test("a language chosen in the settings is there at once, and the system's comes back", async () => {
  const app = await start(["en-US"]);
  await app.waitFor("Library");
  await app.press("Settings");
  await app.press("label:Language");
  await app.press("Русский");
  await app.waitFor("Медиатека");
  await app.press(`label:${t("settings.language", { locale: "ru" })}`);
  await app.press(`role:menuitemradio[${t("settings.system", { locale: "ru" })}]`);
  await app.waitFor("Library");
});

/** What a text is written with: nothing where that is left to the system. */
const fonts = (app: App, text = "Kadro") => app.spanStyle(`text:${text} >> nth=0`).fontFamily;

describe("characters that the font of Windows lacks come from", () => {
  const known: [string, string[], string?][] = [
    ["Microsoft YaHei UI", ["zh-Hans-CN", "en-US"]],
    ["Microsoft YaHei UI", ["en-US", "zh-CN"]],
    ["Microsoft JhengHei UI", ["zh-HK"]],
    ["Microsoft JhengHei UI", ["en-US", "zh-Hant-TW", "zh-CN"]],
    ["Yu Gothic UI", ["de-DE", "ja-JP", "zh-CN"]],
    ["Malgun Gothic", ["ko-KR"]],
    // Windows displays English, and all that tells more is the region.
    ["Microsoft YaHei UI", ["en-US"], "zh-CN"],
  ];
  for (const [font, languages, locale = languages[0]] of known) {
    test(`${font} for ${languages.join(", ")} in ${locale}`, async () => {
      const app = await start(languages, { platform: "windows", locale });
      await app.waitFor("id:library");
      expect(fonts(app)).toBe(`system-ui, "${font}"`);
    });
  }

  test("wherever Windows sees fit when nothing tells, as on the other systems", async () => {
    for (const app of [await start(["en-US"], { platform: "windows" }), await start(["zh-CN"])]) {
      await app.waitFor("id:library");
      expect(fonts(app)).toBeUndefined();
    }
  });

  test("the font of the language chosen in the settings, at once", async () => {
    const app = await start(["en-US", "ja-JP"], { platform: "windows" });
    await app.waitFor("id:library");
    expect(fonts(app)).toBe('system-ui, "Yu Gothic UI"');
    await app.press("Settings");
    await app.press("label:Language");
    await app.press("简体中文");
    await app.waitFor(t("nav.library", { locale: "zh" }));
    expect(fonts(app)).toBe('system-ui, "Microsoft YaHei UI"');
  });

  test("a Japanese font for subtitles in Japanese, whatever the user reads", async () => {
    const lines = (platform: "windows" | "linux") =>
      open("parts/lines.tsx", { platform, locale: "zh-CN", localeSettings: { languages: ["zh-CN"] } });
    const app = await lines("windows");
    await app.waitFor("text:我们必须觉醒 >> nth=0");
    const all = ["我们必须觉醒", "私たちは目を覚ます", "カメラ", "약속"].map((text) => fonts(app, text));
    const [chinese, japanese] = ['system-ui, "Microsoft YaHei UI"', 'system-ui, "Yu Gothic UI"'];
    expect(all).toEqual([chinese, japanese, japanese, chinese]);
    const other = await lines("linux");
    await other.waitFor("text:私たちは目を覚ます >> nth=0");
    expect(fonts(other, "私たちは目を覚ます")).toBeUndefined();
  });
});
