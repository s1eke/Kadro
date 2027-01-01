// Instead of the film: why it does not play, and what can be done about it.
import { openUrl, View } from "nsh";
import { t } from "nsh/i18n";
import { AppSettings } from "nsh/mobile";
import { readAddress, serverAt } from "../store/address";
import { serverAsk } from "../store/asks";
import { serverOf } from "../store/library";
import { ofGuest, ofServer } from "../store/words";
import { Button } from "../ui/button";
import { Failed } from "../ui/state";
import { extension, lines, remedy } from "./lacks";
import { at, following, jump } from "./queue";
import type { Session } from "./session";

export function Broken(props: { session: Session; code: string }) {
  const { session } = props;
  /** The server it is on, whose login may be what is wrong. */
  const server = () => {
    const item = session.item();
    return item && serverOf(item.place);
  };
  /** Nobody gave a login for it yet: where to add the server. */
  const locked = () => {
    const { kind, path } = session.item()?.place ?? {};
    return kind === "url" && !server() && !readAddress(path!)?.username ? serverAt(path!) : null;
  };
  const guest = () => !!locked() || server()?.user === "";
  /** What it would take to play it, when that is known to be missing. */
  const undecoded = () => {
    const { picture, sound } = session.lacking() ?? {};
    const formats = [picture, sound].filter((format) => !!format);
    if (formats.length === 0) return undefined;
    return lines(t("error.undecoded", { format: formats.join(" + ") }), remedy(session));
  };
  return (
    <View class="absolute inset-0 justify-center bg-background">
      <Failed
        title={session.rolling() ? t("player.brokeOff") : undefined}
        error={guest() ? ofGuest({ code: props.code }) : { code: props.code }}
        note={props.code === "unplayable" ? undecoded() : undefined}
        onRetry={session.retry}
      >
        <If when={props.code === "unauthorized" || props.code === "certificate" ? locked() : null}>
          {(address) => (
            <Button
              text={t("server.add")}
              icon="server"
              onPress={() => serverAsk.set({ address: address(), then: session.retry })}
            />
          )}
        </If>
        <If when={ofServer({ code: props.code }) ? server() : null}>
          {(server) => (
            <Button
              text={t("server.edit")}
              icon="server"
              onPress={() => serverAsk.set({ server: server(), then: session.retry })}
            />
          )}
        </If>
        <If when={props.code === "unplayable" ? extension(session) : null}>
          {(number) => (
            <Button
              icon="download"
              text={t("open.store")}
              onPress={() => void openUrl(`ms-windows-store://pdp/?ProductId=${number()}`)}
            />
          )}
        </If>
        <If when={props.code === "denied"}>
          <Button icon="settings" text={t("open.settings")} onPress={() => AppSettings.open()} />
        </If>
        <If when={following()}>
          <Button text={t("command.next")} icon="skip-forward" onPress={() => jump(at() + 1)} />
        </If>
      </Failed>
    </View>
  );
}
