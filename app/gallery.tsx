// Every component of `src/ui/` in every kind, size and state, for whoever works on them. An app of its own, which no
// release has: `nsh run gallery.tsx --target linux`.
import "./assets/fonts/MartianMono-CnMd.ttf";
import "./assets/fonts/MartianMono-CnRg.ttf";
import { colorScheme, createAnimatedValue, type JSX, mount, safeArea, Scroll, setColorScheme, signal, Text, View } from "nsh";
import { NavPage, NavStack, TitleBar } from "nsh/base";
import { Window } from "nsh/desktop";
import { t } from "nsh/i18n";
import { layout, nav } from "./src/nav";
import { fromMedia } from "./src/player/queue";
import { cardOf } from "./src/store/actions";
import { start, unfinished } from "./src/store/library";
import { Bars } from "./src/ui/bars";
import { Button, type ButtonKind, type ButtonSize, Trigger } from "./src/ui/button";
import { Busy } from "./src/ui/busy";
import { Choice, Line, Slider, Switch } from "./src/ui/control";
import { confirm, Questions } from "./src/ui/dialog";
import { Field, Search } from "./src/ui/field";
import { Card, type CardProps } from "./src/ui/card";
import { Seen, Still } from "./src/ui/picture";
import { CardLine, Group } from "./src/ui/group";
import { Hero } from "./src/ui/hero";
import { Icon } from "./src/ui/icon";
import { Light, useLight } from "./src/ui/light";
import { Menu } from "./src/ui/menu";
import { FADED, INSET } from "./src/ui/page";
import { Panel } from "./src/ui/panel";
import { Plate } from "./src/ui/plate";
import { Cell, Row, Thumb } from "./src/ui/row";
import { Empty, Failed, Waiting } from "./src/ui/state";
import { Grid, Strip } from "./src/ui/strip";
import { useTable } from "./src/ui/table";
import { Notices, say } from "./src/ui/toast";
import { useTouchSizes } from "./src/ui/touch";

const KINDS: ButtonKind[] = ["primary", "secondary", "ghost", "quiet", "danger"];
const SIZES: ButtonSize[] = ["lg", "md", "sm"];

/** What a card can be. Before these come those of the library on this device, with their pictures. */
const CARDS: CardProps[] = [
  { still: null, title: "第 1 集", note: "剩余 23 分钟", length: "1:05:33", seen: 0.64 },
  { still: null, title: "花样年华", note: "1 小时 38 分钟", length: "1:38:20", remote: true },
  { still: null, title: "地下室手记", note: "剩余 42 分钟", length: "1:12:04", seen: 0.41, remote: true },
  { still: undefined, loading: true, title: "Babylon Berlin S01E12", note: "47 分钟", length: "47:10" },
  { still: null, title: "The Third Man (1949), restored from the negative", note: "看完了", length: "1:44:09", seen: 1, finished: true },
  { still: null, title: "名侦探柯南 第 1104 集", remote: true },
];

useTouchSizes();
void start();

