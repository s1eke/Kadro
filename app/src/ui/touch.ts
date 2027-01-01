import { platform, setTheme } from "nsh";
import theme from "../../theme.json";

/** Phones and tablets show the same app larger: other sizes, not other components (DESIGN.md, 尺寸). */
const TOUCH = {
  "radius-thumb": "10px",
  "radius-frame": "16px",
  "radius-control": "14px",
  "radius-panel": "24px",
  "text-display": "30px",
  "text-display--line-height": "36px",
  "text-title": "24px",
  "text-title--line-height": "30px",
  "text-heading": "19px",
  "text-heading--line-height": "24px",
  "text-body": "16px",
  "text-body--line-height": "22px",
  "text-label": "13px",
  "text-label--line-height": "18px",
  "text-code": "12px",
  "control": platform.os === "android" ? "48px" : "44px",
  "control-sm": "36px",
  "control-lg": platform.os === "android" ? "56px" : "52px",
  "control-xl": "72px",
  "row": "60px",
  "icon": "22px",
  "icon-xl": "32px",
  "page": "16px",
};

export function useTouchSizes() {
  if (platform.desktop) return;
  setTheme({ cssVars: { ...theme.cssVars, theme: { ...theme.cssVars.theme, ...TOUCH } } });
}
