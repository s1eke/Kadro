import { type Storage, System } from "kadro-native";
import { appInfo, effect, platform, resource, Scroll, Text, View } from "nsh";
import { t, type TranslationKey } from "nsh/i18n";
import { nav, touch } from "../nav";
import { KEYS } from "../player/keys";
import { fromEntry, fromMedia, playerShown } from "../player/queue";
import { attempt, reveal } from "../store/actions";
import { plainAddress } from "../store/address";
import { serverAsk } from "../store/asks";
import { bytes, labelOf, speed } from "../store/format";
import { languages } from "../store/language";
import { arrivals, forgetCovers, returned, servers, started, stillOf, unfinished } from "../store/library";
import { change, settings } from "../store/settings";
import { removeServer } from "../store/sources";
import { Button, Trigger } from "../ui/button";
import { Choice, Slider, Switch } from "../ui/control";
import { CardLine, Group, ROW_ON_CARD } from "../ui/group";
import { Icon } from "../ui/icon";
import { Keys } from "../ui/keys";
import { Menu } from "../ui/menu";
import { INSET, Page, scrolls } from "../ui/page";
import { Still } from "../ui/picture";
import { Row } from "../ui/row";
import { say } from "../ui/toast";
import { CueText } from "../player/Cues";

const GB = 1_000_000_000;

export function SettingsPage() {
  return (
    <Page title={t("nav.settings")} testID="settings">
      <Scroll {...scrolls()} class="flex-1" contentClass={`${INSET} pb-12 pt-2`}>
        <View class="w-full max-w-[640px] gap-8">
          <Playing />
          <Subtitles />
          <Network />
          <Kept />
          <Look />
          <If when={touch} else={<Shortcuts />}>
            <Gestures />
          </If>
          <About />
        </View>
      </Scroll>
    </Page>
  );
}

type Toggle = "resume" | "playNext" | "keepSpeed" | "hardware" | "subtitles" | "subtitleShade" | "serverCovers";

function Toggled(props: { of: Toggle; title: string; note?: string }) {
  return (
    <CardLine title={props.title} note={props.note} onPress={() => change(props.of, !settings[props.of]())}>
      <Switch on={settings[props.of]()} label={props.title} onChange={(on) => change(props.of, on)} />
    </CardLine>
  );
}

function Playing() {
  return (
    <Group title={t("settings.playing")}>
      <Toggled of="resume" title={t("settings.resume")} note={t("settings.resumeNote")} />
      <Toggled of="playNext" title={t("settings.playNext")} />
      <Toggled of="keepSpeed" title={t("settings.keepSpeed")} note={t("settings.keepSpeedNote")} />
      <CardLine title={t("settings.skip")} note={touch ? undefined : t("settings.skipNote")}>
        <Choice
          label={t("settings.skip")}
          value={settings.skip()}
          of={[5, 10, 15, 30].map((value) => ({ value, text: String(value) }))}
          onChange={(value) => change("skip", value)}
        />
      </CardLine>
      <CardLine title={t("settings.heldSpeed")} note={t("settings.heldSpeedNote")}>
        <Choice
          label={t("settings.heldSpeed")}
          value={settings.heldSpeed()}
          of={[1.5, 2, 3].map((value) => ({ value, text: speed(value) }))}
          onChange={(value) => change("heldSpeed", value)}
        />
      </CardLine>
      <If when={started()?.hardware}>
        <Toggled of="hardware" title={t("settings.hardware")} note={t("settings.hardwareNote")} />
      </If>
    </Group>
  );
}

/** How high a film is that is as wide as a card. */
const FILM = 330;

/** A subtitle as it is set, on the film that the library shows large. */
function Sample() {
  const film = () => [...(unfinished() ?? []).map(fromMedia), ...(arrivals() ?? []).map(fromEntry)][0];
  const still = () => {
    const shown = film();
    return shown ? stillOf(shown) : null;
  };
  return (
    <View class="m-2 h-44">
      <Still
        plain
        src={still()}
        title={film()?.title ?? t("settings.sample")}
        class="absolute inset-0 rounded-[calc(var(--radius-panel)-8px)]"
      />
      <View class="absolute inset-x-4" style={{ bottom: FILM * settings.subtitleHeight() }}>
        <CueText
          spans={[
            { text: t("settings.sample"), bold: false, italic: false, underline: false, color: null, scale: 1 },
          ]}
          height={FILM}
        />
      </View>
    </View>
  );
}