function Gallery() {
  const on = signal(true);
  const open = signal(false);
  const value = signal(0.4);
  const text = signal("");
  const choice = signal<"a" | "b" | "c">("a");
  const many = signal(1);
  const table = useTable();
  const begun = () => [...(unfinished() ?? []).map((media) => cardOf(fromMedia(media))), ...CARDS];
  const chosen = signal<string | null>(null);
  const film = () => begun().find(({ title }) => title === chosen()) ?? begun()[0]!;
  const row = () => ({
    name: "row",
    table,
    chosen: chosen(),
    onRest: (card: CardProps) => chosen.set(card.title),
    each: begun(),
    keyOf: (card: CardProps) => card.title,
    shotOf: (card: CardProps) => card,
  });
  const scrolled = createAnimatedValue(0);
  useLight(() => film().still ?? null, scrolled);
  return (
    <NavPage
      headerVisible={false}
      class="flex-1 bg-background"
      // Beside a cut-out too: a menu keeps clear of it, and would stand beside a button that does not.
      style={{ paddingTop: safeArea().top, paddingLeft: safeArea().left, paddingRight: safeArea().right }}
    >
      <Light />
      <TitleBar class="h-13">
        <View class={`h-full min-w-0 flex-1 flex-row items-center ${INSET}`}>
          <Text class="flex-1 text-title font-bold tracking-tight">Components</Text>
          <Button
            kind="ghost"
            icon={colorScheme() === "dark" ? "sun" : "moon"}
            label="Light or dark"
            onPress={() => setColorScheme(colorScheme() === "dark" ? "light" : "dark")}
          />
        </View>
      </TitleBar>
      <Scroll class="flex-1" contentClass="gap-8 pb-12 pt-2" scrollValue={scrolled} fadingEdgeLength={{ start: FADED }}>
        <If when={layout() === "narrow"} else={<Large film={film()} row={row()} />}>
          <Strip large {...row()} />
        </If>
        <Block title="Card">
          <View class="flex-row flex-wrap gap-4">
            <Each of={CARDS}>{(card) => <Card {...card()} width={218} />}</Each>
          </View>
          <View class="flex-row flex-wrap items-end gap-4">
            <Each of={CARDS}>{(card) => <Still src={null} title={card().title} loading={card().loading} class="h-9 w-16 rounded-thumb" />}</Each>
            <Each of={[0.02, 0.4, 1]}>{(part) => <Seen onPage part={part()} class="w-24" />}</Each>
          </View>
        </Block>
        <Block title="Card of a playlist">
          <View class="flex-row flex-wrap gap-4">
            <Each of={[3, 2, 1, 0]}>
              {(count) => (
                <Card films={(unfinished() ?? []).slice(0, count())} title="Evenings" note={`${count()}`} width={218} />
              )}
            </Each>
          </View>
        </Block>
        <Block title="Plate">
          <View class="flex-row flex-wrap gap-4">
            <View class="w-54"><Plate icon="folder" title="Documentaries" /></View>
            <View class="w-54"><Plate icon="server" title="NAS" note="https://nas.example/films/" /></View>
          </View>
        </Block>
        <Block title="Grid" wide>
          <Grid name="grid" inPage table={table} each={begun()} keyOf={(card) => card.title} shotOf={(card) => card} />
        </Block>
        <Block title="Button">
          <Each of={SIZES}>
            {(size) => (
              <View class="flex-row flex-wrap items-center gap-2">
                <Each of={KINDS}>{(kind) => <Button kind={kind()} size={size()} text={kind()} />}</Each>
                <Each of={KINDS}>{(kind) => <Button kind={kind()} size={size()} icon="play" text="disabled" disabled />}</Each>
                <Each of={KINDS}>
                  {(kind) => <Button kind={kind()} size={size()} icon="gauge" label={kind()} keys="mod+k" />}
                </Each>
                <Button size={size()} kind="ghost" icon="repeat" label="on" on />
                <Turning size={size()} />
              </View>
            )}
          </Each>
          <View class="flex-row flex-wrap items-center gap-2 self-start rounded-hero bg-linear-to-br from-sky-800 to-amber-700 p-5">
            <Each of={SIZES}>
              {(size) => (
                <>
                  <Button kind="white" size={size()} icon="play" text="white" />
                  <Button kind="veil" size={size()} text="veil" />
                  <Button kind="veil" size={size()} icon="rotate-ccw" label="veil" />
                  <Button kind="shade" size={size()} icon="chevron-right" label="shade" />
                  <Turning kind="white" size={size()} />
                </>
              )}
            </Each>
            <Button kind="white" size="lg" icon="play" text="disabled" disabled />
            <Button kind="veil" size="lg" icon="rotate-ccw" label="disabled" disabled />
            <Button kind="shade" size="lg" icon="chevron-right" label="disabled" disabled />
          </View>
          {/* As over a film, whose edges are dark */}
          <View class="self-start overflow-hidden rounded-hero bg-linear-to-br from-sky-800 to-amber-700">
            <View class="flex-row flex-wrap items-center gap-2 bg-black/60 p-5">
              <Slider quiet label="quiet" class="w-20" value={value()} min={0} max={1} onChange={(next) => value.set(next)} />
              <Each of={SIZES}>{(size) => <Button kind="bare" size={size()} icon="rewind" label="bare" />}</Each>
              <Turning kind="white" size="xl" />
              <Button kind="bare" text="bare" />
              <Button kind="bare" icon="repeat" label="on" on />
              <Button kind="bare" icon="skip-forward" label="disabled" disabled />
            </View>
          </View>
        </Block>
        <Block title="Menu, Panel, Dialog, Toast">
          <View class="flex-row flex-wrap gap-2">
            <Menu
              trigger={<Trigger icon="ellipsis" text="Menu" />}
              entries={() => [
                { label: "播放", icon: "play", keys: "space" },
                { label: "添加到播放列表", icon: "list-plus", more: () => [{ label: "晚上看", icon: "list-video" }] },
                { label: "不能选", icon: "x", disabled: true },
                "-",
                { label: "名称", checked: true },
                { label: "大小", checked: false },
                "-",
                { label: "删除", icon: "trash-2", danger: true },
              ]}
            />
            <Panel
              title="Panel"
              open={open()}
              onChange={(next) => open.set(next)}
              trigger={<Trigger text="Panel" />}
            >
              <Line title="开关">
                <Switch label="开关" on={on()} onChange={(next) => on.set(next)} />
              </Line>
            </Panel>
            <Button text="Dialog" onPress={() => void confirm({ title: "删除「晚上看」？", message: "里面的影片不会删除。", action: "删除" })} />
            <Button text="Toast" onPress={() => say("已添加到 晚上看", { icon: "check" })} />
            <Button text="Toast, action" onPress={() => say("从 42:10 继续", { action: { text: "从头播放", run: () => {} } })} />
            <Button text="Toast, bad" onPress={() => say("连不上服务器。检查地址和网络。", { bad: true })} />
          </View>
        </Block>
        <Block title="Field">
          <View class="max-w-96 gap-4">
            <Field label="名称" value={text()} placeholder="晚上看" hint="只有你看得到" onChange={(next) => text.set(next)} />
            <Field label="密码" secret value={text()} onChange={(next) => text.set(next)} />
            <Field label="地址" address value="nas.local" error="这个地址不完整。" onChange={() => {}} />
            <Search value={text()} placeholder="筛选" onChange={(next) => text.set(next)} />
          </View>
        </Block>
        <Block title="Control">
          <View class="max-w-[480px]">
            <Group title="Group" aside={<Button size="sm" icon="trash-2" text="全部清除" />}>
              <CardLine title="整行都能按的开关" note="打开之后" onPress={() => on.set(!on())}>
                <Switch label="开关" on={on()} onChange={(next) => on.set(next)} />
              </CardLine>
              <CardLine title="不能用的开关">
                <View class="flex-row gap-3">
                  <Each of={[false, true]}>{(on) => <Switch label="不能用的开关" on={on()} disabled onChange={() => {}} />}</Each>
                </View>
              </CardLine>
              <CardLine title="滑块">
                <Slider label="滑块" class="w-48" value={value()} min={0} max={1} onChange={(next) => value.set(next)} />
              </CardLine>
              <CardLine title="不能用的滑块">
                <Slider label="不能用的滑块" disabled class="w-48" value={0.4} min={0} max={1} onChange={() => {}} />
              </CardLine>
              <CardLine title="选择">
                <Choice
                  label="选择"
                  value={choice()}
                  of={[{ value: "a", text: "跟随系统" }, { value: "b", text: "浅色" }, { value: "c", text: "深色" }]}
                  onChange={(next) => choice.set(next)}
                />
              </CardLine>
              <CardLine title="五选一">
                <Choice
                  label="五选一"
                  value={many()}
                  of={[0.5, 1, 1.5, 2, 4].map((value) => ({ value, text: `${value}×` }))}
                  onChange={(next) => many.set(next)}
                />
              </CardLine>
            </Group>
          </View>
        </Block>
        <Block title="Row">
          <View class="-mx-2.5">
            <Row
              title="有右键菜单的"
              icon="folder"
              entries={() => [{ label: "播放", icon: "play", keys: "space" }, "-", { label: "删除", icon: "trash-2", danger: true }]}
              onPress={() => {}}
            />
            <Row title="正在播放的" icon="film" current onPress={() => {}}>
              <Cell width="w-16" end>1:05:33</Cell>
            </Row>
            <Row
              title="带画面的"
              note="剩余 23 分钟 · NAS"
              lead={<Thumb still={null} title="第 7 集" seen={0.4} />}
              onPress={() => {}}
            />
          </View>
        </Block>
        <Block title="Icon, Busy, Bars">
          <View class="flex-row items-center gap-4">
            <Icon name="cloud" /> <Icon name="film" class="tint-mark" /> <Icon name="cloud" class="tint-cloud" />
            <Busy />
            <Each of={[true, false]}>
              {(dance) => (
                <View class="h-9 w-16 items-center justify-center rounded-thumb bg-black/50">
                  <Bars dance={dance()} />
                </View>
              )}
            </Each>
          </View>
        </Block>
        <Block title="Empty, Failed, Waiting">
          <View class="sm:flex-row">
            <Empty icon="folder-open" title="这里没有视频" note="只列出视频和文件夹。" />
            <Failed error={{ code: "unreachable" }} onRetry={() => {}} />
            <Waiting />
          </View>
        </Block>
      </Scroll>
    </NavPage>
  );
}

