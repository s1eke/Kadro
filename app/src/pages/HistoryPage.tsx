import { Library, type Media } from "kadro-native";
import { computed, effect, locale, platform, resource, signal, Text, View, type ViewRef } from "nsh";
import { t } from "nsh/i18n";
import { fromMedia, playAmong } from "../player/queue";
import { attempt, entriesOf, noteOf } from "../store/actions";
import { day } from "../store/format";
import { changes, keyOf, seenOf, stillOf } from "../store/library";
import { whereOf } from "../store/places";
import { Button } from "../ui/button";
import { confirm } from "../ui/dialog";
import { Search } from "../ui/field";
import { rearrange } from "../ui/motion";
import { INSET, Middle, Page } from "../ui/page";
import { Cell, Row, Thumb } from "../ui/row";
import { Rows } from "../ui/rows";
import { Empty, Failed, Waiting } from "../ui/state";
import { useCalm } from "./away";

type Line = { day: string } | { media: Media };

/** What was played, by day. */
export function HistoryPage() {
  const search = signal("");
  const found = resource(
    () => `${changes().history}\n${search()}`,
    () => Library.history(search().trim(), 500),
  );
  const calm = useCalm();
  const lines = calm<Line[]>(() => {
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
  // One was taken out: the rows below it close up.
  let count = 0;
  effect(() => {
    const now = found()?.length ?? 0;
    if (now === count - 1) rearrange();
    count = now;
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
      <If
        when={!found.error()}
        else={
          <Middle>
            <Failed error={found.error()} onRetry={() => found.refetch()} />
          </Middle>
        }
      >
        <Rows
          each={lines()}
          keyOf={(line) => ("day" in line ? line.day : keyOf(line.media.place))}
          skip={(line) => "day" in line}
          rowHeight={60}
          empty={
            found.loading() ? (
              <Waiting />
            ) : search() ? (
              <Empty icon="search" title={t("history.notFound", { search: search() })} />
            ) : (
              <Empty icon="history" title={t("history.empty")} note={t("history.emptyNote")} />
            )
          }
        >
          {(line, index, ref) => (
            <If
              when={"media" in line() ? (line() as { media: Media }).media : null}
              else={<Day first={index() === 0}>{"day" in line() ? (line() as { day: string }).day : ""}</Day>}
            >
              {(media) => <Played media={media()} ref={ref} />}
            </If>
          )}
        </Rows>
      </If>
    </Page>
  );
}

function Day(props: { first: boolean; children: string }) {
  return (
    <Text
      role="header"
      accessibilityLevel={2}
      class={`px-2.5 pb-2 text-heading font-semibold text-foreground ${props.first ? "pt-3" : "pt-7"}`}
    >
      {props.children}
    </Text>
  );
}

function Played(props: { media: Media; ref: (view: ViewRef) => void }) {
  const item = computed(() => fromMedia(props.media));
  return (
    <Row
      ref={props.ref}
      title={item().title}
      note={[noteOf(item()), whereOf(props.media.place)].filter(Boolean).join(" · ")}
      class="min-h-15"
      lead={
        <Thumb
          still={stillOf({ place: props.media.place, media: props.media })}
          title={props.media.title}
          seen={seenOf(props.media)}
          shared={keyOf(props.media.place)}
          class="w-20"
        />
      }
      entries={() => entriesOf(item())}
      onPress={() => void playAmong(item())}
    >
      <If when={platform.desktop}>
        <Cell width="w-12" end>
          {new Date(props.media.played ?? 0).toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" })}
        </Cell>
      </If>
    </Row>
  );
}
