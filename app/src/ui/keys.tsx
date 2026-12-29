import { keymap, Text } from "nsh";

/** A shortcut, spelled as this system spells it. GTK cuts off the top of a
 * bracket when this typeface is any smaller. */
export function Keys(props: { keys: string; class?: string }) {
  return (
    <Text class={`font-mono text-label text-muted-foreground ${props.class ?? ""}`}>
      {keymap.label(props.keys)}
    </Text>
  );
}
