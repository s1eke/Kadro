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

/** `52 秒`, `23 分钟`, `1 小时 12 分钟`: a length to plan with. */
export function span(seconds: number): string {
  if (seconds < 59.5) return t("span.seconds", { seconds: Math.max(1, Math.round(seconds)) });
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return t("span.minutes", { minutes });
  const hours = Math.floor(minutes / 60);
  return minutes % 60 === 0 ? t("span.hours", { hours }) : t("span.both", { hours, minutes: minutes % 60 });
}

export function bytes(size: number | null | undefined): string {
  if (size == null) return "";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let unit = 0;
  while (size >= 1000 && unit < units.length - 1) {
    size /= 1000;
    unit++;
  }
  const digits = unit < 2 || size >= 100 ? 0 : 1;
  return `${size.toLocaleString(locale(), { maximumFractionDigits: digits })} ${units[unit]}`;
}

/** `1×`, `1.5×`, `1.25×`. */
export function speed(rate: number): string {
  return `${Number(rate.toFixed(2))}×`;
}

const DAY = 86_400_000;

function midnight(moment: number): number {
  return new Date(moment).setHours(0, 0, 0, 0);
}

/** `今天`, `昨天`, `星期三`, `3月4日`, `2024年3月4日`. */
export function day(moment: number): string {
  const days = Math.round((midnight(Date.now()) - midnight(moment)) / DAY);
  if (days <= 0) return t("day.today");
  if (days === 1) return t("day.yesterday");
  const date = new Date(moment);
  if (days < 7) return date.toLocaleDateString(locale(), { weekday: "long" });
  const year = date.getFullYear() === new Date().getFullYear() ? undefined : "numeric";
  return date.toLocaleDateString(locale(), { year, month: "long", day: "numeric" });
}

/** A date for a column: `2024/3/4`. */
export function date(moment: number | null | undefined): string {
  if (moment == null) return "";
  return new Date(moment).toLocaleDateString(locale(), { year: "numeric", month: "numeric", day: "numeric" });
}