function Subtitles() {
  return (
    <Group title={t("settings.subtitles")}>
      <Sample />
      <Toggled of="subtitles" title={t("settings.subtitlesOn")} note={t("settings.subtitlesNote")} />
      <CardLine title={t("subtitle.size")}>
        <Slider
          class="w-48"
          label={t("subtitle.size")}
          value={settings.subtitleSize()}
          min={0.6}
          max={2}
          step={0.05}
          onChange={(value) => change("subtitleSize", value)}
        />
      </CardLine>
      <CardLine title={t("subtitle.height")}>
        <Slider
          class="w-48"
          label={t("subtitle.height")}
          value={settings.subtitleHeight()}
          min={0.01}
          max={0.3}
          step={0.01}
          onChange={(value) => change("subtitleHeight", value)}
        />
      </CardLine>
      <CardLine title={t("subtitle.color")}>
        <Choice
          label={t("subtitle.color")}
          value={settings.subtitleColor()}
          of={[
            { value: "white", text: t("subtitle.white") },
            { value: "yellow", text: t("subtitle.yellow") },
          ]}
          onChange={(value) => change("subtitleColor", value)}
        />
      </CardLine>
      <Toggled of="subtitleShade" title={t("subtitle.shade")} />
    </Group>
  );
}

function Network() {
  return (
    <Group
      title={t("settings.cloud")}
      aside={<Button size="sm" icon="plus" text={t("server.add")} onPress={() => serverAsk.set({})} />}
    >
      <Each of={servers()} key={(server) => server.id}>
        {(server) => (
          <CardLine title={server().name} note={plainAddress(server().address)}>
            <View class="flex-row gap-1">
              <Button
                kind="ghost"
                icon="pencil"
                label={t("server.edit")}
                onPress={() => serverAsk.set({ server: server() })}
              />
              <Button
                kind="ghost"
                icon="trash-2"
                label={t("server.remove")}
                onPress={() => void removeServer(server())}
              />
            </View>
          </CardLine>
        )}
      </Each>
      <CardLine title={t("settings.connections")} note={t("settings.connectionsNote")}>
        <Choice
          label={t("settings.connections")}
          value={settings.connections()}
          of={[1, 2, 4, 6, 8].map((value) => ({ value, text: String(value) }))}
          onChange={(value) => change("connections", value)}
        />
      </CardLine>
      <If when={started()?.stills}>
        <Toggled of="serverCovers" title={t("settings.serverCovers")} note={t("settings.serverCoversNote")} />
      </If>
    </Group>
  );
}

/** What Kadro keeps on this device: how much room it takes, and where it is. */
function Kept() {
  // The page may have been under a film for hours.
  const kept = resource(() => `${playerShown()}/${returned()}`, () => System.storage());
  effect(() => {
    if (playerShown()) return;
    // Some films go on coming in for a moment after they were closed. What is over the budget goes then.
    const timer = setTimeout(() => void kept.refetch(), 3000);
    return () => clearTimeout(timer);
  });
  const clear = (films: boolean, covers: boolean) =>
    attempt(async () => {
      await System.clearStorage(films, covers);
      if (covers) forgetCovers();
      kept.refetch();
      say(t("settings.cacheCleared"), { icon: "check" });
    });
  const Clear = (props: { of: string; none: boolean; run: () => void }) => (
    <Button
      text={t("settings.cacheClear")}
      label={labelOf(t("settings.cacheClear"), props.of)}
      disabled={props.none}
      onPress={props.run}
    />
  );
  const Where = (props: { title: string; path: string | null }) => (
    <If when={platform.desktop ? props.path : null}>
      {(path) => (
        <CardLine title={props.title} note={path()}>
          <Button kind="ghost" icon="folder-open" label={t("action.reveal")} onPress={() => reveal(path())} />
        </CardLine>
      )}
    </If>
  );
  return (
    // Without a folder nothing is kept.
    <If when={kept()?.cache ? kept() : null}>
      {(now) => (
        <Group
          title={t("settings.storage")}
          aside={
            <Button
              size="sm"
              icon="trash-2"
              text={t("settings.clearAll")}
              disabled={now().films + now().covers === 0}
              onPress={() => void clear(true, true)}
            />
          }
        >
          <CardLine title={t("settings.cache")} note={t("settings.cacheNote", { used: bytes(now().films) })} class="pb-2">
            <View class="flex-row gap-2">
              <Clear of={t("settings.cache")} none={now().films === 0} run={() => void clear(true, false)} />
              <Menu
                align="end"
                trigger={<Trigger icon="hard-drive" text={bytes(now().budget)} label={t("settings.cacheBudget")} />}
                entries={() =>
                  BUDGETS.map((size) => ({
                    label: bytes(size * GB),
                    checked: Math.round(now().budget / GB) === size,
                    run: () =>
                      void attempt(async () => {
                        await System.setCacheBudget(size * GB);
                        kept.refetch();
                      }),
                  }))
                }
              />
            </View>
          </CardLine>
          {/* How full it is: what is here already is blue, as on the seek bar. */}
          <View class="mx-4 mb-4 h-1 overflow-hidden rounded-full bg-track">
            <View class="h-full rounded-full bg-cloud" style={{ width: `${full(now())}%` }} />
          </View>
          <CardLine title={t("settings.covers")} note={t("settings.coversNote", { used: bytes(now().covers) })}>
            <Clear of={t("settings.covers")} none={now().covers === 0} run={() => void clear(false, true)} />
          </CardLine>
          <CardLine title={t("settings.left")} note={t("settings.leftNote", { used: bytes(now().left) })} />
          <Where title={t("settings.cacheFolder")} path={now().cache} />
          <Where title={t("settings.dataFolder")} path={now().data} />
        </Group>
      )}
    </If>
  );
}

