// Where Chinese, Japanese and Korean characters come from on Windows.
import { effect, platform, setTheme } from "nsh";
import theme from "../../theme.json";
import { reads } from "../store/language";

/** The system's fonts for a language, by how its tag begins. Each has all that is usual in it, in one style. */
const FONTS: [RegExp, string][] = [
  [/^zh-(?:Hant|TW|HK|MO)\b/i, "Microsoft JhengHei UI"],
  [/^zh\b/i, "Microsoft YaHei UI"],
  [/^ja\b/i, "Yu Gothic UI"],
  [/^ko\b/i, "Malgun Gothic"],
];

/** The font Windows writes in, and after it the one for a language: what the first lacks comes from there. */
function fontsFor(tag: string): string | undefined {
  const font = FONTS.find(([begins]) => begins.test(tag))?.[1];
  return font && `system-ui, "${font}"`;
}

/**
 * Segoe UI, which Windows writes in, has none of these characters. For an app that speaks English it takes them from a
 * Japanese font, and simplified ones that this one lacks from yet another: they stand thin among the others, in the
 * same name of a film. So they all come from the font of the first such language that the user reads. Where nothing
 * says that they read any, it stays as it is.
 */
export function useFonts() {
  if (platform.os !== "windows") return;
  effect(() => {
    const fonts = reads().map(fontsFor).find(Boolean);
    const sans: Record<string, string> = fonts ? { "font-sans": fonts } : {};
    queueMicrotask(() => setTheme({ cssVars: { ...theme.cssVars, theme: { ...theme.cssVars.theme, ...sans } } }));
  });
}

/** Letters that only Japanese has. */
const KANA = /[\u3041-\u3096\u30a1-\u30fa]/;

/**
 * What a subtitle is written with when that is not what the app is. In a font for Chinese, Japanese would have shapes
 * that are wrong to those who read it.
 */
export const fontsOf = (text: string) => (platform.os === "windows" && KANA.test(text) ? fontsFor("ja") : undefined);
