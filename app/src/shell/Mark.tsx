import { Image } from "nsh";
import icon from "../../assets/app-icon/round.svg";

/** The app's icon. */
export function Mark(props: { class?: string }) {
  return <Image src={icon} fadeDuration={0} class={`size-8 ${props.class ?? ""}`} />;
}
