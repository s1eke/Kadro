// Menus: the actions of a thing, as data, so that its button and its context
// menu offer the same. A popup where there is room, a sheet on phones.
import {
  type Align,
  type ContextMenuEvent,
  createMotion,
  type JSX,
  type Placement,
  platform,
  type Point,
  safeArea,
  signal,
  Text,
  View,
  type ViewRef,
} from "nsh";
import {
  ContextMenu as BaseContextMenu,
  Menu as BaseMenu,
  MenuItem,
  MenuSeparator,
  Submenu,
} from "nsh/base";
import { keyboardOn, roomy } from "../nav";
import { Icon, type IconName } from "./icon";
import { Keys } from "./keys";
import { ARRIVES, COME, exchange, GONE, SMALLER, TINT } from "./motion";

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

const ROW = `group h-(--control) flex-row items-center gap-2.5 rounded-control px-2.5 hover:bg-accent focus:bg-accent active:bg-press aria-expanded:bg-accent disabled:opacity-45 ${TINT}`;

/** What menus, panels, dialogs and messages lie on: one ground, one edge and one shadow. */
export const SURFACE =
  "rounded-panel border border-border bg-popover shadow-[0_12px_32px_var(--umbra),0_2px_6px_var(--umbra)]";

/**
 * Whether the system can blur what moves under a view. Linux cannot. On Android 12 NSH 0.11.1 shows what was there first
 * for good: a bar stayed dark after a film, over a light page.
 */
const BLURS = platform.os === "android" ? Number(platform.version) >= 33 : platform.os !== "linux";
/** What floats over things that move lets them through there. */
const BLURRED = BLURS ? "backdrop-blur-xl" : "";
/** A large one is opaque elsewhere. */
export const GLASS = BLURRED ? `bg-popover/80 ${BLURRED}` : "bg-popover";
/** A small one on a film, where nothing darkens that, can be read on white all the same. On a dark one its edge shows. */
export const SHADE = `border border-white/15 bg-shade ${BLURRED}`;

/** What stands in for them on phones. On a tablet it is no wider than a hand. */
export const SHEET = "mx-auto w-full max-w-[560px] rounded-t-panel bg-popover";

/** How what pops up at its button comes and goes. */
export const POPUP = { popupStartingClass: SMALLER, popupEndingClass: GONE, margin: 8, offset: 6 };

/** What pops up grows out of its corner at the button, on the other side too where only that one had room. */
export function useCorner(wanted: () => { placement: Placement; align: Align }) {
  const went = signal<Placement | null>(null);
  return {
    corner: () => {
      const { placement, align } = wanted();
      const edge = (went() ?? placement) === "top" ? "origin-bottom" : "origin-top";
      return `${COME} ${align === "center" ? edge : `${edge}-${align === "start" ? "left" : "right"}`}`;
    },
    onPosition: ({ placement }: { placement: Placement }) => went.set(placement),
  };
}

/** With room around its entries for its corners to be round along with theirs. */
const menuClass = (corner: string) =>
  roomy() ? `min-w-52 max-w-80 ${platform.desktop ? "p-2" : "p-2.5"} ${SURFACE} ${corner}` : `p-2.5 ${SHEET}`;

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

/** An action with a menu of its own: beside it, or in a sheet in the place of the entries around it. */
function More(props: { action: Action; entries: () => Entry[] }) {
  // Of a sheet. A popup sees to itself.
  const open = signal(false);
  const row = createMotion();
  return (
    <Submenu
      offset={2}
      open={roomy() ? undefined : open()}
      onOpenChange={(event) => {
        // With the whole menu it goes as it is.
        if (roomy() || (!event.open && event.reason !== "cancel")) return;
        exchange();
        // It was the head of its own entries, and is a row among others again.
        if (!event.open) row.play(ARRIVES);
        open.set(event.open);
      }}
      trigger={
        <MenuItem class={ROW} disabled={props.action.disabled}>
          <View class="min-w-0 grow flex-row items-center gap-2.5" style={{ opacity: row.opacity }}>
            <Face action={props.action} />
          </View>
        </MenuItem>
      }
      back={
        <View class={ROW}>
          <Icon name="chevron-left" class="tint-muted-foreground" />
          <Text class="text-body font-medium text-popover-foreground">{props.action.label}</Text>
        </View>
      }
    >
      <Entries of={props.entries()} />
    </Submenu>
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
        if (action === "-") return <MenuSeparator class="mx-2.5 my-1.5 h-px bg-line" />;
        if (action.more) return <More action={action} entries={action.more} />;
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
            // Once the keyboard is back where it was: there a dialog returns it to when it closes.
            onSelect={() => setTimeout(() => action.run?.())}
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
  onOpen?: (open: boolean) => void;
}) {
  const placement = () => props.placement ?? "bottom";
  const align = () => props.align ?? "start";
  const { corner, onPosition } = useCorner(() => ({ placement: placement(), align: align() }));
  return (
    <BaseMenu
      {...POPUP}
      presentation={roomy() ? "popover" : "sheet"}
      popupClass={menuClass(corner())}
      popupStyle={aboveBar(12)}
      backdropClass="bg-scrim"
      class={props.class}
      placement={placement()}
      align={align()}
      onPosition={onPosition}
      onOpenChange={({ open }) => props.onOpen?.(open)}
      trigger={props.trigger}
    >
      <Entries of={props.entries()} />
    </BaseMenu>
  );
}

