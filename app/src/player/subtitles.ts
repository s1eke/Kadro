// The subtitles of what plays: which there are, beside it and inside it, and
// what of them is on the screen now.
import { type Cue, type Opened, Player, type SubtitleFile, Subtitles } from "kadro-native";
import { batch, cleanup, computed, effect, locale, signal, untracked } from "nsh";
import { t } from "nsh/i18n";
import { settings } from "../store/settings";
import { codeOf, say as explain } from "../store/words";
import { taste, turn } from "./queue";
import type { Session } from "./session";
import { languageName, like, trackName } from "./tracks";

interface Track {
  /** The `SubtitleFile` it is from. */
  id: string;
  /** By their start. */
  cues: readonly Cue[];
  /** The latest end of a cue and all before it. */
  reach: number[];
}

/** What is wanted the next time that the video is opened, as `Media.subtitle` has it, and for the videos that follow. */
type Wish = readonly [id: string | null, like: typeof taste.subtitle];

/** From when to when no cue is missing: those inside a video are read as it plays. */
interface Known {
  from: number;
  until: number;
}

/** How many seconds before the end of what is known more is read, at the usual speed. */
const MARGIN = 5;
/** Milliseconds until it is asked again for what had not arrived. */
const PATIENCE = 700;
/** How many seconds before they are due pictures are loaded, at the usual speed. */
const SOON = 1.5;

const equals = (before: readonly Cue[], next: readonly Cue[]) =>
  before.length === next.length && before.every((cue, n) => cue === next[n]);

export type SubtitleState = ReturnType<typeof createSubtitles>;

/** What is wrong with a file that was chosen, for a code of `failure`. */
export function wrongWith(code: string): string {
  if (code === "notSubtitles") return t("player.notSubtitles");
  if (code === "empty") return t("player.noText");
  return code === "pictures" ? t("player.noPictures") : explain(code);
}

