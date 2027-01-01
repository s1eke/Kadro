import { type JSX, platform, safeAreaInsets, Text, View } from "nsh";
import { NavPage, TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { layout, nav, shellArea, sideWidth, touch, useCovered, useDeep } from "../nav";
import { Button } from "./button";
import { Light } from "./light";
import { FADE } from "./motion";

/** What scrolls out of sight, under the title of a page or in a dialog, fades over so many points. */
export const FADED = 14;

/** Android's header keeps clear of a cut-out at the window's side, also when the sidebar is what lies there. */
const aside = () => platform.os === "android" && layout() !== "narrow";

/** How high the system's header is. A page is told so only a moment after it shows, at which its content would jump. */
const HEADER = platform.os === "ios" ? 44 : 56;

/**
 * What a page stands on. It is no part of the page's own style: as soon as that changes, as with another look for the
 * app, NSH 0.11.1 shows a covered page again on Android. Its stack would then get the system's back, and not the player.
 */
export const Ground = () => <View class="absolute inset-0 bg-background" />;

/**
 * A page of the shell, with its title and the light that its picture throws behind all of it. On desktops the title
 * stands in the window's title bar. On phones the first page of a tab has a large one, and those further in have the
 * system's header, with the system's way back.
 */
export function Page(props: {
  title: string;
  /** The page shows its name itself for now, large. The bar does so once that is out of sight. */
  named?: boolean;
  /** In place of the title: the way here. */
  way?: () => JSX.Element;
  /** Buttons at the end of the title's row. */
  actions?: () => JSX.Element;
  testID?: string;
  children: JSX.Element;
}) {
  const deep = useDeep();
  const covered = useCovered();
  const own = () => !touch || !deep || aside();
  const large = () => touch && !deep && layout() === "narrow";
  const Bar = () => (
    <View class={`h-full min-w-0 flex-1 flex-row items-center gap-2 ${INSET}`}>
      <If when={deep}>
        <Button
          kind="ghost"
          icon="arrow-left"
          label={t("action.back")}
          keys="alt+left"
          class="-ml-2"
          onPress={() => nav.pop()}
        />
      </If>
      <View class="min-w-0 flex-1">
        <If when={props.way} else={<Title large={large()} unseen={props.named}>{props.title}</Title>}>
          {(way) => way()()}
        </If>
      </View>
      <View class="flex-row items-center gap-1.5">{props.actions?.()}</View>
    </View>
  );
  return (
    <NavPage
      testID={props.testID}
      title={props.named && !own() ? "" : props.title}
      class="flex-1"
      headerVisible={!own()}
      headerTransparent
      headerClass="text-foreground tint-foreground"
      headerRight={props.actions && <View class="flex-row items-center gap-1">{props.actions()}</View>}
    >
      <Ground />
      <Light left={sideWidth()} top={shellArea().top} />
      <If when={own()}>
        <If when={touch} else={<TitleBar class="h-13"><Bar /></TitleBar>}>
          <View class={large() ? "h-16" : "h-14"}>
            <Bar />
          </View>
        </If>
      </If>
      <Body under={!own()} hidden={covered()}>
        {props.children}
      </Body>
    </NavPage>
  );
}

/** What there is on a page. The system's header lies over the page, and so is in the same light: this begins below it. */
function Body(props: { under: boolean; hidden: boolean; children: JSX.Element }) {
  const insets = safeAreaInsets();
  return (
    // NSH hides covered pages from Android's screen readers, but only until the player over all of them closes.
    <View
      class="min-h-0 flex-1"
      style={{ paddingTop: props.under ? Math.max(HEADER, insets().top) : 0 }}
      accessibilityElementsHidden={props.hidden}
    >
      {props.children}
    </View>
  );
}

function Title(props: { large: boolean; unseen?: boolean; children: string }) {
  return (
    <Text
      role="header"
      accessibilityLevel={1}
      class={`line-clamp-1 font-bold tracking-tight text-foreground ${FADE} ${props.unseen ? "opacity-0" : ""} ${props.large ? "text-display" : "text-title"}`}
    >
      {props.children}
    </Text>
  );
}

/** The bar with the tabs floats over the pages: how high it is, and how far above the lower edge. */
export const BAR = { height: 62, above: 12 };

/** How much of a page's lower edge that bar covers, and what the system keeps there for itself. */
export const underBar = () => shellArea().bottom + (layout() === "narrow" ? BAR.height + BAR.above : 0);

/**
 * For the one view of a page that scrolls. What goes out of sight fades under the title. At the other end it passes
 * beneath the bar, and the last of it, or what the keyboard is at, can be had clear of that.
 */
export const scrolls = () => ({
  fadingEdgeLength: { start: FADED },
  contentInset: { bottom: underBar() },
  scrollbarInset: { bottom: underBar() },
});

/** For what stands in the middle of a page where nothing scrolls: clear of the bar. */
export function Middle(props: { children: JSX.Element }) {
  return (
    <View class="flex-1" style={{ paddingBottom: underBar() }}>
      {props.children}
    </View>
  );
}

/** The distance from the content to the page's edge, as classes and as a number. */
export const INSET = "px-(--page) max-sm:px-4";
export const inset = () => (touch || layout() === "narrow" ? 16 : 28);

/** A part of a page, named. */
export function Heading(props: { children: string; aside?: JSX.Element; class?: string }) {
  return (
    <View class={`min-h-(--control) flex-row items-center gap-2 ${INSET} ${props.class ?? ""}`}>
      <Text
        role="header"
        accessibilityLevel={2}
        class="min-w-0 flex-1 text-heading font-semibold text-foreground"
      >
        {props.children}
      </Text>
      {props.aside}
    </View>
  );
}
