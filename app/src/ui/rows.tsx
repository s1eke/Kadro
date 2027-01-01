import { effect, type JSX, List, type ListRef, View, type ViewRef } from "nsh";
import { useArrival } from "../nav";
import { FOUND } from "./field";
import { scrolls } from "./page";
import { ROW_INSET } from "./row";
import { walkBy } from "./table";

/** A long list of rows. The arrow keys, Home and End walk through it. */
export function Rows<T>(props: {
  each: readonly T[];
  keyOf: (item: T) => string;
  /** Rows the keyboard passes over (a day's heading). */
  skip?: (item: T) => boolean;
  rowHeight?: number;
  header?: JSX.Element;
  empty?: JSX.Element;
  footer?: JSX.Element;
  class?: string;
  /** `ref` goes to what takes the focus: the `Row`. */
  children: (item: () => T, index: () => number, ref: (view: ViewRef) => void) => JSX.Element;
}) {
  let list: ListRef | undefined;
  const cells = new Map<number, ViewRef>();
  let focused = -1;
  let wanted = -1;

  const go = (from: number, step: 1 | -1) => {
    let index = from;
    while (props.each[index] !== undefined && props.skip?.(props.each[index]!)) index += step;
    if (props.each[index] === undefined) return;
    const cell = cells.get(index);
    if (cell) cell.focus();
    else wanted = index;
    const down = step > 0;
    if (!cell) list?.scrollToIndex({ index, viewPosition: down ? 1 : 0 });
  };

  const comes = useArrival();
  effect(() => {
    if (props.each.length > 0 && comes()) go(0, 1);
  });

  return (
    <View
      class={`flex-1 ${props.class ?? ""}`}
      {...walkBy(["ArrowUp", "ArrowDown", "Home", "End"], (key) => {
        if (focused < 0) return;
        if (key === "ArrowDown") go(focused + 1, 1);
        else if (key === "ArrowUp") go(focused - 1, -1);
        else if (key === "Home") go(0, 1);
        else if (key === "End") go(props.each.length - 1, -1);
      })}
    >
      <List
        {...FOUND}
        {...scrolls()}
        ref={(node) => (list = node)}
        class="flex-1"
        contentClass={`${ROW_INSET} pb-6`}
        each={props.each}
        keyExtractor={(item) => props.keyOf(item)}
        estimatedItemSize={props.rowHeight ?? 40}
        header={props.header}
        footer={props.footer}
        empty={props.empty}
      >
        {(item, index) => {
          let view: ViewRef | undefined;
          let shown = -1;
          const settle = () => {
            if (!view) return;
            if (cells.get(shown) === view) cells.delete(shown);
            shown = index();
            cells.set(shown, view);
            if (shown === wanted) {
              wanted = -1;
              view.focus();
            }
          };
          effect(() => {
            index();
            settle();
          });
          return (
            <View
              onFocusIn={() => (focused = index())}
              onFocusOut={() => {
                if (focused === index()) focused = -1;
              }}
            >
              {props.children(item, index, (node) => {
                view = node;
                settle();
              })}
            </View>
          );
        }}
      </List>
    </View>
  );
}
