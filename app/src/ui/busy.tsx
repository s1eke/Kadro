import { Canvas, createAnimatedValue, Easing, effect, reduceMotion, token } from "nsh";

/** The countdown leader's sweep, small: something is under way. */
export function Busy(props: { class?: string }) {
  const turn = createAnimatedValue(0);
  const angle = turn.interpolate({ inputRange: [0, 1], outputRange: [-Math.PI / 2, Math.PI * 1.5] });
  effect(() => {
    if (reduceMotion()) turn.set(0.3);
    else turn.keyframes([0, 1], { duration: 1000, easing: Easing.linear, iterations: "infinite" });
  });
  return (
    <Canvas
      class={`size-(--icon) shrink-0 ${props.class ?? ""}`}
      accessibilityElementsHidden
      draw={(cx, { width }) => {
        const middle = width / 2;
        const ink = token("muted-foreground");
        cx.strokeStyle = ink;
        cx.fillStyle = ink;
        cx.lineWidth = 1.25;
        cx.beginPath();
        cx.arc(middle, middle, middle - 1, 0, Math.PI * 2);
        cx.stroke();
        cx.globalAlpha = 0.55;
        cx.beginPath();
        cx.moveTo(middle, middle);
        cx.arc(middle, middle, middle - 1, -Math.PI / 2, angle);
        cx.closePath();
        cx.fill();
      }}
    />
  );
}
