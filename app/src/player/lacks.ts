// What a film needs that this system does not have, and where that comes from.
import { platform } from "nsh";
import { t } from "nsh/i18n";
import type { Session } from "./session";

/** The decoders for pictures that Windows may come without, by their numbers in Microsoft's store. */
const EXTENSIONS: Record<string, string> = {
  "H.265": "9NMZLZ57R3T7",
  AV1: "9MVZQVXJBQ9V",
  VP9: "9N4D0MSMP0PT",
  "MPEG-2": "9N95Q1ZZPMH4",
};
export const extension = (session: Session) => {
  const format = session.lacking()?.picture;
  return platform.os === "windows" && format ? EXTENSIONS[format] : undefined;
};

/** Where a missing decoder comes from, on systems that have them apart. */
export const remedy = (session: Session) => {
  if (platform.os === "linux") return t("error.plugins");
  return extension(session) ? t("error.extension") : "";
};

/** The format of a picture that is not to be seen while the film goes on. */
export const unseen = (session: Session) =>
  session.failure() || session.countdown() !== null ? null : (session.lacking()?.picture ?? null);

export const lines = (...texts: string[]) => texts.filter(Boolean).join("\n");
