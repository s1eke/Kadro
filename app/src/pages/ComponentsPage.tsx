import { type JSX, Scroll, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Button, type ButtonKind, Trigger } from "../ui/button";
import { Busy } from "../ui/busy";
import { Choice, Line, Slider, Switch } from "../ui/control";
import { confirm } from "../ui/dialog";
import { Field, Search } from "../ui/field";
import { type FrameProps, Leader } from "../ui/film";
import { Icon } from "../ui/icon";
import { Menu } from "../ui/menu";
import { INSET, Page } from "../ui/page";
import { Panel } from "../ui/panel";
import { Cell, Row, Thumb } from "../ui/row";
import { Empty, Failed, Waiting } from "../ui/state";
import { useStrip } from "../ui/strip";
import { say } from "../ui/toast";

const KINDS: ButtonKind[] = ["primary", "secondary", "ghost", "danger"];

const FRAMES: (FrameProps & { key: string })[] = [
  { key: "a", still: null, mark: "1", title: "第 1 集", note: "剩余 23 分钟", time: "00:42:10", length: "1:05:33", seen: 0.64 },
  { key: "b", still: null, mark: "花", title: "花样年华", note: "1 小时 38 分钟", length: "1:38:20", remote: true },
  { key: "c", still: undefined, loading: true, mark: "12", title: "第 12 集", note: "24 分钟", length: "24:10" },
  { key: "d", still: null, mark: "T", title: "The Third Man (1949) 1080p BluRay x265 10bit FLAC 1.0", note: "看完了", time: "1:44:09", length: "1:44:09", finished: true },
];

/** Every component of `src/ui/` in every kind, size and state. */
export function ComponentsPage() {
  const on = signal(true);
  const open = signal(false);
  const value = signal(0.4);
  const text = signal("");
  const choice = signal<"a" | "b" | "c">("a");
  const { Strip, Buttons } = useStrip();
  return (
    <Page title={t("components.title")} testID="components">
      <Scroll class="flex-1" contentClass="gap-8 pb-12">
        <Block title="Film" aside={<Buttons />} wide>
          <Strip each={FRAMES} keyOf={(frame) => frame.key} shotOf={(frame) => frame} />
        </Block>
        <Block title="Button">
          <Each of={["md", "sm"] as const}>
            {(size) => (
              <View class="flex-row flex-wrap items-center gap-2">
                <Each of={KINDS}>{(kind) => <Button kind={kind()} size={size()} text={kind()} />}</Each>
                <Each of={KINDS}>{(kind) => <Button kind={kind()} size={size()} icon="play" text="disabled" disabled />}</Each>
                <Each of={KINDS}>
                  {(kind) => <Button kind={kind()} size={size()} icon="gauge" label={kind()} keys="mod+k" />}
                </Each>
                <Button size={size()} kind="ghost" icon="repeat" label="on" on />
              </View>
            )}
          </Each>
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
            <Line title="开关" note="打开之后">
              <Switch label="开关" on={on()} onChange={(next) => on.set(next)} />
            </Line>
            <Line title="不能用的开关">
              <Switch label="不能用的开关" on disabled onChange={() => {}} />
            </Line>
            <Line title="滑块">
              <Slider label="滑块" class="w-48" value={value()} min={0} max={1} onChange={(next) => value.set(next)} />
            </Line>
            <Line title="选择">
              <Choice
                label="选择"
                value={choice()}
                of={[{ value: "a", text: "跟随系统" }, { value: "b", text: "浅色" }, { value: "c", text: "深色" }]}
                onChange={(next) => choice.set(next)}
              />
            </Line>
          </View>
        </Block>
        <Block title="Row">
          <View class="-mx-2.5">
            <Row title="剧集" icon="folder" onPress={() => {}} />
            <Row title="正在播放的" icon="film" current onPress={() => {}}>
              <Cell width="w-16" end>1:05:33</Cell>
            </Row>
            <Row
              title="带画面的"
              note="剩余 23 分钟 · NAS"
              lead={<Thumb still={null} mark="7" seen={0.4} />}
              onPress={() => {}}
            />
          </View>
        </Block>
        <Block title="Icon, Busy, Leader">
          <View class="flex-row items-center gap-4">
            <Icon name="cloud" /> <Icon name="film" class="tint-mark" /> <Icon name="cloud" class="tint-cloud" />
            <Busy />
            <Leader mark="3" sweeping class="h-[72px] w-32 rounded-frame" />
          </View>
        </Block>
        <Block title="Empty, Failed, Waiting">
          <View class="flex-row flex-wrap">
            <Empty mark="0" title="这里没有视频" note="只列出视频和文件夹。" />
            <Failed error={{ code: "unreachable" }} onRetry={() => {}} />
            <Waiting />
          </View>
        </Block>
      </Scroll>
    </Page>
  );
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