const BUDGETS = [1, 2, 5, 10, 20, 50];

const full = ({ films, budget }: Storage) => (budget > 0 ? Math.min(100, (films / budget) * 100) : 0);

function Look() {
  return (
    <Group title={t("settings.look")}>
      <CardLine title={t("settings.appearance")}>
        <Choice
          label={t("settings.appearance")}
          value={settings.appearance()}
          of={[
            { value: "system", text: t("settings.system") },
            { value: "light", text: t("settings.light") },
            { value: "dark", text: t("settings.dark") },
          ]}
          onChange={(value) => change("appearance", value)}
        />
      </CardLine>
      <CardLine title={t("settings.language")}>
        <Menu
          align="end"
          trigger={
            <Trigger
              icon="languages"
              text={languages().find(({ tag }) => tag === settings.language())?.name ?? t("settings.system")}
              label={t("settings.language")}
            />
          }
          entries={() => [
            {
              label: t("settings.system"),
              checked: settings.language() === "system",
              run: () => change("language", "system"),
            },
            "-",
            ...languages().map(({ tag, name }) => ({
              label: name,
              checked: tag === settings.language(),
              run: () => change("language", tag),
            })),
          ]}
        />
      </CardLine>
    </Group>
  );
}

/** In two columns, each filled by itself: some groups are three times as long as others. */
const COLUMNS = [0, 1].map((side) => KEYS.filter((_, index) => index % 2 === side));

function Shortcuts() {
  return (
    <Group title={t("settings.keys")}>
      <View class="flex-row flex-wrap gap-x-10 px-4 pb-4">
        <Each of={COLUMNS}>
          {(groups) => (
            <View class="min-w-64 flex-1">
              <Each of={groups()}>
                {(group) => (
                  <View class="pt-4">
                    <Text class="pb-1 text-label font-semibold text-muted-foreground">{t(group().title)}</Text>
                    <Each of={group().of}>
                      {(key) => (
                        <View class="h-7 flex-row items-center gap-3">
                          <Text class="line-clamp-1 flex-1 text-body">
                            {t(`command.${key().command}` as TranslationKey)}
                          </Text>
                          <Keys keys={key().keys[0]!} />
                        </View>
                      )}
                    </Each>
                  </View>
                )}
              </Each>
            </View>
          )}
        </Each>
      </View>
    </Group>
  );
}

/** What fingers do on the picture (`player/Surface.tsx`). */
function Gestures() {
  const { volume, light } = System.levels();
  const all = (): ([string, string] | false)[] => [
    [t("gesture.tap"), t("gesture.controls")],
    [t("gesture.sides"), t("gesture.skip", { seconds: settings.skip() })],
    [t("gesture.middle"), t("command.toggle")],
    [t("gesture.across"), t("gesture.place")],
    volume != null && [t("gesture.right"), t("player.volumeLabel")],
    light != null && [t("gesture.left"), t("gesture.light")],
    [t("gesture.spread"), t("player.fill")],
    [t("gesture.hold"), t("gesture.faster", { speed: speed(settings.heldSpeed()) })],
  ];
  return (
    <Group title={t("settings.gestures")}>
      <Each of={all().filter((one): one is [string, string] => !!one)} key={([how]) => how}>
        {(one) => (
          <View accessible class={`flex-row gap-4 py-3 ${ROW_ON_CARD}`}>
            <Text class="flex-1 text-body text-muted-foreground">{one()[0]}</Text>
            <Text class="flex-1 text-body text-foreground">{one()[1]}</Text>
          </View>
        )}
      </Each>
    </Group>
  );
}

function About() {
  return (
    <Group title={t("settings.about")}>
      <CardLine title="Kadro" note={t("settings.aboutNote")}>
        <Text class="font-mono text-code text-muted-foreground">{appInfo().version ?? ""}</Text>
      </CardLine>
      <Row
        class="min-h-[calc(var(--row)+4px)] rounded-none rounded-b-[calc(var(--radius-panel)-1px)] border-t border-line px-4 py-1.5 outline-offset-[-2px]"
        title={t("settings.notices")}
        note={t("settings.license")}
        onPress={() => nav.push({ name: "notices" })}
      >
        <Icon name="chevron-right" class="tint-muted-foreground" />
      </Row>
    </Group>
  );
}
