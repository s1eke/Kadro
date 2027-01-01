import { type JSX, platform, Text, View } from "nsh";
import { NavPage, TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { layout, nav, touch, useCovered } from "../nav";
import { Button } from "./button";

/** What scrolls out of sight, under the title of a page or in a dialog, fades over so many points. */
export const FADED = 14;

/** Android's header keeps clear of a cut-out at the window's side, also when the sidebar is what lies there. */
const own = () => platform.os === "android" && layout() !== "narrow";

/**
 * A page of the shell. On desktops its title stands in the window's title
 * bar; phones show the system's header, with the system's way back.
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
  const Bar = () => (
    <View class="h-full min-w-0 flex-1 flex-row items-center gap-2 px-(--page) max-sm:px-4">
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
        <If when={props.way} else={<Title>{props.title}</Title>}>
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
      header={
        <TitleBar class="h-13 bg-background">
          <Bar />
        </TitleBar>
      }
    >
      <If when={own()}>
        <View class="h-14">
          <Bar />
        </View>
      </If>
      {/* NSH hides covered pages from Android's screen readers, but only until the player over all of them closes. */}
      <View class="min-h-0 flex-1" accessibilityElementsHidden={covered()}>
        {props.children}
      </View>
    </NavPage>
  );
}

function Title(props: { children: string }) {
  return (
    <Text role="header" accessibilityLevel={1} class="line-clamp-1 text-title font-bold tracking-tight text-foreground">
      {props.children}
    </Text>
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
