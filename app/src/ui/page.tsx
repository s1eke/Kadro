import {
  type AnimatedValue,
  createAnimatedValue,
  type JSX,
  platform,
  safeAreaInsets,
  Scroll,
  type ScrollProps,
  signal,
  Text,
  untracked,
  View,
  type ViewRef,
} from "nsh";
import { NavPage, TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { layout, nav, shellArea, sideWidth, touch, useCovered, useDeep } from "../nav";
import { Button } from "./button";
import { isLit, Light } from "./light";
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

/** What the view that scrolls is given in `Scrolls`. */
const scrolling = (scrollValue: AnimatedValue | undefined) => ({
  class: "flex-1",
  scrollValue,
  fadingEdgeLength: platform.os === "linux" ? 0 : { start: FADED },
  contentInset: { bottom: underBar() },
  scrollbarInset: { bottom: underBar() },
});

/**
 * Around the one view of a page that scrolls. What goes out of sight fades under the title. At the other end it passes
 * beneath the bar, and the last of it, or what the keyboard is at, can be had clear of that.
 */
export function Scrolls(props: {
  /** How far it is scrolled, for who wants to know. */
  scrolled?: AnimatedValue;
  /** `by` goes to the view that scrolls. */
  children: (by: () => ReturnType<typeof scrolling>) => JSX.Element;
}) {
  const given = untracked(() => props.scrolled);
  if (platform.os !== "linux") return props.children(() => scrolling(given));
  const scrolled = given ?? createAnimatedValue(0);
  const at = signal({ x: 0, y: 0 });
  let view: ViewRef | undefined;
  return (
    <View
      ref={(node) => (view = node)}
      class="min-h-0 flex-1"
      onLayout={() => void view?.measure().then((found) => found && at.set(found.pagePosition))}
    >
      {untracked(() => props.children(() => scrolling(scrolled)))}
      <Edge scrolled={scrolled} left={at().x} top={at().y} />
    </View>
  );
}

/**
 * The page once more, over the upper edge of what scrolls: from point to point it lets through more of that. For
 * `fadingEdgeLength`, NSH 0.11.1 draws all of the list aside on Linux, in every frame: that took as long as the rest.
 * What has a mask is drawn aside too, so there is one only where the page is not of one colour.
 */
function Edge(props: { scrolled: AnimatedValue; left: number; top: number }) {
  return (
    <View
      class="pointer-events-none absolute inset-x-0 top-0 overflow-hidden"
      style={{
        height: FADED,
        opacity: props.scrolled.interpolate({ inputRange: [0, FADED], outputRange: [0, 1] }),
      }}
    >
      <If when={isLit()} else={<View class="absolute inset-0 bg-gradient-to-b from-background to-background/0" />}>
        <View class="absolute inset-0" style={{ maskImage: "linear-gradient(black, transparent)" }}>
          <Ground />
          <Light left={props.left} top={props.top} />
        </View>
      </If>
    </View>
  );
}

/** A page that scrolls as a whole. */
export const PageScroll = (props: ScrollProps) => (
  <Scrolls scrolled={props.scrollValue}>
    {(by) => (
      <Scroll {...props} {...by()}>
        {props.children}
      </Scroll>
    )}
  </Scrolls>
);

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
