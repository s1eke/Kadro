import { safeArea, Text, View } from "nsh";
import { t, type TranslationKey } from "nsh/i18n";
import { openTab, tab, type Tab } from "../nav";
import { Icon, type IconName } from "../ui/icon";

const TABS: { tab: Tab; icon: IconName; text: TranslationKey }[] = [
  { tab: "library", icon: "clapperboard", text: "nav.library" },
  { tab: "files", icon: "folder", text: "nav.files" },
  { tab: "playlists", icon: "list-video", text: "nav.playlists" },
  { tab: "settings", icon: "settings", text: "nav.settings" },
];

/** The way through the app on a narrow screen. */
export function Tabs() {
  return (
    <View
      role="tablist"
      class="flex-row border-t border-sidebar-border bg-sidebar"
      style={{ paddingBottom: safeArea().bottom }}
    >
      <Each of={TABS}>
        {(one) => (
          <View
            role="tab"
            accessibilityLabel={t(one().text)}
            accessibilityState={{ selected: tab() === one().tab }}
            class="group h-14 flex-1 items-center justify-center gap-0.5 transition-colors duration-75 active:bg-press"
            onPress={() => openTab(one().tab)}
          >
            <Icon name={one().icon} class="size-[22px] tint-muted-foreground group-selected:tint-foreground" />
            <Text class="text-tab text-muted-foreground group-selected:font-semibold group-selected:text-foreground">
              {t(one().text)}
            </Text>
          </View>
        )}
      </Each>
    </View>
  );
}
