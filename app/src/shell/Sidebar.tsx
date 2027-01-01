import type { Place } from "kadro-native";
import { type JSX, platform, Scroll, Text, View, type ViewRef, windowSize } from "nsh";
import { TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { layout, nav, open, type Route, shellArea, sideWidth, touch } from "../nav";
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
import { TINT } from "../ui/motion";
import { FADED } from "../ui/page";
import { Seat } from "../ui/seat";
import { Mark } from "./Mark";

/** The page that the way the user is on began with. */
const at = () => nav.routes()[0]!;

/** The way through the app at a window's side: with names, or icons alone. The light of the page shines through it. */
export function Sidebar() {
  const rail = () => layout() === "rail";
  // A phone on its side has no height to spare for the mark.
  const low = () => touch && windowSize().height < 480;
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
      style={{
        width: sideWidth(),
        paddingTop: shellArea().top,
        paddingBottom: shellArea().bottom,
        paddingLeft: shellArea().left,
      }}
    >
      <If when={!low()}>
        <TitleBar class="h-13">
          <View class={`h-full flex-1 flex-row items-center ${rail() ? "justify-center" : "px-6"}`}>
            <If when={rail()} else={<Text class="text-heading font-bold tracking-tight text-foreground">Kadro</Text>}>
              <Mark class="size-7" />
            </If>
          </View>
        </TitleBar>
      </If>

      <View class={`px-3 pb-3 ${low() ? "pt-3" : "pt-1"}`}>
        <Menu
          class={rail() ? "items-center" : "self-start"}
          trigger={<Trigger icon="plus" text={rail() ? undefined : t("action.open")} label={t("action.open")} />}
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

      <Scroll class="flex-1" contentClass="px-3 pb-3" fadingEdgeLength={FADED}>
        <Way to={{ name: "library" }} icon="clapperboard" text={t("nav.library")} current={at().name === "library"} />
        <Way to={{ name: "history" }} icon="history" text={t("nav.history")} current={at().name === "history"} />

        <Group
          to={{ name: "files" }}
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
          to={{ name: "files" }}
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
          to={{ name: "playlists" }}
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

      <View class="px-3 pb-3 pt-1">
        <Way to={{ name: "settings" }} icon="settings" text={t("nav.settings")} current={at().name === "settings"} />
      </View>
    </View>
  );
}

function Group(props: {
  /** The page that shows all of it with more room. Its title leads there. */
  to: Route;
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
          <View class="pt-4">{props.children}</View>
        </If>
      }
    >
      <View class="pt-3">
        <View class={`flex-row items-center ${touch ? "h-(--control)" : "h-(--control-sm)"}`}>
          <View
            role="link"
            accessibilityLabel={props.title}
            accessibilityState={{ selected: at().name === props.to.name }}
            class={`group h-full flex-1 justify-center rounded-control pl-3 ${RING}`}
            onPress={() => open(props.to)}
          >
            <Text
              class={`line-clamp-1 text-label font-medium text-muted-foreground group-hover:text-foreground group-selected:text-foreground ${TINT}`}
            >
              {props.title}
            </Text>
          </View>
          <If when={props.onAdd}>
            <Button kind="quiet" size="sm" icon="plus" label={props.add} onPress={() => props.onAdd?.()} />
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
        class={`group ${HEIGHT} flex-row items-center gap-3 rounded-control hover:bg-hover active:bg-press ${TINT} ${RING} ${rail() ? "justify-center" : props.inner ? "pl-8 pr-3" : "px-3"}`}
        onPress={() => (props.to ? open(props.to) : props.onPress?.())}
      >
        <If when={props.current}>
          <Seat of="way" class="rounded-control bg-accent" />
        </If>
        <Icon name={props.icon} class="tint-muted-foreground group-selected:tint-foreground" />
        <If when={!rail()}>
          <Text class="line-clamp-1 flex-1 text-body text-foreground group-selected:font-semibold">{props.text}</Text>
        </If>
      </View>
    </ContextMenu>
  );
}

const HEIGHT = touch ? "h-(--control)" : "h-9";
