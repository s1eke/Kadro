import type { Place } from "kadro-native";
import { type JSX, platform, safeArea, Scroll, Text, View, type ViewRef, windowSize } from "nsh";
import { TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { layout, nav, open, type Route, touch } from "../nav";
import { startPlaylist } from "../store/actions";
import { addressAsk, serverAsk } from "../store/asks";
import { allFiles, folders, playlists, samePlace, servers, topOf } from "../store/library";
import { addFolder, lookIntoFolders, openFiles } from "../store/open";
import { iconOf, nameOf } from "../store/places";
import { labelOf } from "../store/format";
import { listEntries } from "../store/playlists";
import { foldersOn, isKept, keepEntry, placeOf, serverEntries } from "../store/sources";
import { Button, RING, Tip, Trigger } from "../ui/button";
import { Icon, type IconName } from "../ui/icon";
import { ContextMenu, type Entry, Menu } from "../ui/menu";
import { Mark } from "./Mark";

/** The way through the app at a window's side: with names, or icons alone. */
export function Sidebar() {
  const rail = () => layout() === "rail";
  // A phone on its side has no height to spare for the mark.
  const low = () => touch && windowSize().height < 480;
  const at = () => nav.routes()[0]!;
  const inFolder = (place: Place) => {
    const route = at();
    return route.name === "folder" && samePlace(route.place, place);
  };
  /** On the server, and in none of its folders that are listed by themselves. */
  const onServer = (id: number) => {
    const route = at();
    return route.name === "folder" && route.place.source === id && !isKept(route.place);
  };
  const inList = (id: number) => {
    const route = at();
    return route.name === "playlist" && route.id === id;
  };
  return (
    <View
      role="navigation"
      class="border-r border-sidebar-border bg-sidebar"
      style={{ paddingTop: safeArea().top, paddingBottom: safeArea().bottom, paddingLeft: safeArea().left }}
    >
      <View class={`flex-1 ${rail() ? (touch ? "w-16" : "w-14") : touch ? "w-64" : "w-[216px]"}`}>
        <If when={!low()}>
          <TitleBar class={`h-13 items-center ${rail() ? "justify-center" : ""}`}>
            <View class={`flex-row items-center gap-2.5 ${rail() ? "" : "px-4"}`}>
              <Mark class="size-6" />
              <If when={!rail()}>
                <Text class="text-heading font-semibold text-sidebar-foreground">Kadro</Text>
              </If>
            </View>
          </TitleBar>
        </If>

        <View class={`px-2 pb-3 ${low() ? "pt-3" : ""}`}>
          <Menu
            trigger={
              <Trigger
                kind="primary"
                icon="plus"
                text={rail() ? undefined : t("action.open")}
                label={t("action.open")}
                class={rail() ? "w-full" : ""}
              />
            }
            entries={() => [
              platform.os !== "ios" && {
                label: t("menu.asks", { label: t("open.file") }),
                icon: "film",
                keys: "mod+o",
                run: () => void openFiles(),
              },
              !touch && {
                label: t("menu.asks", { label: t("open.folder") }),
                icon: "folder-plus",
                keys: "mod+shift+o",
                run: () => void addFolder(),
              },
              {
                label: t("menu.asks", { label: t("open.address") }),
                icon: "link",
                keys: "mod+u",
                run: () => addressAsk.set({}),
              },
              // With names, these are beside the title of what they add to.
              rail() && "-",
              rail() && {
                label: t("menu.asks", { label: t("server.add") }),
                icon: "server",
                run: () => serverAsk.set({}),
              },
              rail() && { label: t("playlist.newMenu"), icon: "list-plus", run: () => void startPlaylist() },
            ]}
          />
        </View>

        <Scroll class="flex-1" contentClass="gap-4 px-2 pb-4">
          <View>
            <Way to={{ name: "library" }} icon="clapperboard" text={t("nav.library")} current={at().name === "library"} />
            <Way to={{ name: "history" }} icon="history" text={t("nav.history")} current={at().name === "history"} />
          </View>

          <Group
            title={t("nav.device")}
            add={t("open.folder")}
            onAdd={touch ? undefined : () => void addFolder()}
            empty={!touch && folders().length === 0}
          >
            <If when={platform.os === "android"}>
              <Way
                to={{ name: "device" }}
                icon="smartphone"
                text={t("nav.deviceVideos")}
                current={at().name === "device"}
              />
            </If>
            <Each of={folders()} key={(folder) => folder.place.path}>
              {(folder) => (
                <Way
                  to={{ name: "folder", place: folder().place, title: nameOf(folder()) }}
                  icon={iconOf(folder())}
                  text={nameOf(folder())}
                  current={inFolder(folder().place)}
                  entries={() => [keepEntry(folder().place, nameOf(folder()))]}
                />
              )}
            </Each>
            <If when={allFiles() === false}>
              <Way icon="folder" text={t("open.folders")} current={false} onPress={() => void lookIntoFolders()} />
            </If>
          </Group>

          <Group
            title={t("nav.cloud")}
            add={t("server.add")}
            onAdd={() => serverAsk.set({})}
            empty={servers().length === 0}
          >
            <Each of={servers()} key={(server) => server.id}>
              {(server) => (
                <>
                  <Way
                    to={{ name: "folder", place: topOf(server()), title: server().name }}
                    icon="server"
                    text={server().name}
                    current={onServer(server().id)}
                    entries={() => serverEntries(server())}
                  />
                  <Each of={foldersOn(server())} key={(folder) => folder.path}>
                    {(folder) => (
                      <Way
                        inner
                        to={{ name: "folder", place: placeOf(folder()), title: folder().name }}
                        icon="folder"
                        text={folder().name}
                        label={labelOf(folder().name, server().name)}
                        current={inFolder(placeOf(folder()))}
                        entries={() => [keepEntry(placeOf(folder()), folder().name)]}
                      />
                    )}
                  </Each>
                </>
              )}
            </Each>
          </Group>

          <Group
            title={t("nav.playlists")}
            add={t("playlist.newMenu")}
            onAdd={() => void startPlaylist()}
            empty={playlists().length === 0}
          >
            <Each of={playlists()} key={(list) => list.id}>
              {(list) => (
                <Way
                  to={{ name: "playlist", id: list().id }}
                  icon="list-video"
                  text={list().name}
                  current={inList(list().id)}
                  entries={() => listEntries(list())}
                />
              )}
            </Each>
          </Group>
        </Scroll>

        <View class={`px-2 pb-2 ${rail() ? "border-t border-sidebar-border pt-2" : ""}`}>
          <Way to={{ name: "settings" }} icon="settings" text={t("nav.settings")} current={at().name === "settings"} />
        </View>
      </View>
    </View>
  );
}

function Group(props: {
  title: string;
  add: string;
  onAdd?: () => void;
  /** Without names there is nothing to see of it then. */
  empty?: boolean;
  children: JSX.Element;
}) {
  return (
    <If
      when={layout() === "wide"}
      else={
        <If when={!props.empty}>
          <View>
            <View class="mx-3 mb-2 h-px bg-sidebar-border" />
            {props.children}
          </View>
        </If>
      }
    >
      <View class="group">
        <View class="h-7 flex-row items-center pl-2.5">
          <Text class="flex-1 text-label font-medium text-muted-foreground">{props.title}</Text>
          <If when={props.onAdd}>
            <Button kind="ghost" size="sm" icon="plus" label={props.add} onPress={() => props.onAdd?.()} />
          </If>
        </View>
        {props.children}
      </View>
    </If>
  );
}

function Way(props: {
  to?: Route;
  icon: IconName;
  text: string;
  /** What icons alone are called, and what screen readers say, when the text is not enough. */
  label?: string;
  /** It belongs to the one above it. */
  inner?: boolean;
  current: boolean;
  entries?: () => Entry[];
  /** For one that leads to no page. */
  onPress?: () => void;
}) {
  const rail = () => layout() === "rail";
  let way: ViewRef | undefined;
  return (
    <ContextMenu entries={() => props.entries?.() ?? []} disabled={!props.entries} of={() => way}>
      <View
        ref={(view) => (way = view)}
        role="link"
        accessibilityLabel={props.label ?? props.text}
        accessibilityState={{ selected: props.current }}
        tooltip={rail() ? <Tip text={props.label ?? props.text} placement="right" /> : undefined}
        class={`group h-(--control) flex-row items-center gap-2.5 rounded-control transition-colors duration-75 hover:bg-hover active:bg-press selected:bg-accent ${RING} ${rail() ? "justify-center" : props.inner ? "pl-6 pr-2.5" : "px-2.5"}`}
        onPress={() => (props.to ? open(props.to) : props.onPress?.())}
      >
        <Icon name={props.icon} class="tint-muted-foreground group-selected:tint-foreground" />
        <If when={!rail()}>
          <Text class="line-clamp-1 flex-1 text-body text-sidebar-foreground group-selected:font-medium">
            {props.text}
          </Text>
        </If>
      </View>
    </ContextMenu>
  );
}

