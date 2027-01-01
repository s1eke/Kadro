// What belongs together, on a card: its title stands outside, and a thin line between its rows (DESIGN.md, 设置).
import { type JSX, Text, View } from "nsh";
import { Line } from "./control";
import { TINT } from "./motion";

/** The card itself. Its edge keeps it whole where a row under the pointer is as grey as the page. */
export const CARD = "overflow-hidden rounded-panel border border-line bg-card";

export function Group(props: { title: string; aside?: JSX.Element; children: JSX.Element }) {
  return (
    <View class="gap-2">
      <View class="min-h-(--control) flex-row items-center gap-2">
        <Text role="header" accessibilityLevel={2} class="min-w-0 flex-1 text-heading font-semibold text-foreground">
          {props.title}
        </Text>
        {props.aside}
      </View>
      <View class={CARD}>{props.children}</View>
    </View>
  );
}

/** For each row of a card: as wide as the card, with a line to the row above. */
export const ROW_ON_CARD = "border-t border-line px-4 first:border-t-0";

/** A `Line` on a card. One that can be pressed shows so all the way from edge to edge. */
export function CardLine(props: Parameters<typeof Line>[0]) {
  return (
    <Line
      wraps
      {...props}
      class={`${ROW_ON_CARD} min-h-[calc(var(--row)+4px)] py-2.5 ${
        props.onPress ? `hover:bg-hover active:bg-press ${TINT}` : ""
      } ${props.class ?? ""}`}
    />
  );
}
