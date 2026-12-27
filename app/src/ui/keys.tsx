import { keymap, Text } from "nsh";

/** A shortcut, spelled as this system spells it. */
export function Keys(props: { keys: string; class?: string }) {
  return (
    <Text class={`font-mono text-code text-muted-foreground ${props.class ?? ""}`}>
      {keymap.label(props.keys)}
    </Text>
  );
}
