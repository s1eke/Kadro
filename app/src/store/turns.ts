// Finding something out about what is in view, where there is more of that than can be done at once.
import { cleanup } from "nsh";

export interface Turns<T> {
  /** Has it found out about one of them. */
  ask: (item: T) => void;
  /** Says that one is in view. To be called by what shows it, as long as nothing is found out. */
  watch: (item: T) => void;
}

/**
 * Does `work` for those that are asked for, so `many` at a time: first for what came into view last, and of what came
 * together from its top down. Who goes through a thousand films waits for none that they passed: what is out of view
 * when it is its turn is `missed`.
 */
export function turns<T>(how: {
  many: number;
  /** Whether all about one is known already, and told. It costs nothing, so that all are asked for it at once. */
  known: (item: T) => Promise<boolean>;
  work: (item: T) => Promise<unknown>;
  missed: (item: T) => void;
}): Turns<T> {
  /** Those that came last are at the end. */
  const waiting: T[][] = [];
  /** By how many each is shown. */
  const shown = new Map<T, number>();
  let coming: T[] = [];
  let busy = 0;

  const next = (): T | undefined => {
    for (let last = waiting.at(-1); last; last = waiting.at(-1)) {
      const item = last.shift();
      if (item === undefined) waiting.pop();
      else if (shown.has(item)) return item;
      else how.missed(item);
    }
    return undefined;
  };
  const go = () => {
    while (busy < how.many) {
      const item = next();
      if (item === undefined) return;
      busy++;
      void how.work(item).finally(() => {
        busy--;
        go();
      });
    }
  };
  const look = async () => {
    const items = coming;
    coming = [];
    const known = await Promise.all(items.map(how.known));
    waiting.push(items.filter((_, at) => !known[at]));
    go();
  };
  return {
    ask(item) {
      if (coming.push(item) === 1) queueMicrotask(look);
    },
    watch(item) {
      shown.set(item, (shown.get(item) ?? 0) + 1);
      cleanup(() => {
        const others = shown.get(item)! - 1;
        if (others > 0) shown.set(item, others);
        else shown.delete(item);
      });
    },
  };
}
