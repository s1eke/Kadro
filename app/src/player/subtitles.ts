// The subtitles of what plays: which files there are, and what is on the
// screen now.
import { type Cue, Player, type SubtitleFile, Subtitles } from "kadro-native";
import { cleanup, effect, locale, signal, untracked } from "nsh";
import { t, type TranslationKey } from "nsh/i18n";
import { settings } from "../store/settings";
import { codeOf } from "../store/words";
import type { Session } from "./session";

interface Track {
  /** The `SubtitleFile` it is from. */
  id: string;
  /** By their start. */
  cues: readonly Cue[];
  /** The latest end of a cue and all before it. */
  reach: number[];
}

export type SubtitleState = ReturnType<typeof createSubtitles>;

const LANGUAGES = ["zh-Hans", "zh-Hant", "en", "ja", "ko", "fr", "de", "es", "pt", "it", "ru", "th", "vi", "ar"];

/** What tells a file from the others beside the video: `简体中文`, `director's cut`, or its whole name. */
export function calledOf(file: SubtitleFile): string {
  const { label, language } = file;
  if (!label) return file.name;
  // A mark that means a language and nothing else is that language's name.
  if (!language || !LANGUAGES.includes(language) || !/^[a-z]{2,3}([-_][a-z]{2,4})?$/i.test(label)) return label;
  const which = /^(zh|chi|zho|cn)$/i.test(label) ? "zh" : language.replace("-", "");
  return t(`language.${which}` as TranslationKey);
}

export function createSubtitles(session: Session) {
  /** What the user can choose from. */
  const files = signal<readonly SubtitleFile[]>([]);
  const track = signal<Track | null>(null);
  /** On the screen now, the first to appear first. */
  const shown = signal<readonly Cue[]>([]);
  /** The code of why the last one chosen was not read. */
  const failure = signal<string | null>(null);

  effect(() => {
    const now = session.opened();
    queueMicrotask(() => {
      files.set([]);
      failure.set(null);
      track.set(null);
      if (now) void begin();
    });
  });

  /** Looks for files, and takes the one chosen the last time, or the best. */
  async function begin() {
    const now = session.opened()!;
    const { place, subtitle: chosen } = now.media;
    const found = await Subtitles.find(place, locale()).catch(() => []);
    if (session.opened() !== now) return;
    const earlier = chosen && !found.some((file) => file.id === chosen) ? byId(chosen) : null;
    files.set(earlier ? [earlier, ...found] : found);
    if (session.subtitle() === "") return;
    if (chosen && (await read(chosen))) return;
    if (!settings.subtitles()) return;
    for (const file of found) {
      // The user may have been faster.
      if (session.opened() !== now || session.subtitle() !== chosen) return;
      if (file.matching && (await read(file.id))) return;
    }
  }

  /** One from elsewhere, chosen or dropped before. */
  const byId = (id: string) => Subtitles.byId(id);

  async function read(id: string): Promise<string | null> {
    const now = session.opened();
    if (!now) return null;
    let tracks;
    try {
      // These may count frames in place of seconds.
      const frames = /\.(sub|txt)$/i.test(id) ? await Player.frameRate(now.id) : null;
      tracks = await Subtitles.read(now.media.place, id, frames, locale());
    } catch (error) {
      if (session.opened() === now) lost = codeOf(error) ?? "other";
      return null;
    }
    const cues = tracks[0]?.cues;
    if (session.opened() !== now || !cues) return null;
    const sorted = [...cues].sort((a, b) => a.start - b.start);
    let latest = 0;
    const reach = sorted.map((cue) => (latest = Math.max(latest, cue.end)));
    track.set({ id, cues: sorted, reach });
    return id;
  }
  let lost: string | null = null;

  /** Shows the subtitles of a file, or none for `""`. */
  async function choose(id: string) {
    failure.set(null);
    session.setSubtitle(id);
    if (id === "") {
      track.set(null);
      return true;
    }
    const taken = await read(id);
    if (!taken && session.subtitle() === id) failure.set(lost);
    return taken !== null;
  }

  /** Takes a file from anywhere on this device. */
  const add = (path: string) => take(Subtitles.byId(`file:${path}`));

  /** Shows a file of the user's choice. Not when it is no subtitle file. */
  async function take(file: SubtitleFile | null): Promise<boolean> {
    if (!file) return false;
    if (!files().some((known) => known.id === file.id)) files.set([file, ...files()]);
    return choose(file.id);
  }

  /** Off, or on again with the ones that were there. */
  let last: string | null = null;
  function toggle(): boolean {
    const now = track();
    if (now) {
      last = now.id;
      void choose("");
      return false;
    }
    const back = last ?? files()[0]?.id;
    if (back) void choose(back);
    return !!back;
  }

  // What is on the screen: looked up at every report of the player, and in
  // between when a cue begins or ends.
  let timer: ReturnType<typeof setTimeout> | undefined;
  function look() {
    clearTimeout(timer);
    const now = track();
    if (!now) {
      if (shown().length > 0) shown.set([]);
      return;
    }
    const time = (session.scrub() ?? session.now()) - session.delay();
    const { cues, reach } = now;
    let low = 0;
    let high = cues.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (cues[middle]!.start <= time) low = middle + 1;
      else high = middle;
    }
    const active: Cue[] = [];
    let next = cues[low]?.start ?? Infinity;
    for (let n = low - 1; n >= 0 && reach[n]! > time; n--) {
      const cue = cues[n]!;
      if (cue.end <= time) continue;
      active.unshift(cue);
      next = Math.min(next, cue.end);
    }
    const before = shown();
    if (active.length !== before.length || active.some((cue, n) => cue !== before[n])) shown.set(active);
    if (session.running() && next < Infinity) {
      const wait = ((next - time) / session.speed()) * 1000;
      if (wait < 1000) timer = setTimeout(look, Math.max(4, wait + 2));
    }
  }
  effect(() => {
    track();
    session.time();
    session.scrub();
    session.delay();
    session.speed();
    session.running();
    untracked(() => queueMicrotask(look));
  });
  cleanup(() => clearTimeout(timer));

  return { files, track, shown, failure, choose, add, take, toggle };
}
