import { type Asking, Browser } from "kadro-native";
import { type JSX, platform, resource, Scroll, View } from "nsh";
import { AppSettings } from "nsh/mobile";
import { t } from "nsh/i18n";
import { nav } from "../nav";
import { addressAsk, serverAsk } from "../store/asks";
import { plainAddress } from "../store/address";
import { allFiles, allowed, folders, foldersKey, servers, topOf } from "../store/library";
import { lookIntoFolders, openFiles } from "../store/open";
import { iconOf, nameOf } from "../store/places";
import { foldersOn, keepEntry, placeOf, serverEntries } from "../store/sources";
import { codeOf } from "../store/words";
import { Button } from "../ui/button";
import { Heading, INSET, Middle, Page, scrolls } from "../ui/page";
import { Plate, type PlateProps } from "../ui/plate";
import { Failed, Waiting } from "../ui/state";
import { Plates } from "../ui/strip";
import { useTable } from "../ui/table";
import { DEVICE, Videos } from "./FolderPage";

const android = platform.os === "android";

/** Where videos come from: what the sidebar lists too, where there is one, and what can be added to it. */
export function FilesPage() {
  const table = useTable();
  const here = (): Place[] => [
    ...(android
      ? [{ key: "device", icon: "smartphone" as const, title: t("nav.deviceVideos"), onPress: () => nav.push({ name: "device" }) }]
      : []),
    ...folders().map((folder) => ({
      key: folder.place.path,
      icon: iconOf(folder),
      title: nameOf(folder),
      entries: () => [keepEntry(folder.place, nameOf(folder))],
      onPress: () => nav.push({ name: "folder", place: folder.place, title: nameOf(folder) }),
    })),
  ];
  /** A server, and then the folders on it that the user wants at hand. */
  const there = (): Place[] =>
    servers().flatMap((server) => [
      {
        key: `${server.id}`,
        icon: "server" as const,
        title: server.name,
        note: plainAddress(server.address),
        entries: () => serverEntries(server),
        onPress: () => nav.push({ name: "folder", place: topOf(server), title: server.name }),
      },
      ...foldersOn(server).map((folder) => ({
        key: `${server.id}${folder.path}`,
        icon: "folder" as const,
        title: folder.name,
        note: server.name,
        entries: () => [keepEntry(placeOf(folder), folder.name)],
        onPress: () => nav.push({ name: "folder", place: placeOf(folder), title: folder.name }),
      })),
    ]);
  return (
    <Page title={t("nav.files")} testID="files">
      <Scroll {...scrolls()} class="flex-1" contentClass="gap-7 pb-8 pt-2">
        <If when={here().length > 0}>
          <Group title={t("nav.device")}>
            <Plates table={table} each={here()} keyOf={(place) => place.key} plateOf={(place) => place} />
            <If when={allFiles() === false}>
              <View class={INSET}>
                <Plate
                  icon="folder"
                  title={t("open.folders")}
                  note={t("open.foldersNote")}
                  onPress={() => void lookIntoFolders()}
                />
              </View>
            </If>
            <If when={android}>
              <Actions>
                <Button leads icon="file-plus" text={t("open.choose")} onPress={() => void openFiles()} />
              </Actions>
            </If>
          </Group>
        </If>
        <Group title={t("nav.cloud")}>
          <If when={there().length > 0}>
            <Plates single table={table} each={there()} keyOf={(place) => place.key} plateOf={(place) => place} />
          </If>
          <Actions>
            <Button icon="plus" text={t("server.add")} onPress={() => serverAsk.set({})} />
            <Button icon="link" text={t("open.address")} onPress={() => addressAsk.set({})} />
          </Actions>
        </Group>
      </Scroll>
    </Page>
  );
}

interface Place extends PlateProps {
  key: string;
}

function Group(props: { title: string; children: JSX.Element }) {
  return (
    <View class="gap-3">
      <Heading>{props.title}</Heading>
      {props.children}
    </View>
  );
}

/** What can be done, below what there is. */
const Actions = (props: { children: JSX.Element }) => (
  <View class={`flex-row flex-wrap gap-2 ${INSET}`}>{props.children}</View>
);

/** Android: every video the system knows of. */
export function DevicePage() {
  let asking: Asking = "needed";
  // Read again when they are back from the settings, too, where it may be allowed by now.
  const found = resource(foldersKey, async () => {
    const how = asking;
    asking = "never";
    const seen = await Browser.deviceVideos(how);
    if (how !== "never") allowed.update((n) => n + 1);
    return seen;
  });
  const ask = (how: Asking) => {
    asking = how;
    void found.refetch();
  };
  return (
    <Page
      title={t("nav.deviceVideos")}
      testID="device"
      actions={() => (
        <If when={found()?.partly}>
          <Button text={t("open.more")} onPress={() => ask("again")} />
        </If>
      )}
    >
      <If
        when={found()}
        else={
          <Middle>
            <If when={found.error()} else={<Waiting />}>
              <Failed error={found.error()} onRetry={() => ask("needed")}>
                <If when={codeOf(found.error()) === "denied"}>
                  <Button icon="settings" text={t("open.settings")} onPress={() => AppSettings.open()} />
                </If>
              </Failed>
            </If>
          </Middle>
        }
      >
        {(seen) => <Videos name="device" entries={seen().entries} order={DEVICE} />}
      </If>
    </Page>
  );
}