export function createSubtitles(session: Session) {
  const beside = signal<readonly SubtitleFile[]>([]);
  const inside = signal<readonly SubtitleFile[]>([]);
  /** Those of this video: files that are named like it, and what is inside it. */
  const own = () => [...beside().filter((file) => file.matching), ...inside()];
  /** What the user can choose from. The other files there may be for another video, or named by nobody. */
  const files = computed<readonly SubtitleFile[]>(() => [...own(), ...beside().filter((file) => !file.matching)]);
  const track = signal<Track | null>(null);
  /** On the screen now, the first to appear first. */
  const shown = signal<readonly Cue[]>([], { equals });
  /** Those with pictures that are due soon. What is loaded only then is missing for a moment: a sign that fades would flicker. */
  const coming = signal<readonly Cue[]>([], { equals });
  /** The code of why the last one chosen was not read. */
  const failure = signal<string | null>(null);

  let known: Known | null = null;
  /** What `toggle` hid. */
  let last: string | null = null;
  /** What takes the files that were given before the video was open. */
  const early: (() => void)[] = [];

  // Reading takes a while, from a server above all, and the user may choose others meanwhile. So each choice has a
  // number, and so has what comes by itself when a video opens.
  let numbers = 0;
  /** That of what is on the screen, be it none. What has a lower one comes too late. */
  let newest = 0;
  /** Those of what is on its way. */
  const pending = new Set<number>();
  /** The wish that goes with what is on the screen. */
  let settled: Wish = [null, undefined];
  const want = ([id, like]: Wish) => {
    session.setSubtitle(id);
    taste.subtitle = like;
  };

  effect(() => {
    const now = session.opened();
    queueMicrotask(() => {
      beside.set([]);
      inside.set([]);
      failure.set(null);
      track.set(null);
      last = null;
      pending.clear();
      if (!now) return;
      const number = ++numbers;
      pending.add(number);
      void begin(now, number).finally(() => pending.delete(number));
      for (const next of early.splice(0)) next();
    });
  });

  /** Looks for subtitles, and takes those chosen the last time, those like the ones before, or the best. */
  async function begin(now: Opened, number: number) {
    const chosen = session.subtitle();
    settled = [chosen, taste.subtitle];
    const { place } = now.media;
    const here = () => session.opened() === now;
    // The user may be faster.
    const waited = () => here() && session.subtitle() === chosen && !track();

    const found = Subtitles.find(place, locale()).catch(() => []).then((found) => {
      if (!here()) return;
      const elsewhere = chosen && !found.some((file) => file.id === chosen) ? Subtitles.byId(chosen) : null;
      // One the user took in the meantime is there already.
      const others = beside().filter((file) => !found.some((known) => known.id === file.id));
      beside.set([...others, ...(elsewhere ? [elsewhere] : []), ...found]);
    });
    const within = Subtitles.inside(now.id, locale()).catch(() => []).then((found) => {
      if (here()) inside.set(found);
    });

    if (chosen === "" || (chosen && !(await read(chosen, number)))) return;
    const wish = taste.subtitle;
    if (wish === null) return;
    if (wish) {
      await Promise.all([found, within]);
      const next = like(own(), wish, (file) => file.id, (file) => `${file.inside} ${file.label}`, (file) => file.inside);
      if (next?.readable && waited() && !(await read(next.id, number))) return;
    }
    if (!settings.subtitles()) return;
    for (const [there, list] of [[found, beside], [within, inside]] as const) {
      await there;
      for (const file of list()) {
        if (!waited()) return;
        if (file.matching && !(await read(file.id, number))) return;
      }
    }
  }

  /** Shows subtitles, unless what was chosen later is there. Then the `wish` is what is wanted. Tells the code of what is
   * wrong with them. */
  async function read(id: string, number: number, wish?: Wish): Promise<string | null> {
    const now = session.opened();
    if (!now) return null;
    const time = place();
    let cues: readonly Cue[] | undefined;
    let until = Infinity;
    try {
      if (id.startsWith("inside:")) {
        const said = await Subtitles.around(now.id, id, time);
        cues = said.cues;
        until = said.until ?? Infinity;
      } else {
        // These may count frames in place of seconds.
        const frames = /\.(sub|txt)$/i.test(id) ? await Player.frameRate(now.id) : null;
        cues = (await Subtitles.read(now.media.place, id, frames, locale()))[0]?.cues;
      }
    } catch (error) {
      return session.opened() === now ? (codeOf(error) ?? "other") : null;
    }
    if (session.opened() !== now || number < newest) return null;
    if (!cues) return "empty";
    newest = number;
    if (wish) want((settled = wish));
    known = id.startsWith("inside:") ? { from: time, until } : null;
    track.set(made(id, cues));
    return null;
  }

  function made(id: string, cues: readonly Cue[]): Track {
    const sorted = [...cues].sort((a, b) => a.start - b.start);
    let latest = 0;
    return { id, cues: sorted, reach: sorted.map((cue) => (latest = Math.max(latest, cue.end))) };
  }

  /** The moment whose subtitles are on the screen. */
  const place = () => (session.scrub() ?? session.now()) - session.delay();

  let asking = false;
  /** When to ask again for what had not arrived, and what does it if nothing else happens. */
  let again = 0;
  let patient: ReturnType<typeof setTimeout> | undefined;
  /** Reads on in those inside the video, when playback comes near the end of what is known, or is elsewhere. */
  async function follow({ id }: Track, time: number) {
    const now = session.opened();
    if (!now || !known || asking) return;
    const margin = MARGIN * Math.max(1, session.speed());
    const after = time - known.from;
    const enough = time < known.until - margin;
    const justAsked = after < margin && performance.now() < again;
    if (after > -0.05 && (enough || justAsked)) return;
    asking = true;
    const said = await Subtitles.around(now.id, id, time).catch(() => null);
    asking = false;
    const before = track();
    if (session.opened() !== now || before?.id !== id) return;
    known = { from: time, until: said ? (said.until ?? Infinity) : time };
    clearTimeout(patient);
    if (known.until < time + margin) {
      again = performance.now() + PATIENCE;
      patient = setTimeout(look, PATIENCE + 10);
    }
    if (said) track.set(made(id, kept(before.cues, said.cues)));
  }

  /** The cues of `next`, but the very ones of `before` where they say the same: what is on the screen stays there. */
  function kept(before: readonly Cue[], next: readonly Cue[]): Cue[] {
    const mark = ({ start, end, align, spans, pictures }: Cue) =>
      [start, end, align, ...spans.map(({ text }) => text), ...pictures.map(({ path }) => path)].join(" ");
    const there = new Map(before.map((cue) => [mark(cue), cue]));
    return next.map((cue) => {
      const same = there.get(mark(cue));
      // A text may be there twice, one over the other.
      there.delete(mark(cue));
      return same ?? cue;
    });
  }

  /** Shows subtitles, or none for `""`, and those like them in the videos that follow. Tells the code of what is wrong
   * with them. Nothing is when the user chose others since. */
  async function choose(id: string): Promise<string | null> {
    const now = session.opened();
    const number = ++numbers;
    const wish: Wish = [id, id === "" ? null : files().find((file) => file.id === id)];
    failure.set(null);
    want(wish);
    if (id === "") {
      newest = number;
      settled = wish;
      track.set(null);
      return null;
    }
    pending.add(number);
    const wrong = await read(id, number, wish);
    pending.delete(number);
    // Whoever went on to the next video meanwhile wants them there, too.
    if (session.opened() !== now || newest === number || number !== numbers) return null;
    // What was on the screen still is, and is wanted the next time.
    want(settled);
    failure.set(wrong);
    return wrong;
  }

  /** Takes files from anywhere into the list, and shows the first. Tells the code of what is wrong with that. They
   * wait for a video that is still opening. If it does not open, or the user goes on to another one, nothing becomes
   * of them. */
  function take(given: readonly SubtitleFile[]): Promise<string | null> {
    if (!session.opened()) {
      const mine = turn();
      return new Promise((done) => early.push(() => mine === turn() && done(take(given))));
    }
    const fresh = given.filter((file) => !files().some((known) => known.id === file.id));
    if (fresh.length > 0) beside.set([...fresh, ...beside()]);
    return choose(given[0]!.id);
  }

  /** Off, or on again with the ones that were there: then it gives what `choose` tells of them. */
  function toggle(): Promise<string | null> | null {
    const now = track();
    // What is on its way would be there in a moment.
    if (now || [...pending].some((number) => number > newest)) {
      last = now?.id || session.subtitle() || last;
      void choose("");
      return null;
    }
    const able = files().filter((file) => file.readable);
    const back = last ?? (able.find((file) => file.matching) ?? able[0])?.id;
    return back ? choose(back) : null;
  }

  /** `简体中文`, `日语 · Director's cut`, or the whole name of a file that says nothing more than the video's. */
  function nameOf(file: SubtitleFile): string {
    const { label, language } = file;
    if (file.inside) {
      const number = (id: string) => Number(id.split(":")[1]);
      const before = inside().filter((other) => number(other.id) < number(file.id));
      return trackName(language, label || null, t("player.subtitleNumber", { number: before.length + 1 }));
    }
    if (!label) return file.name;
    // A mark that means a language and nothing else is that language's name.
    if (!language || !/^[a-z]{2,3}([-_][a-z]{2,4})?$/i.test(label)) return label;
    return languageName(/^(zh|chi|zho|cn)$/i.test(label) ? "zh" : language);
  }

  // What is on the screen: looked up at every report of the player, and in
  // between when a cue begins or ends.
  let timer: ReturnType<typeof setTimeout> | undefined;
  const tell = (now: readonly Cue[], soon: readonly Cue[]) =>
    batch(() => {
      shown.set(now);
      coming.set(soon);
    });
  /** The first that begins after `time`. */
  function after({ cues }: Track, time: number): number {
    let low = 0;
    let high = cues.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (cues[middle]!.start <= time) low = middle + 1;
      else high = middle;
    }
    return low;
  }
  /** What is on the screen at `time`, the first to appear first. */
  function at(now: Track, time: number): Cue[] {
    const active: Cue[] = [];
    for (let n = after(now, time) - 1; n >= 0 && now.reach[n]! > time; n--) {
      if (now.cues[n]!.end > time) active.unshift(now.cues[n]!);
    }
    return active;
  }
  /** What is on the screen now, and what will be each time that one which `counts` appears in the next `seconds`. */
  function ahead(seconds: number, counts: (cue: Cue) => boolean): (readonly Cue[])[] {
    const now = track();
    const moments: (readonly Cue[])[] = [shown()];
    if (!now || !session.running()) return moments;
    const time = place();
    const until = time + seconds * session.speed();
    for (let n = after(now, time); n < now.cues.length && now.cues[n]!.start < until; n++) {
      if (counts(now.cues[n]!)) moments.push(at(now, now.cues[n]!.start));
    }
    return moments;
  }
  function look() {
    clearTimeout(timer);
    const now = track();
    if (!now) return tell([], []);
    const time = place();
    void follow(now, time);
    const { cues } = now;
    const low = after(now, time);
    const active = at(now, time);
    const next = Math.min(cues[low]?.start ?? Infinity, ...active.map(({ end }) => end));
    const soon: Cue[] = [];
    for (let n = low; n < cues.length && cues[n]!.start < time + SOON * session.speed(); n++) {
      if (cues[n]!.pictures.length > 0) soon.push(cues[n]!);
    }
    tell(active, soon);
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
  cleanup(() => {
    clearTimeout(timer);
    clearTimeout(patient);
  });

  return { files, track, shown, coming, ahead, failure, choose, take, toggle, nameOf };
}
