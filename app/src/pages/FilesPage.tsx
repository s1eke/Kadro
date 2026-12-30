import { type Asking, Browser } from "kadro-native";
import { effect, lifecycle, platform, resource, Scroll, untracked, View } from "nsh";
import { AppSettings } from "nsh/mobile";
import { t } from "nsh/i18n";
import { nav } from "../nav";
import { addressAsk, serverAsk } from "../store/asks";
import { plainAddress } from "../store/address";
import { allFiles, allowed, changes, folders, servers, topOf } from "../store/library";
import { lookIntoFolders, openFiles } from "../store/open";
import { iconOf, nameOf } from "../store/places";
import { foldersOn, keepEntry, placeOf, serverEntries } from "../store/sources";
import { codeOf } from "../store/words";
import { Button } from "../ui/button";
import { Heading, Page } from "../ui/page";
import { Row, ROW_INSET } from "../ui/row";
import { Failed, Waiting } from "../ui/state";
import { DEVICE, Videos } from "./FolderPage";

const android = platform.os === "android";

/** Where videos come from, on a screen without room for a list at its side. */
export function FilesPage() {
  return (
    <Page title={t("nav.files")} testID="files">
      <Scroll class="flex-1" contentClass="gap-6 pb-8 pt-2">
        <If when={android || folders().length > 0}>
          <View>
            <Heading>{t("nav.device")}</Heading>
            <View class={ROW_INSET}>
              <If when={android}>
                <Row icon="smartphone" title={t("nav.deviceVideos")} onPress={() => nav.push({ name: "device" })} />
              </If>
              <Each of={folders()} key={(folder) => folder.place.path}>
                {(folder) => (
                  <Row
                    icon={iconOf(folder())}
                    title={nameOf(folder())}
                    entries={() => [keepEntry(folder().place, nameOf(folder()))]}
                    onPress={() => nav.push({ name: "folder", place: folder().place, title: nameOf(folder()) })}
                  />
                )}
              </Each>
              <If when={allFiles() === false}>
                <Row
                  icon="folder"
                  title={t("open.folders")}
                  note={t("open.foldersNote")}
                  onPress={() => void lookIntoFolders()}
                />
              </If>
              <If when={android}>
                <Row icon="file-plus" title={t("open.choose")} onPress={() => void openFiles()} />
              </If>
            </View>
          </View>
        </If>
        <View>
          <Heading>{t("nav.cloud")}</Heading>
          <View class={ROW_INSET}>
            <Each of={servers()} key={(server) => server.id}>
              {(server) => (
                <>
                  <Row
                    icon="server"
                    title={server().name}
                    note={plainAddress(server().address)}
                    entries={() => serverEntries(server())}
                    onPress={() => nav.push({ name: "folder", place: topOf(server()), title: server().name })}
                  />
                  <Each of={foldersOn(server())} key={(folder) => folder.path}>
                    {(folder) => (
                      <Row
                        icon="folder"
                        title={folder().name}
                        note={server().name}
                        entries={() => [keepEntry(placeOf(folder()), folder().name)]}
                        onPress={() => nav.push({ name: "folder", place: placeOf(folder()), title: folder().name })}
                      />
                    )}
                  </Each>
                </>
              )}
            </Each>
            <Row icon="plus" title={t("server.add")} onPress={() => serverAsk.set({})} />
            <Row icon="link" title={t("open.address")} onPress={() => addressAsk.set({})} />
          </View>
        </View>
      </Scroll>
    </Page>
  );
}

/** Android: every video the system knows of. */
export function DevicePage() {
  let asking: Asking = "needed";
  const found = resource(
    () => `${changes().history}`,
    async () => {
      const how = asking;
      asking = "never";
      const seen = await Browser.deviceVideos(how);
      if (how !== "never") allowed.update((n) => n + 1);
      return seen;
    },
  );
  const ask = (how: Asking) => {
    asking = how;
    void found.refetch();
  };
  // Back from the settings, where it may be allowed by now.
  effect(() => {
    if (lifecycle() !== "active" || untracked(() => codeOf(found.error())) !== "denied") return;
    queueMicrotask(() => ask("never"));
  });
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
          <If when={found.error()} else={<Waiting />}>
            <Failed error={found.error()} onRetry={() => ask("needed")}>
              <If when={codeOf(found.error()) === "denied"}>
                <Button icon="settings" text={t("open.settings")} onPress={() => AppSettings.open()} />
              </If>
            </Failed>
          </If>
        }
      >
        {(seen) => <Videos entries={seen().entries} order={DEVICE} />}
      </If>
    </Page>
  );
}
