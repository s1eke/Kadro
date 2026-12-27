import { platform, setTheme } from "nsh";
import theme from "../../theme.json";

/** Phones and tablets show the same app larger: other sizes, not other components (DESIGN.md, 尺寸). */
const TOUCH = {
  "radius-control": "10px",
  "radius-panel": "16px",
  "text-title": "28px",
  "text-title--line-height": "34px",
  "text-heading": "17px",
  "text-heading--line-height": "22px",
  "text-body": "16px",
  "text-body--line-height": "22px",
  "text-label": "13px",
  "text-label--line-height": "18px",
  "text-code": "12px",
  "control": platform.os === "android" ? "48px" : "44px",
  "control-sm": "36px",
  "row": "56px",
  "icon": "22px",
  "page": "16px",
};

export function useTouchSizes() {
  if (platform.desktop) return;
  setTheme({ cssVars: { ...theme.cssVars, theme: { ...theme.cssVars.theme, ...TOUCH } } });
}
