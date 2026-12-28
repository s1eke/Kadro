// What went wrong, in words. The core's errors carry a code.
import { t, type TranslationKey } from "nsh/i18n";

const CODES = [
  "address", "unreachable", "certificate", "unauthorized", "forbidden", "notFound", "busy", "server",
  "protocol", "timeout", "notMedia", "changed", "closed", "storage", "file", "capture", "pictures",
  "empty", "passwordNeeded", "loginNeeded", "unavailable", "denied", "unreadable", "unplayable",
] as const;

type Code = (typeof CODES)[number];

export function codeOf(error: unknown): Code | null {
  const code = (error as { code?: string } | null)?.code;
  return CODES.includes(code as Code) ? (code as Code) : null;
}

export function explain(error: unknown): string {
  return say(codeOf(error));
}

export function say(code: string | null | undefined): string {
  const known = CODES.includes(code as Code) ? (code as Code) : "other";
  return t(`error.${known}` as TranslationKey);
}
