// The light table: films lie on it, one below the other. The arrow keys go along each, and across to the next.
import { cleanup, effect, type KeyEvent, type ViewRef } from "nsh";
import { keyboardAt, touch, useArrival } from "../nav";

interface Frame {
  view: () => ViewRef | undefined;
  index: () => number;
}

export interface Film {
  /** Says that a frame is there, in the component that shows it. */
  lay: (view: Frame["view"], index: Frame["index"]) => void;
  /** For the view that all its frames are in. */
  keys: Partial<ReturnType<typeof walkBy>>;
}

/** For a view with things in it to walk through: `walk` hears which of the keys was pressed, by itself. */
export const walkBy = (keys: readonly string[], walk: (key: string) => void) => ({
  captureKeys: keys,
  onKeyDown: ({ key, modifiers: { control, alt, shift, platform } }: KeyEvent) => {
    if (!(control || alt || shift || platform)) walk(key);
  },
});

/** `toTop` shows the page from its beginning, for who goes further up than there are films. */
export function useTable(toTop?: () => void) {
  const films = new Set<Set<Frame>>();
  const comes = useArrival();

  /** To the nearest in the next row up or down, whichever film that is on. */
  const across = async (from: ViewRef, down: boolean) => {
    const views = [...films].flatMap((frames) => [...frames]).flatMap(({ view }) => view() ?? []);
    const [here, ...there] = await Promise.all([from, ...views].map((view) => view.measure()));
    if (!here) return;
    let next: { view: ViewRef; far: number; aside: number } | undefined;
    there.forEach((at, n) => {
      if (!at) return;
      const middle = ({ pagePosition, bounds }: typeof at) => pagePosition.x + bounds.size.width / 2;
      const far = (at.pagePosition.y - here.pagePosition.y) * (down ? 1 : -1);
      const aside = Math.abs(middle(at) - middle(here));
      if (far < 1) return;
      if (!next || far < next.far - 1 || (far < next.far + 1 && aside < next.aside)) next = { view: views[n]!, far, aside };
    });
    if (next) next.view.focus();
    else if (!down) toTop?.();
  };

  /** A film of so many frames. Of one that is not all there, `show` has the frame at that place come. */
  return (length: () => number, more: { across?: () => number; show?: (index: number) => void } = {}): Film => {
    const frames = new Set<Frame>();
    films.add(frames);
    cleanup(() => films.delete(frames));
    let wanted = -1;

    const go = (index: number) => {
      const frame = [...frames].find((frame) => frame.index() === index);
      if (frame) return frame.view()?.focus();
      wanted = index;
      more.show?.(index);
    };

    const walk = (key: string) => {
      const from = [...frames].find((frame) => frame.view() === keyboardAt());
      if (!from) return;
      const at = from.index();
      const last = length() - 1;
      const row = more.across?.() ?? Infinity;
      if (key === "ArrowLeft") at > 0 && go(at - 1);
      else if (key === "ArrowRight") at < last && go(at + 1);
      else if (key === "Home") go(0);
      else if (key === "End") go(last);
      else if (key === "ArrowUp" && at >= row) go(at - row);
      // The last row may be a short one.
      else if (key === "ArrowDown" && Math.floor(at / row) < Math.floor(last / row)) go(Math.min(last, at + row));
      else if (key === "ArrowUp" || key === "ArrowDown") void across(from.view()!, key === "ArrowDown");
    };

    return {
      lay: (view, index) => {
        const frame = { view, index };
        frames.add(frame);
        cleanup(() => frames.delete(frame));
        effect(() => {
          if (index() !== wanted && !(index() === 0 && comes())) return;
          wanted = -1;
          view()?.focus();
        });
      },
      keys: touch ? {} : walkBy(["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End"], walk),
    };
  };
}

export type Table = ReturnType<typeof useTable>;
