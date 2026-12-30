// What went wrong, in words. The core's errors carry a code.
import { t, type TranslationKey } from "nsh/i18n";

const CODES = [
  "address", "unreachable", "certificate", "unauthorized", "forbidden", "notFound", "busy", "server",
  "protocol", "timeout", "notMedia", "changed", "closed", "storage", "file", "capture", "pictures",
  "empty", "passwordNeeded", "loginNeeded", "unavailable", "denied", "unreadable", "unplayable", "dialect",
  "export", "unlisted", "numbers",
] as const;

type Code = (typeof CODES)[number];

export function codeOf(error: unknown): Code | null {
  const code = (error as { code?: string } | null)?.code;
  return CODES.includes(code as Code) ? (code as Code) : null;
}

/** What a change of a server's settings may mend. */
export const ofServer = (error: unknown) =>
  ["unauthorized", "forbidden", "certificate", "address", "export", "unlisted"].includes(codeOf(error) ?? "");

/** For somebody who gave no login: what is wrong is not that the server did not take it. */
export const ofGuest = (error: unknown) => (codeOf(error) === "unauthorized" ? { code: "loginNeeded" } : error);

export function explain(error: unknown): string {
  return say(codeOf(error));
}

export function say(code: string | null | undefined): string {
  const known = CODES.includes(code as Code) ? (code as Code) : "other";
  return t(`error.${known}` as TranslationKey);
}
