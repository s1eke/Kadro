import { Library, type Media } from "kadro-native";
import { computed, locale, platform, resource, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { fromMedia, playAmong } from "../player/queue";
import { attempt, entriesOf, noteOf } from "../store/actions";
import { day } from "../store/format";
import { changes, isLocal, keyOf, markOf, seenOf, servers, stillOf } from "../store/library";
import { folderName } from "../store/open";
import { Button } from "../ui/button";
import { confirm } from "../ui/dialog";
import { Search } from "../ui/field";
import { INSET, Page } from "../ui/page";
import { Cell, Row, Thumb } from "../ui/row";
import { Rows } from "../ui/rows";
import { Empty, Failed, Waiting } from "../ui/state";

type Line = { day: string } | { media: Media };

/** Where a video is, in a few words. */
function whereOf(media: Media): string {
  const { place } = media;
  if (place.kind === "dav") return servers().find((server) => server.id === place.source)?.name ?? "WebDAV";
  if (place.kind === "url" && isLocal(place)) return t("nav.device");
  if (place.kind === "url") return /^\w+:\/\/(?:[^@/]*@)?([^/:?#]+)/.exec(place.path)?.[1] ?? place.path;
  return folderName(place.path.replace(/[\\/][^\\/]*$/, ""));
}

/** What was played, by day. */
export function HistoryPage() {
  const search = signal("");
  const found = resource(
    () => `${changes().history}\n${search()}`,
    () => Library.history(search().trim(), 500),
  );
  const lines = computed<Line[]>(() => {
    const lines: Line[] = [];
    let last = "";
    for (const media of found() ?? []) {
      const on = day(media.played ?? 0);
      if (on !== last) lines.push({ day: on });
      last = on;
      lines.push({ media });
    }
    return lines;
  });
  const clear = async () => {
    const sure = await confirm({
      title: t("history.clearAsk"),
      message: t("history.clearNote"),
      action: t("history.clear"),
    });
    if (sure) await attempt(() => Library.forgetAll());
  };

  return (
    <Page
      title={t("nav.history")}
      testID="history"
      actions={() => (
        <Button
          kind="ghost"
          icon="trash-2"
          label={t("history.clear")}
          disabled={lines().length === 0}
          onPress={() => void clear()}
        />
      )}
    >
      <View class={`${INSET} pb-2 pt-1`}>
        <Search value={search()} onChange={(text) => search.set(text)} placeholder={t("history.search")} class="max-w-96" />
      </View>
      <If when={!found.error()} else={<Failed error={found.error()} onRetry={() => found.refetch()} />}>
        <Rows
          each={lines()}
          keyOf={(line) => ("day" in line ? line.day : keyOf(line.media.place))}
          skip={(line) => "day" in line}
          rowHeight={52}
          empty={
            found.loading() ? (
              <Waiting />
            ) : search() ? (
              <Empty mark="?" title={t("history.notFound", { search: search() })} />
            ) : (
              <Empty mark="0" title={t("history.empty")} note={t("history.emptyNote")} />
            )
          }
        >
          {(line, _index, ref) => (
            <If when={"media" in line() ? (line() as { media: Media }).media : null} else={<Day of={line()} />}>
              {(media) => {
                const item = computed(() => fromMedia(media()));
                return (
                  <Row
                    ref={ref}
                    title={item().title}
                    note={[noteOf(item()), whereOf(media())].filter(Boolean).join(" · ")}
                    lead={
                      <Thumb
                        still={stillOf(media().place, media())}
                        mark={markOf(media().title)}
                        seen={seenOf(media())}
                        shared={keyOf(media().place)}
                      />
                    }
                    entries={() => entriesOf(item())}
                    onPress={() => void playAmong(item())}
                  >
                    <If when={platform.desktop}>
                      <Cell width="w-12" end>
                        {new Date(media().played ?? 0).toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" })}
                      </Cell>
                    </If>
                  </Row>
                );
              }}
            </If>
          )}
        </Rows>
      </If>
    </Page>
  );
}

function Day(props: { of: Line }) {
  return (
    <Text class="px-2.5 pb-1.5 pt-5 text-label font-semibold text-muted-foreground">
      {"day" in props.of ? props.of.day : ""}
    </Text>
  );
}
