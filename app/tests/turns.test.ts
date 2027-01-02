// What is found out first of all that is in view.
import { expect, test } from "nsh/test";
import { turns } from "../src/store/turns";

/** Turns that tell what they do. What they work on ends when the test says so. */
function told(known: string[] = []) {
  const began: string[] = [];
  const missed: string[] = [];
  const ends = new Map<string, () => void>();
  const all = turns<string>({
    many: 2,
    known: async (item) => known.includes(item),
    work(item) {
      began.push(item);
      return new Promise<void>((end) => ends.set(item, end));
    },
    missed: (item) => missed.push(item),
  });
  const quiet = () => new Promise<void>((done) => setTimeout(done, 1));
  return {
    began,
    missed,
    /** These come into view, or are only passed on the way. */
    async come(items: string[], stay = true) {
      for (const item of items) {
        all.ask(item);
        if (stay) all.watch(item);
      }
      await quiet();
    },
    async end(item: string) {
      ends.get(item)!();
      await quiet();
    },
  };
}

test("those that came into view last are first, each screenful from its top down", async () => {
  const { began, come, end } = told();
  await come(["a1", "a2", "a3", "a4"]);
  expect(began).toEqual(["a1", "a2"]);
  await come(["b1", "b2", "b3"]);
  for (const item of ["a1", "a2", "b1", "b2"]) await end(item);
  expect(began).toEqual(["a1", "a2", "b1", "b2", "b3", "a3"]);
});

test("those that were only passed cost nothing", async () => {
  const { began, missed, come, end } = told();
  await come(["a1", "a2"]);
  await come(["b1", "b2", "b3"], false);
  await come(["c1"]);
  await end("a1");
  await end("a2");
  expect([began, missed]).toEqual([["a1", "a2", "c1"], ["b1", "b2", "b3"]]);
});

test("those that are known do not wait for their turn", async () => {
  const { began, come } = told(["a1", "a3"]);
  await come(["a1", "a2", "a3", "a4", "a5"]);
  expect(began).toEqual(["a2", "a4"]);
});
