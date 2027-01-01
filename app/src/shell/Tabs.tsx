import { platform, safeArea, Text, View } from "nsh";
import { t, type TranslationKey } from "nsh/i18n";
import { openTab, tab, type Tab } from "../nav";
import { Icon, type IconName } from "../ui/icon";
import { TINT } from "../ui/motion";
import { BAR, underBar } from "../ui/page";
import { Seat } from "../ui/seat";

const TABS: { tab: Tab; icon: IconName; text: TranslationKey }[] = [
  { tab: "library", icon: "clapperboard", text: "nav.library" },
  { tab: "files", icon: "folder", text: "nav.files" },
  { tab: "playlists", icon: "list-video", text: "nav.playlists" },
  { tab: "settings", icon: "settings", text: "nav.settings" },
];

/** What passes beneath it is seen through it, where the system can blur that. */
const GROUND = platform.os === "linux" ? "bg-popover" : "bg-popover/80 backdrop-blur-xl";

/** The way through the app on a narrow screen: a bar that floats over the page, which fades towards the lower edge. */
export function Tabs() {
  return (
    <>
      <View
        class="pointer-events-none absolute inset-x-0 bottom-0 bg-linear-to-t from-background/94 via-background/70 via-45% to-background/0"
        style={{ height: underBar() + 56 }}
      />
      <View
        class="pointer-events-box-none absolute inset-x-5 items-center"
        style={{ bottom: safeArea().bottom + BAR.above }}
      >
        <View
          role="tablist"
          class={`w-full max-w-[440px] flex-row rounded-full border border-border p-[5px] shadow-[0_10px_30px_var(--umbra)] ${GROUND}`}
          style={{ height: BAR.height }}
        >
          <Each of={TABS}>
            {(one) => {
              const on = () => tab() === one().tab;
              return (
                <View
                  role="tab"
                  accessibilityLabel={t(one().text)}
                  accessibilityState={{ selected: on() }}
                  class={`group flex-1 items-center justify-center gap-0.5 rounded-full outline-none hover:bg-hover active:bg-press focus-visible:outline-2 focus-visible:outline-ring ${TINT}`}
                  onPress={() => openTab(one().tab)}
                >
                  <If when={on()}>
                    <Seat of="tab" class="rounded-full bg-accent" />
                  </If>
                  <Icon name={one().icon} class="size-[22px] tint-muted-foreground group-selected:tint-foreground" />
                  <Text class="line-clamp-1 text-tab text-muted-foreground group-selected:font-semibold group-selected:text-foreground">
                    {t(one().text)}
                  </Text>
                </View>
              );
            }}
          </Each>
        </View>
      </View>
    </>
  );
}
