// The languages: which one the app starts in, and that each has all it needs.
import { availableLocales, t } from "nsh/i18n";
import { type App, describe, expect, open, test } from "nsh/test";

const start = (languages: string[], size = { width: 1180, height: 760 }) =>
  open("../App.tsx", {
    platform: "linux",
    ...size,
    locale: languages[0]!,
    localeSettings: { languages },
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
