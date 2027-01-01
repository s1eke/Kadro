import { type JSX, platform, safeArea, Text, View } from "nsh";
import { NavPage, TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { layout, nav, sideWidth, touch, useCovered } from "../nav";
import { Button } from "./button";
import { Light } from "./light";

/** What scrolls out of sight, under the title of a page or in a dialog, fades over so many points. */
export const FADED = 14;

/** Android's header keeps clear of a cut-out at the window's side, also when the sidebar is what lies there. */
const aside = () => platform.os === "android" && layout() !== "narrow";

/**
 * A page of the shell, with its title and the light that its picture throws behind all of it. On desktops the title
 * stands in the window's title bar. On phones the first page of a tab has a large one, and those further in have the
 * system's header, with the system's way back.
 */
export function Page(props: {
  title: string;
  /** In place of the title: the way here. */
  way?: () => JSX.Element;
  /** Buttons at the end of the title's row. */
  actions?: () => JSX.Element;
  testID?: string;
  children: JSX.Element;
}) {
  const deep = nav.routes().length > 1;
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
        <If when={props.way} else={<Title large={large()}>{props.title}</Title>}>
          {(way) => way()()}
        </If>
      </View>
      <View class="flex-row items-center gap-1.5">{props.actions?.()}</View>
    </View>
  );
  return (
    <NavPage
      testID={props.testID}
      title={props.title}
      class="flex-1 bg-background"
      headerVisible={!own()}
      headerClass="bg-background text-foreground tint-foreground"
      headerRight={props.actions && <View class="flex-row items-center gap-1">{props.actions()}</View>}
    >
      <Light left={sideWidth()} top={safeArea().top} />
      <If when={own()}>
        <If when={touch} else={<TitleBar class="h-13"><Bar /></TitleBar>}>
          <View class={large() ? "h-16" : "h-14"}>
            <Bar />
          </View>
        </If>
      </If>
      {/* NSH hides covered pages from Android's screen readers, but only until the player over all of them closes. */}
      <View class="min-h-0 flex-1" accessibilityElementsHidden={covered()}>
        {props.children}
      </View>
    </NavPage>
  );
}

function Title(props: { large: boolean; children: string }) {
  return (
    <Text
      role="header"
      accessibilityLevel={1}
      class={`line-clamp-1 font-bold tracking-tight text-foreground ${props.large ? "text-display" : "text-title"}`}
    >
      {props.children}
    </Text>
  );
}

/** The bar with the tabs floats over the pages: how high it is, and how far above the lower edge. */
export const BAR = { height: 62, above: 12 };

/** How much of a page's lower edge that bar covers, and what the system keeps there for itself. */
export const underBar = () => safeArea().bottom + (layout() === "narrow" ? BAR.height + BAR.above : 0);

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
