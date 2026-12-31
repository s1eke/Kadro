// The language the app speaks: the system's, or one the user picked. Each has a file in `locales/`, and is on the list
// as soon as that is there.
import { computed, locale, localeSettings, untracked } from "nsh";
import { availableLocales, t } from "nsh/i18n";
import { settings } from "./settings";

/** What the system prefers, before the app chose anything. */
const preferred = untracked(localeSettings).languages;
/** The same, and the language of the user's region: Windows only names those it displays, often English alone. */
const known = [...preferred, untracked(locale)];

const spoken = (tag: string) => availableLocales().some((own) => tag === own || tag.startsWith(`${own}-`));

/**
 * The tag for `setLocale`. `null` leaves it to NSH, which takes the first language of the system's that the app speaks.
 * It takes `zh-TW` for `zh`, though, which is Simplified Chinese here: places that write Traditional say so with this.
 */
export const speaking = computed<string | null>(() => {
  const language = settings.language();
  if (language !== "system") return language;
  const first = preferred.find(spoken);
  return first && /^zh-(?:TW|HK|MO)$/i.test(first) ? first.replace(/^zh/i, "zh-Hant") : null;
});

/** The languages the user reads, as far as is known: the one the app speaks for them, then what the system knows. */
export const reads = computed(() => {
  const own = speaking();
  return own ? [own, ...known] : known;
});

/** Every language the app speaks, by the name it has for itself. */
export const languages = computed(() =>
  availableLocales()
    .map((tag) => ({ tag, name: t("language.own", { locale: tag }) }))
    .sort((a, b) => a.name.localeCompare(b.name)),
);
