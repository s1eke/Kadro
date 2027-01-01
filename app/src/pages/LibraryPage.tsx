import { computed, platform, Scroll, type ScrollRef, signal, View } from "nsh";
import { t } from "nsh/i18n";
import { fromEntry, fromMedia, type Item, play, playAmong } from "../player/queue";
import { layout, nav, openTab, touch } from "../nav";
import { cardOf, entriesOf } from "../store/actions";
import { addressAsk, serverAsk } from "../store/asks";
import { arrivals, keyOf, unfinished } from "../store/library";
import { addFolder, openFiles } from "../store/open";
import { Button } from "../ui/button";
import { moves } from "../ui/motion";
import { Heading, Middle, Page, scrolls } from "../ui/page";
import { Empty, Failed, Waiting } from "../ui/state";
import { Grid, type Shot, Strip } from "../ui/strip";
import { useTable } from "../ui/table";

const shotOf = (item: Item, onPress: () => void): Shot => ({
  ...cardOf(item),
  entries: () => entriesOf(item),
  onPress,
});

/** What there is to watch: what was begun, and what is new. */
export function LibraryPage() {
  const begun = computed(() => (unfinished() ?? []).map(fromMedia));
  const fresh = computed(() => (arrivals() ?? []).map(fromEntry));
  let page: ScrollRef | undefined;
  const table = useTable(() => page?.scrollTo({ y: 0, animated: moves() }));
  /** The one begun that was looked at last. */
  const chosen = signal<string | null>(null);
  const nothing = () => begun().length === 0 && fresh().length === 0;

  return (
    <Page
      title={t("nav.library")}
      testID="library"
      actions={() => (
        <If when={layout() === "narrow"}>
          <Button
            leads
            kind={touch ? "secondary" : "ghost"}
            icon="history"
            label={t("nav.history")}
            onPress={() => nav.push({ name: "history" })}
          />
        </If>
      )}
    >
      <If when={!(arrivals.loading() && nothing())} else={<Middle><Waiting /></Middle>}>
        <If when={!nothing()} else={<Middle><Nothing /></Middle>}>
          <Scroll {...scrolls()} ref={(node) => (page = node)} class="flex-1" contentClass="grow pt-2">
            <If when={begun().length > 0}>
              <View class="pb-8">
                <Heading>{t("library.begun")}</Heading>
                <Strip
                  name="library/row"
                  table={table}
                  chosen={chosen()}
                  onRest={(item) => chosen.set(keyOf(item.place))}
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
              <Heading>{t("library.fresh")}</Heading>
              <Grid
                name="library/grid"
                after={Math.min(4, begun().length)}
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
