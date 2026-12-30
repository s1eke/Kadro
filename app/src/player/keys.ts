// The player's keys: PotPlayer's, which many hands know. The settings list
// them, the player binds them.
import { platform } from "nsh";
import type { TranslationKey } from "nsh/i18n";

export type Command =
  | "toggle" | "restart" | "previous" | "next"
  | "back" | "ahead" | "backMore" | "aheadMore" | "backMost" | "aheadMost" | "frameBack" | "frameAhead"
  | "slower" | "faster" | "usualSpeed"
  | "louder" | "softer" | "mute" | "sound"
  | "fullScreen" | "capture" | "facts" | "queue"
  | "loopStart" | "loopEnd" | "loopOff"
  | "subtitles" | "subtitlesEarlier" | "subtitlesLater" | "subtitlesInTime";

export interface Key {
  command: Command;
  keys: string[];
  /** Held down, it goes on. */
  repeat?: boolean;
}

/** Whether the user can choose between the sounds of a video. Apple's players keep them to themselves. */
export const SOUNDS = platform.os === "linux" || platform.os === "windows" || platform.os === "android";

export const KEYS: { title: TranslationKey; of: Key[] }[] = [
  {
    title: "keys.play",
    of: [
      { command: "toggle", keys: ["space"] },
      { command: "restart", keys: ["backspace"] },
      { command: "previous", keys: ["pageup"] },
      { command: "next", keys: ["pagedown"] },
      { command: "queue", keys: ["l"] },
    ],
  },
  {
    title: "keys.move",
    of: [
      { command: "back", keys: ["left"], repeat: true },
      { command: "ahead", keys: ["right"], repeat: true },
      { command: "backMore", keys: ["mod+left"], repeat: true },
      { command: "aheadMore", keys: ["mod+right"], repeat: true },
      { command: "backMost", keys: ["shift+left"], repeat: true },
      { command: "aheadMost", keys: ["shift+right"], repeat: true },
      { command: "frameBack", keys: ["d"], repeat: true },
      { command: "frameAhead", keys: ["f"], repeat: true },
    ],
  },
  {
    title: "keys.speed",
    of: [
      { command: "slower", keys: ["x"], repeat: true },
      { command: "faster", keys: ["c"], repeat: true },
      { command: "usualSpeed", keys: ["z"] },
    ],
  },
  {
    title: "keys.picture",
    of: [
      { command: "fullScreen", keys: ["enter"] },
      { command: "louder", keys: ["up"], repeat: true },
      { command: "softer", keys: ["down"], repeat: true },
      { command: "mute", keys: ["m"] },
      ...(SOUNDS ? [{ command: "sound" as const, keys: ["a"] }] : []),
      { command: "capture", keys: ["mod+e"] },
      { command: "facts", keys: ["i"] },
      { command: "loopStart", keys: ["["] },
      { command: "loopEnd", keys: ["]"] },
      { command: "loopOff", keys: ["\\"] },
    ],
  },
  {
    title: "keys.subtitles",
    of: [
      { command: "subtitles", keys: ["alt+h"] },
      { command: "subtitlesEarlier", keys: [","], repeat: true },
      { command: "subtitlesLater", keys: ["."], repeat: true },
      { command: "subtitlesInTime", keys: ["/"] },
    ],
  },
];

/** The first key of a command, for a tooltip. */
export function keyFor(command: Command): string | undefined {
  for (const group of KEYS) for (const key of group.of) if (key.command === command) return key.keys[0];
  return undefined;
}