let close: (() => void) | undefined;
/** Closes the menu that a held finger opened: it goes on, and pulls what it is on. */
export function makeWay() {
  close?.();
  close = undefined;
}

/** What a secondary click on its content, or a finger held on it, opens. */
export function ContextMenu(props: {
  entries: () => Entry[];
  /** It lies over all of what it is in, and so does its content. */
  fill?: boolean;
  disabled?: boolean;
  /** What it is about. It has the keyboard again after a menu that a key opened. */
  of?: () => ViewRef | undefined;
  children: JSX.Element;
}) {
  // By a key or a finger. That is NSH's own menu, below the content or the finger.
  const asked = signal(false);
  return (
    <BaseContextMenu
      {...POPUP}
      presentation={roomy() ? "popover" : "sheet"}
      popupClass={menuClass(`${COME} origin-top-left`)}
      popupStyle={aboveBar(12)}
      backdropClass="bg-scrim"
      class={props.fill ? "absolute inset-0" : undefined}
      disabled={props.disabled}
      open={asked()}
      onOpenChange={({ open, reason }) => {
        asked.set(open);
        close = open ? () => asked.set(false) : undefined;
        if (platform.desktop && (reason === "cancel" || reason === "select")) props.of?.()?.focus();
      }}
      trigger={
        platform.desktop ? (
          <View class={props.fill ? "grow" : ""}>
            <Clicked {...props} onKey={() => asked.set(true)} />
          </View>
        ) : (
          props.children
        )
      }
    >
      <Entries of={props.entries()} />
    </BaseContextMenu>
  );
}

/** NSH opens a context menu below the pointer or above it, and cuts it short where neither has room for all of it.
 * This one opens beside the pointer, and as much higher as it has to be. */
function Clicked(props: Parameters<typeof ContextMenu>[0] & { onKey: () => void }) {
  const at = signal<Point | null>(null);
  const open = signal(false);
  /** Where the pointer is in the window, and from there in the menu: it grows out of that point. */
  let click: Point = { x: 0, y: 0 };
  const origin = signal<[number, number]>([0, 0]);
  const show = ({ position, pagePosition, pointerType }: ContextMenuEvent) => {
    if (pointerType === null) return props.onKey();
    if (props.of) keyboardOn(props.of());
    click = pagePosition;
    at.set(position);
    open.set(true);
  };
  return (
    <View class={props.fill ? "grow" : ""} onContextMenu={props.disabled ? undefined : show}>
      {props.children}
      <If when={at()}>
        {(point) => (
          <BaseMenu
            {...POPUP}
            presentation="popover"
            popupClass={menuClass(COME)}
            popupStyle={{ transformOrigin: origin() }}
            onPosition={({ bounds }) => origin.set([click.x - bounds.origin.x, click.y - bounds.origin.y])}
            class="absolute left-0 top-0"
            placement="right"
            open={open()}
            // Another click of that kind moves it at once.
            closeOnPressOutside={false}
            onCancel={() => open.set(false)}
            onOpenChange={(event) => open.set(event.open)}
            onClose={() => !open() && at.set(null)}
            trigger={<View class="absolute size-0" style={{ left: point().x, top: point().y }} />}
          >
            <Entries of={props.entries()} />
          </BaseMenu>
        )}
      </If>
    </View>
  );
}
