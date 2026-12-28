// What the sounds and subtitles of a video are called, and which of those of
// the next one are like the ones that were chosen.
import type { SoundTrack } from "kadro-native";
import { t, type TranslationKey } from "nsh/i18n";

/** Those the app's texts have a name for. */
const TRANSLATED = [
  "zh", "zh-Hans", "zh-Hant", "en", "ja", "ko", "fr", "de", "es", "pt", "it", "ru", "th", "vi", "ar",
];

/** What languages call themselves, and what English calls them: that is how files write them. */
const NAMES: Record<string, string> = {
  "zh": "中文|Chinese", "zh-Hans": "简体中文|Simplified Chinese", "zh-Hant": "繁體中文|Traditional Chinese",
  "yue": "粵語|Cantonese", "en": "English", "ja": "日本語|Japanese", "ko": "한국어|Korean", "fr": "Français|French",
  "de": "Deutsch|German", "es": "Español|Spanish", "pt": "Português|Portuguese", "it": "Italiano|Italian",
  "ru": "Русский|Russian", "th": "ไทย|Thai", "vi": "Tiếng Việt|Vietnamese", "ar": "العربية|Arabic",
  "id": "Bahasa Indonesia|Indonesian", "ms": "Bahasa Melayu|Malay", "fil": "Filipino", "tl": "Tagalog",
  "hi": "हिन्दी|Hindi", "bn": "বাংলা|Bengali", "ta": "தமிழ்|Tamil", "te": "తెలుగు|Telugu", "ml": "മലയാളം|Malayalam",
  "kn": "ಕನ್ನಡ|Kannada", "mr": "मराठी|Marathi", "gu": "ગુજરાતી|Gujarati", "pa": "ਪੰਜਾਬੀ|Punjabi", "ur": "اردو|Urdu",
  "ne": "नेपाली|Nepali", "si": "සිංහල|Sinhala", "my": "မြန်မာ|Burmese", "km": "ខ្មែរ|Khmer", "lo": "ລາວ|Lao",
  "bo": "བོད་སྐད།|Tibetan", "ug": "ئۇيغۇرچە|Uyghur", "mn": "Монгол|Mongolian", "kk": "Қазақша|Kazakh",
  "uz": "Oʻzbekcha|Uzbek", "az": "Azərbaycanca|Azerbaijani", "hy": "Հայերեն|Armenian", "ka": "ქართული|Georgian",
  "fa": "فارسی|Persian", "he": "עברית|Hebrew", "tr": "Türkçe|Turkish", "el": "Ελληνικά|Greek",
  "bg": "Български|Bulgarian", "mk": "Македонски|Macedonian", "sr": "Српски|Serbian", "hr": "Hrvatski|Croatian",
  "bs": "Bosanski|Bosnian", "sl": "Slovenščina|Slovenian", "sq": "Shqip|Albanian", "ro": "Română|Romanian",
  "hu": "Magyar|Hungarian", "cs": "Čeština|Czech", "sk": "Slovenčina|Slovak", "pl": "Polski|Polish",
  "uk": "Українська|Ukrainian", "be": "Беларуская|Belarusian", "lt": "Lietuvių|Lithuanian", "lv": "Latviešu|Latvian",
  "et": "Eesti|Estonian", "fi": "Suomi|Finnish", "sv": "Svenska|Swedish", "no": "Norsk|Norwegian",
  "nb": "Norsk bokmål|Norwegian Bokmål", "nn": "Norsk nynorsk|Norwegian Nynorsk", "da": "Dansk|Danish",
  "is": "Íslenska|Icelandic", "nl": "Nederlands|Dutch", "ca": "Català|Catalan", "eu": "Euskara|Basque",
  "gl": "Galego|Galician", "ga": "Gaeilge|Irish", "cy": "Cymraeg|Welsh", "la": "Latina|Latin",
  "af": "Afrikaans", "sw": "Kiswahili|Swahili",
};

/** The language without its script and its region. */
export const base = (tag: string) => tag.split("-")[0]!.toLowerCase();

/** `简体中文`, `葡萄牙语 (BR)`, `Türkçe`: in the app's language, or else in its own. */
export function languageName(tag: string): string {
  const known = [tag, base(tag)].find((name) => name in NAMES);
  if (!known) return tag;
  const name = TRANSLATED.includes(known)
    ? t(`language.${known.replace("-", "")}` as TranslationKey)
    : NAMES[known]!.split("|")[0]!;
  const region = known === tag ? null : /-([A-Z]{2}|\d{3})\b/.exec(tag)?.[1];
  return region ? `${name} (${region})` : name;
}

/** `日语 · 评论音轨`, `English (SDH)`: a language and what the maker of the video wrote, nothing of it twice. */
export function trackName(language: string | null, title: string | null, otherwise: string): string {
  if (!language) return title || otherwise;
  const name = languageName(language);
  if (!title) return name;
  const written = title.toLowerCase();
  const names = [name, ...(NAMES[language] ?? "").split("|"), ...(NAMES[base(language)] ?? "").split("|")];
  const said = names.filter(Boolean).map((name) => name.toLowerCase());
  if (said.includes(written)) return name;
  return said.some((name) => written.includes(name)) ? title : `${name} · ${title}`;
}

/** `单声道`, `立体声`, `5.1`. */
export function channelsName(count: number): string {
  if (count === 1) return t("facts.mono");
  if (count === 2) return t("facts.stereo");
  if (count === 6) return "5.1";
  if (count === 8) return "7.1";
  return t("facts.channels", { count });
}

export const soundName = (sound: SoundTrack) =>
  trackName(sound.language, sound.title, t("player.soundNumber", { number: sound.number + 1 }));

/**
 * The one of `all` that is like `chosen`, which another video of the same queue has: one in the same language that
 * shares the first of `marks` any does, or else the first in it.
 */
export function like<T extends { language: string | null }>(
  all: readonly T[],
  chosen: T,
  ...marks: ((track: T) => unknown)[]
): T | null {
  const same = all.filter((track) => track.language === chosen.language);
  for (const mark of marks) {
    const found = same.find((track) => mark(track) === mark(chosen));
    if (found) return found;
  }
  return (chosen.language && same[0]) || null;
}
