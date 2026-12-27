// Menus: the actions of a thing, as data, so that its button and its context
// menu offer the same. A popup where there is room, a sheet on phones.
import { type JSX, platform, safeArea, Text, View } from "nsh";
import {
  ContextMenu as BaseContextMenu,
  Menu as BaseMenu,
  MenuItem,
  MenuSeparator,
  Submenu,
} from "nsh/base";
import { roomy } from "../nav";
import { Icon, type IconName } from "./icon";
import { Keys } from "./keys";

export interface Action {
  label: string;
  icon?: IconName;
  /** Its shortcut, as `keymap` spells it. */
  keys?: string;
  /** Among choices: whether it is the one taken. With an icon it is a thing of its own, turned on or off. */
  checked?: boolean;
  danger?: boolean;
  disabled?: boolean;
  run?: () => void;
  /** It opens a menu of its own. */
  more?: () => Entry[];
}

/** An action, or a line between groups of them. What is false is left out. */
export type Entry = Action | "-" | false | null | undefined;

const ROW =
  "group h-(--control) flex-row items-center gap-2.5 rounded-control px-2.5 hover:bg-accent focus:bg-accent active:bg-press aria-expanded:bg-accent disabled:opacity-45";

/** What menus, panels and dialogs lie on. */
export const SURFACE = "border border-border bg-popover shadow-xl";

/** What stands in for them on phones. On a tablet it is no wider than a hand. */
export const SHEET = "mx-auto w-full max-w-[560px] rounded-t-panel bg-popover";

/** How what pops up at its button comes and goes. */
export const POPUP = {
  popupStartingClass: "opacity-0 -translate-y-1",
  popupEndingClass: "opacity-0 duration-100",
  margin: 8,
  offset: 4,
};

const menuClass = () =>
  roomy()
    ? `min-w-48 max-w-80 rounded-panel ${platform.desktop ? "p-1" : "p-1.5"} ${SURFACE} transition duration-150 ease-settle`
    : `p-2 ${SHEET}`;

/** A sheet is outside of any page, so no `env()` tells it what the system keeps for itself at the bottom. */
export const aboveBar = (least: number) =>
  roomy() ? undefined : { paddingBottom: Math.max(safeArea().bottom + 4, least) };

function Face(props: { action: Action }) {
  return (
    <>
      <If when={props.action.icon}>
        {(name) => (
          <Icon name={name()} class="tint-muted-foreground group-data-destructive:tint-destructive" />
        )}
      </If>
      <Text class="line-clamp-1 shrink grow text-body text-popover-foreground group-data-destructive:text-destructive">
        {props.action.label}
      </Text>
      <If when={platform.desktop ? props.action.keys : null}>{(keys) => <Keys keys={keys()} />}</If>
      <If when={props.action.icon ? props.action.checked : null}>
        <Icon name="check" class="size-4" />
      </If>
      <If when={props.action.more}>
        <Icon name="chevron-right" class="size-3.5 tint-muted-foreground" />
      </If>
    </>
  );
}

function Entries(props: { of: Entry[] }) {
  const entries = () => props.of.filter((entry): entry is Action | "-" => !!entry);
  // A line needs something on both of its sides.
  const kept = () =>
    entries().filter((entry, at, all) => entry !== "-" || (at > 0 && at < all.length - 1 && all[at - 1] !== "-"));
  return (
    <Each of={kept()} key={(entry) => (entry === "-" ? undefined : entry.label)}>
      {(entry) => {
        const action = entry();
        if (action === "-") return <MenuSeparator class="mx-2.5 my-1 h-px bg-line" />;
        if (action.more) {
          return (
            <Submenu
              offset={2}
              trigger={
                <MenuItem class={ROW} disabled={action.disabled}>
                  <Face action={action} />
                </MenuItem>
              }
              back={
                <View class={ROW}>
                  <Icon name="chevron-left" class="tint-muted-foreground" />
                  <Text class="text-body font-medium text-popover-foreground">{action.label}</Text>
                </View>
              }
            >
              <Entries of={action.more()} />
            </Submenu>
          );
        }
        const choice = action.checked !== undefined && !action.icon;
        return (
          <MenuItem
            class={ROW}
            disabled={action.disabled}
            destructive={action.danger}
            checked={action.checked}
            role={action.checked === undefined ? undefined : choice ? "menuitemradio" : "menuitemcheckbox"}
            indicatorClass="w-4 opacity-0 checked:opacity-100"
            indicator={choice ? <Icon name="check" class="size-4" /> : undefined}
            onSelect={() => action.run?.()}
          >
            <Face action={action} />
          </MenuItem>
        );
      }}
    </Each>
  );
}

/** A menu its trigger opens (`Trigger`, from `./button`). */
export function Menu(props: {
  trigger: JSX.Element;
  entries: () => Entry[];
  align?: "start" | "center" | "end";
  placement?: "top" | "bottom";
  class?: string;
}) {
  return (
    <BaseMenu
      {...POPUP}
      presentation={roomy() ? "popover" : "sheet"}
      popupClass={menuClass()}
      popupStyle={aboveBar(12)}
      backdropClass="bg-scrim"
      class={props.class}
      placement={props.placement ?? "bottom"}
      align={props.align ?? "start"}
      trigger={props.trigger}
    >
      <Entries of={props.entries()} />
    </BaseMenu>
  );
}

/** What a secondary click on its content, or a finger held on it, opens. */
export function ContextMenu(props: {
  entries: () => Entry[];
  class?: string;
  disabled?: boolean;
  children: JSX.Element;
}) {
  return (
    <BaseContextMenu
      {...POPUP}
      presentation={roomy() ? "popover" : "sheet"}
      popupClass={menuClass()}
      popupStyle={aboveBar(12)}
      backdropClass="bg-scrim"
      class={props.class}
      disabled={props.disabled}
      trigger={props.children}
    >
      <Entries of={props.entries()} />
    </BaseContextMenu>
  );
}
