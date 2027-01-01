import { computed, platform, reduceMotion, Scroll, type ScrollRef, View } from "nsh";
import { t } from "nsh/i18n";
import { fromEntry, fromMedia, type Item, play, playAmong } from "../player/queue";
import { layout, nav, openTab, touch } from "../nav";
import { entriesOf, frameOf } from "../store/actions";
import { addressAsk, serverAsk } from "../store/asks";
import { arrivals, keyOf, unfinished } from "../store/library";
import { addFolder, openFiles } from "../store/open";
import { Button } from "../ui/button";
import { Heading, Page } from "../ui/page";
import { Empty, Failed, Waiting } from "../ui/state";
import { Proof, type Shot, useStrip } from "../ui/strip";
import { useTable } from "../ui/table";

const shotOf = (item: Item, onPress: () => void): Shot => ({
  ...frameOf(item),
  entries: () => entriesOf(item),
  onPress,
});

/** What there is to watch: what was begun, and what is new. */
export function LibraryPage() {
  const begun = computed(() => (unfinished() ?? []).map(fromMedia));
  const fresh = computed(() => (arrivals() ?? []).map(fromEntry));
  let page: ScrollRef | undefined;
  const table = useTable(() => page?.scrollTo({ y: 0, animated: !reduceMotion() }));
  const { Strip, Buttons } = useStrip(table);
  const nothing = () => begun().length === 0 && fresh().length === 0;

  return (
    <Page
      title={t("nav.library")}
      testID="library"
      actions={() => (
        <If when={layout() === "narrow"}>
          <Button
            leads
            kind="ghost"
            icon="history"
            label={t("nav.history")}
            onPress={() => nav.push({ name: "history" })}
          />
        </If>
      )}
    >
      <If when={!(arrivals.loading() && nothing())} else={<Waiting />}>
        <If when={!nothing()} else={<Nothing />}>
          <Scroll ref={(node) => (page = node)} class="flex-1" contentClass="grow pt-2">
            <If when={begun().length > 0}>
              <View class="pb-8">
                <Heading class="pb-1" aside={<Buttons />}>
                  {t("library.begun")}
                </Heading>
                <Strip
                  each={begun()}
                  keyOf={(item) => keyOf(item.place)}
                  shotOf={(item) => shotOf(item, () => void playAmong(item))}
                />
              </View>
            </If>
            <If when={arrivals.error()}>
              {(error) => <Failed error={error()} onRetry={() => arrivals.refetch()} />}
            </If>
            <If when={fresh().length > 0}>
              <Heading class="pb-1">{t("library.fresh")}</Heading>
              <Proof
                table={table}
                inPage
                each={fresh()}
                keyOf={(item) => keyOf(item.place)}
                shotOf={(item, at) => shotOf(item, () => play(fresh(), at))}
              />
            </If>
          </Scroll>
        </If>
      </If>
    </Page>
  );
}

function Nothing() {
  return (
    <Empty icon="clapperboard" title={t("library.empty")} note={touch ? t("library.emptyTouch") : t("library.emptyNote")}>
      <If when={platform.os === "android"}>
        <Button
          kind="primary"
          icon="smartphone"
          text={t("nav.deviceVideos")}
          onPress={() => {
            openTab("files");
            nav.push({ name: "device" });
          }}
        />
      </If>
      <If when={!touch}>
        <Button kind="primary" icon="film" text={t("open.file")} onPress={() => void openFiles()} />
        <Button icon="folder-plus" text={t("open.folder")} onPress={() => void addFolder()} />
      </If>
      <Button icon="link" text={t("open.address")} onPress={() => addressAsk.set({})} />
      <Button icon="server" text={t("server.add")} onPress={() => serverAsk.set({})} />
    </Empty>
  );
}