/** What was left last, large, and the row it is chosen in. */
function Large(props: { film: CardProps; row: Omit<Parameters<typeof Strip<CardProps>>[0], "large"> }) {
  return (
    <View class="gap-4">
      <View class={INSET}>
        <Hero
          table={props.row.table}
          film={{ ...props.film, key: props.film.title }}
          head={t("library.begun")}
          action={t("action.resume")}
          onPlay={() => say(props.film.title, { icon: "play" })}
          onRestart={() => say(props.film.title, { icon: "rotate-ccw" })}
        />
      </View>
      <Strip {...props.row} />
    </View>
  );
}

/** A button whose icon changes with a press. */
function Turning(props: { kind?: ButtonKind; size: ButtonSize }) {
  const on = signal(false);
  return <Button {...props} icon={on() ? "pause" : "play"} label="changes" onPress={() => on.set(!on())} />;
}

function Block(props: { title: string; aside?: JSX.Element; wide?: boolean; children: JSX.Element }) {
  return (
    <View class="gap-3">
      <View class={`h-8 flex-row items-center ${INSET}`}>
        <Text class="flex-1 text-heading font-semibold">{props.title}</Text>
        {props.aside}
      </View>
      <View class={props.wide ? "" : `gap-3 ${INSET}`}>{props.children}</View>
    </View>
  );
}

mount(() => (
  <Window id="main">
    <View class="flex-1 bg-background text-body text-foreground">
      <NavStack state={nav} class="flex-1">
        {() => <Gallery />}
      </NavStack>
      <Questions />
      <Notices />
    </View>
  </Window>
));
