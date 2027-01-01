import { type JSX, Text, View, type ViewRef } from "nsh";
import { keyboardOn } from "../nav";
import { labelOf } from "../store/format";
import { RING } from "./button";
import { Icon, type IconName } from "./icon";
import { ContextMenu, type Entry } from "./menu";
import { TINT } from "./motion";
import { bare, Seen, Shade, Still } from "./picture";
import { isSecond } from "./pointer";

/** How far a row's wash reaches past the page's content line. */
export const ROW_INSET = "px-[calc(var(--page)-10px)] max-sm:px-1.5";

/**
 * A row of a list. Lanes, from the start: a mark or a picture, the name with
 * a note under it, columns, what can be done.
 */
export function Row(props: {
  title: string;
  note?: string;
  icon?: IconName;
  /** Replaces the icon. */
  lead?: JSX.Element;
  /** Fixed columns after the name. */
  children?: JSX.Element;
  entries?: () => Entry[];
  /** It is the one shown, or playing. */
  current?: boolean;
  /** For screen readers, when the title is not enough. */
  label?: string;
  class?: string;
  testID?: string;
  ref?: (view: ViewRef) => void;
  onPress?: () => void;
}) {
  let row: ViewRef | undefined;
  return (
    <ContextMenu entries={() => props.entries?.() ?? []} disabled={!props.entries} of={() => row}>
      <View
        ref={(view) => {
          row = view;
          props.ref?.(view);
        }}
        role="button"
        testID={props.testID}
        accessibilityLabel={props.label ?? labelOf(props.title, props.note)}
        accessibilityState={{ selected: props.current }}
        onFocus={() => keyboardOn(row)}
        onPress={(event) => {
          if (isSecond(event)) return;
          keyboardOn(row);
          props.onPress?.();
        }}
        class={`group min-h-(--row) flex-row items-center gap-3 rounded-control px-2.5 hover:bg-hover active:bg-press selected:bg-accent ${TINT} ${RING} ${props.class ?? ""}`}
      >
        <If when={props.icon && !props.lead}>
          <Icon name={props.icon!} class="tint-muted-foreground group-selected:tint-foreground" />
        </If>
        {props.lead}
        <View class="min-w-0 flex-1 py-1">
          <Text class="line-clamp-1 text-body text-foreground group-selected:font-medium">{props.title}</Text>
          <If when={props.note}>
            <Text class="line-clamp-1 text-label text-muted-foreground">{props.note}</Text>
          </If>
        </View>
        {props.children}
      </View>
    </ContextMenu>
  );
}

/** A small picture for a row, with how much was seen. `class` is how wide it is. */
export function Thumb(props: {
  still: string | null | undefined;
  title: string;
  seen?: number | null;
  shared?: string;
  /** Which of the groups of pictures on its page it is in. */
  group?: string;
  class?: string;
}) {
  return (
    <View class={`shrink-0 ${props.class ?? "w-16"}`}>
      <Still
        src={props.still}
        title={props.title}
        loading={props.still === undefined}
        shared={props.shared}
        group={props.group}
        class="aspect-video rounded-thumb"
      />
      <If when={props.seen}>
        {(part) => (
          <View class={`pointer-events-none absolute inset-0 overflow-hidden rounded-thumb ${bare(props.shared, props.group)}`}>
            <Shade of="smallBar" />
            <Seen part={part()} class="absolute inset-x-1.5 bottom-1 h-[3px]" />
          </View>
        )}
      </If>
    </View>
  );
}

/** A number or a short word in a column of its own. */
export function Cell(props: { children: string; width: string; end?: boolean }) {
  return (
    <Text
      class={`line-clamp-1 shrink-0 font-mono text-code text-muted-foreground ${props.end ? "text-right" : ""} ${props.width}`}
    >
      {props.children}
    </Text>
  );
}
