// Numbers and moments as people read them.
import { locale } from "nsh";
import { t } from "nsh/i18n";

/** `4:05`, `1:02:09`. With `like`, as many parts as that length has, so that a running clock keeps its width. */
export function clock(seconds: number | null | undefined, like?: number): string {
  if (seconds == null || !Number.isFinite(seconds)) return "–:––";
  const whole = Math.max(0, Math.floor(seconds));
  const two = (part: number) => String(part).padStart(2, "0");
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor(whole / 60) % 60;
  const longest = Math.max(whole, like ?? 0);
  if (longest >= 3600) return `${hours}:${two(minutes)}:${two(whole % 60)}`;
  return `${longest >= 600 ? two(minutes) : minutes}:${two(whole % 60)}`;
}

/** The edge print's time: always `00:42:10`. */
export function timecode(seconds: number | null | undefined): string {
  const whole = Math.max(0, Math.floor(seconds ?? 0));
  const parts = [Math.floor(whole / 3600), Math.floor(whole / 60) % 60, whole % 60];
  return parts.map((part) => String(part).padStart(2, "0")).join(":");
}

/** `52 秒`, `23 分钟`, `1 小时 12 分钟`: a length to plan with. Seconds are those of `clock`, which often stands beside it. */
export function span(seconds: number): string {
  if (seconds < 60) return t("span.seconds", { seconds: Math.max(1, Math.floor(seconds)) });
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return t("span.minutes", { minutes });
  const hours = Math.floor(minutes / 60);
  return minutes % 60 === 0 ? t("span.hours", { hours }) : t("span.both", { hours, minutes: minutes % 60 });
}

/** The same for what nobody knows to the second: a wait. */
export const roughly = (seconds: number) => span(seconds < 60 ? Math.ceil(seconds / 10) * 10 : seconds);

/** `640 kB`, `1.4 GB`, in the language's own words: `1,4 Go`. */
export function bytes(size: number | null | undefined): string {
  if (size == null) return "";
  const units = ["kilobyte", "megabyte", "gigabyte", "terabyte"];
  let unit = 0;
  let count = size / 1000;
  while (count >= 1000 && unit < units.length - 1) {
    count /= 1000;
    unit++;
  }
  // Something is never nothing.
  if (unit === 0) count = size > 0 ? Math.max(1, count) : 0;
  const digits = unit === 0 || count >= 100 ? 0 : 1;
  const format = { style: "unit", unit: units[unit], unitDisplay: "short", maximumFractionDigits: digits } as const;
  // No line ends between the number and its unit.
  return new Intl.NumberFormat(locale(), format).format(count).replace(" ", "\u00a0");
}

/** `3.2 MB/s` */
export const pace = (speed: number) => t("span.pace", { size: bytes(speed) });

/** A title and what stands beneath it, as screen readers say them. */
export const labelOf = (title: string, note?: string | null) => (note ? t("label.both", { title, note }) : title);

/**
 * A large title, for the eye. Chinese and Japanese break between any two characters, and one alone on the second line
 * looks like a mistake: the last ones stay together, by word joiners.
 */
export const together = (title: string) =>
  title.replace(/[\u2e80-\u9fff\uf900-\ufaff\uff00-\uffef]{2,6}$/, (end) => [...end].join("\u2060"));

/** `1×`, `1.5×`, `1.25×`; with `digits`, always as many: `1.00×`. */
export function speed(rate: number, digits = 0): string {
  return `${rate.toLocaleString(locale(), { minimumFractionDigits: digits, maximumFractionDigits: 2 })}×`;
}

const DAY = 86_400_000;

function midnight(moment: number): number {
  return new Date(moment).setHours(0, 0, 0, 0);
}

/** A day as the head of a part: `今天`, `昨天`, `星期三`, `3月4日`, `2024年3月4日`. */
export function day(moment: number): string {
  const days = Math.round((midnight(Date.now()) - midnight(moment)) / DAY);
  if (days <= 0) return t("day.today");
  if (days === 1) return t("day.yesterday");
  const date = new Date(moment);
  if (days < 7) {
    // Russian, French, Spanish and Portuguese write it small, but not where a line begins with it.
    const name = date.toLocaleDateString(locale(), { weekday: "long" });
    return name.charAt(0).toUpperCase() + name.slice(1);
  }
  const year = date.getFullYear() === new Date().getFullYear() ? undefined : "numeric";
  return date.toLocaleDateString(locale(), { year, month: "long", day: "numeric" });
}

/** A date for a column: `2024/3/4`. */
export function date(moment: number | null | undefined): string {
  if (moment == null) return "";
  return new Date(moment).toLocaleDateString(locale(), { year: "numeric", month: "numeric", day: "numeric" });
}
