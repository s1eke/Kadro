import { Canvas, token, View } from "nsh";

/** An arc that turns: something is under way. `class` may give another size, and `line` how thick it is. */
export function Busy(props: { class?: string; line?: number }) {
  return (
    <View
      accessibilityElementsHidden
      class={`size-(--icon) shrink-0 animate-spin motion-reduce:animate-none ${props.class ?? ""}`}
    >
      <Canvas
        class="absolute inset-0"
        draw={(cx, { width }) => {
          const middle = width / 2;
          const line = props.line ?? Math.max(1.75, width / 13);
          const ring = (from: number, to: number) => {
            cx.beginPath();
            cx.arc(middle, middle, middle - line / 2, from, to);
            cx.stroke();
          };
          cx.lineWidth = line;
          cx.lineCap = "round";
          cx.strokeStyle = token("foreground");
          cx.globalAlpha = 0.2;
          ring(0, Math.PI * 2);
          cx.globalAlpha = 0.9;
          ring(-Math.PI / 2, 0);
        }}
      />
    </View>
  );
}
