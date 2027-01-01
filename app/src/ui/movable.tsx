import { type JSX, signal, View } from "nsh";
import { makeWay } from "./menu";
import { rearrange } from "./motion";

/** A row that is pulled: which list it is of, and where it was in it. */
interface Pulled {
  of: string;
  from: number;
}

/** A row that can be pulled to another place in its list. A line shows where that would be. */
export function Movable(props: {
  /** The list. */
  of: string;
  index: number;
  /** Puts the row that is at `from` at the place `to`. */
  onMove: (from: number, to: number) => void;
  children: JSX.Element;
}) {
  const over = signal<"before" | "after" | null>(null);
  const side = (at: { y: number; height: number }) => (at.y < at.height / 2 ? "before" : "after");
  return (
    <View
      class="data-dragging:opacity-40"
      dragValue={{ of: props.of, from: props.index } satisfies Pulled}
      canDrop={(value) => (value as Partial<Pulled> | null)?.of === props.of}
      onDragOver={(at) => {
        makeWay();
        over.set(side(at));
      }}
      onDragLeave={() => over.set(null)}
      onDrop={(at) => {
        over.set(null);
        const { from } = at.value as Pulled;
        const before = side(at) === "before" ? props.index : props.index + 1;
        rearrange();
        props.onMove(from, from < before ? before - 1 : before);
      }}
    >
      {props.children}
      <If when={over()}>
        {(side) => (
          <View
            class={`pointer-events-none absolute inset-x-4 h-0.5 rounded-full bg-primary ${side() === "before" ? "-top-px" : "-bottom-px"}`}
          />
        )}
      </If>
    </View>
  );
}
