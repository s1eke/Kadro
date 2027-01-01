import { type InputRef, signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { t } from "nsh/i18n";
import { keyboardOn } from "../nav";
import { Button } from "./button";
import { Icon, type IconName } from "./icon";
import { TINT } from "./motion";

const BOX = `h-(--control) flex-row items-center gap-2 rounded-control border border-input bg-field focus-within:border-ring ${TINT}`;
const TEXT =
  "h-full min-w-0 flex-1 text-body text-foreground placeholder:text-muted-foreground caret-foreground selection:bg-input";

export interface FieldProps {
  label: string;
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  /** What it is for, below it. */
  hint?: string;
  /** What is wrong with it, in place of the hint. */
  error?: string | null;
  /** A password. */
  secret?: boolean;
  /** An address: no capitals, no corrections. */
  address?: boolean;
  autoFocus?: boolean;
  onSubmit?: () => void;
  testID?: string;
}

/** A line of text to fill in, with its name above. */
export function Field(props: FieldProps) {
  const shown = signal(false);
  return (
    <View class="gap-1.5">
      <Text class="text-label font-medium text-foreground">{props.label}</Text>
      <View class={`${BOX} pl-2.5 ${props.secret ? "pr-0.5" : "pr-2.5"} ${props.error ? "border-destructive" : ""}`}>
        <Input
          testID={props.testID}
          class={TEXT}
          value={props.value}
          placeholder={props.placeholder}
          masked={props.secret && !shown()}
          autoFocus={props.autoFocus}
          keyboardType={props.address ? "url" : "default"}
          autoCapitalize={props.address || props.secret ? "none" : "sentences"}
          autoCorrect={!props.address && !props.secret}
          accessibilityLabel={props.label}
          accessibilityState={{ invalid: !!props.error }}
          onChange={(event) => props.onChange(event.value)}
          onSubmit={() => props.onSubmit?.()}
        />
        <If when={props.secret}>
          <Button
            kind="ghost"
            size="sm"
            icon={shown() ? "eye-off" : "eye"}
            label={shown() ? t("field.hide") : t("field.show")}
            onPress={() => shown.set(!shown())}
          />
        </If>
      </View>
      <If when={props.error ?? props.hint}>
        {(text) => (
          <Text class={`text-label ${props.error ? "text-destructive" : "text-muted-foreground"}`}>{text()}</Text>
        )}
      </If>
    </View>
  );
}

/** For the list below a `Search`: with the keyboard up, the first tap on something in it counts, and pulling it puts
 * the keyboard away. */
export const FOUND = { keyboardShouldPersistTaps: "handled", keyboardDismissMode: "on-drag" } as const;

/** A field that narrows down what is below it. */
export function Search(props: {
  value: string;
  onChange: (value: string) => void;
  placeholder: string;
  icon?: IconName;
  class?: string;
  ref?: (input: InputRef) => void;
}) {
  return (
    <View class={`${BOX} pl-2.5 pr-0.5 ${props.class ?? ""}`}>
      <Icon name={props.icon ?? "search"} class="tint-muted-foreground" />
      <Input
        ref={(input) => props.ref?.(input)}
        class={TEXT}
        value={props.value}
        placeholder={props.placeholder}
        accessibilityLabel={props.placeholder}
        autoCapitalize="none"
        autoCorrect={false}
        returnKeyType="search"
        onFocus={() => keyboardOn()}
        onChange={(event) => props.onChange(event.value)}
      />
      <If when={props.value}>
        <Button kind="ghost" size="sm" icon="x" label={t("field.clear")} onPress={() => props.onChange("")} />
      </If>
    </View>
  );
}
