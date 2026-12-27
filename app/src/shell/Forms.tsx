// The forms anything may open (`store/asks.ts`).
import { type SourceForm, Sources } from "kadro-native";
import { Clipboard, effect, linkedSignal, Text, untracked, View } from "nsh";
import { t } from "nsh/i18n";
import { open } from "../nav";
import { play } from "../player/queue";
import { tidyAddress } from "../store/address";
import { addressAsk, nameAsk, serverAsk } from "../store/asks";
import { codeOf, explain } from "../store/words";
import { Line, Switch } from "../ui/control";
import { Dialog } from "../ui/dialog";
import { Field } from "../ui/field";
import { say } from "../ui/toast";

export function Forms() {
  return (
    <>
      <NameForm />
      <AddressForm />
      <ServerForm />
    </>
  );
}

function NameForm() {
  const name = linkedSignal(() => nameAsk()?.value ?? "");
  const answer = (value: string | null) => {
    const ask = untracked(nameAsk);
    if (!ask) return;
    nameAsk.set(null);
    ask.answer(value);
  };
  const done = () => {
    const value = name().trim();
    if (value) answer(value);
  };
  return (
    <Dialog
      open={!!nameAsk()}
      title={nameAsk()?.title ?? ""}
      action={nameAsk()?.action ?? ""}
      disabled={!name().trim()}
      onClose={() => answer(null)}
      onAction={done}
    >
      <Field label={t("field.name")} value={name()} autoFocus onChange={(text) => name.set(text)} onSubmit={done} />
    </Dialog>
  );
}

const ADDRESS = /^[a-z][a-z0-9+.-]*:\/\/\S+$/i;

function AddressForm() {
  const address = linkedSignal(() => (addressAsk(), ""));
  effect(() => {
    if (!addressAsk()) return;
    // Who opens this has most likely just copied one.
    void Clipboard.readText().then((text) => {
      const copied = text?.trim() ?? "";
      if (ADDRESS.test(copied) && !address()) address.set(copied);
    });
  });
  const good = () => ADDRESS.test(tidyAddress(address()));
  const done = () => {
    if (!good()) return;
    addressAsk.set(false);
    const path = tidyAddress(address());
    const name = decodeURIComponent(/([^/?#]+)(?:[?#].*)?$/.exec(path)?.[1] ?? path);
    play([{ place: { kind: "url", path }, title: name }]);
  };
  return (
    <Dialog
      open={addressAsk()}
      title={t("open.address")}
      message={t("open.addressNote")}
      action={t("action.play")}
      disabled={!good()}
      onClose={() => addressAsk.set(false)}
      onAction={done}
    >
      <Field
        label={t("field.address")}
        placeholder="https://example.com/film.mkv"
        address
        autoFocus
        value={address()}
        error={address().trim() && !good() ? t("error.address") : null}
        onChange={(text) => address.set(text)}
        onSubmit={done}
      />
    </Dialog>
  );
}

const BLANK: SourceForm = { name: "", address: "", user: "", password: "", anyCertificate: false };

function ServerForm() {
  // A password that is kept is not shown; left alone, it stays.
  const form = linkedSignal<SourceForm>(() => {
    const server = serverAsk()?.server;
    return server ? { ...server, password: null } : { ...BLANK };
  });
  const busy = linkedSignal(() => (serverAsk(), false));
  const failed = linkedSignal<unknown>(() => (serverAsk(), null));
  const set = (part: Partial<SourceForm>) => {
    failed.set(null);
    form.update((now) => ({ ...now, ...part }));
  };
  const old = () => serverAsk()?.server;
  const done = async () => {
    if (!form().address.trim() || busy()) return;
    set({ address: tidyAddress(form().address) });
    busy.set(true);
    try {
      const { id, name, remembered } = await Sources.save(form(), old()?.id);
      serverAsk.set(null);
      say(remembered ? t("server.added", { name }) : t("server.notRemembered"), { icon: "check" });
      open({ name: "folder", place: { kind: "dav", source: id, path: "/" }, title: name });
    } catch (error) {
      failed.set(error);
    } finally {
      busy.set(false);
    }
  };
  const errorAt = (codes: string[]) => (failed() && codes.includes(codeOf(failed()) ?? "") ? explain(failed()) : null);
  const withLogin = ["unauthorized", "forbidden", "passwordNeeded"];
  /** What is wrong with the address, or behind it. */
  const wrong = () => {
    const code = codeOf(failed());
    if (!failed() || withLogin.includes(code ?? "")) return null;
    // Without a scheme it is taken for https, which many a server at home does not speak.
    const plain = !/^[a-z]+:\/\//i.test(form().address.trim());
    return code === "unreachable" && plain ? t("server.tryHttp") : explain(failed());
  };
  return (
    <Dialog
      open={!!serverAsk()}
      title={old() ? t("server.edit") : t("server.add")}
      message={t("server.note")}
      action={old() ? t("action.save") : t("server.connect")}
      disabled={!form().address.trim()}
      busy={busy()}
      onClose={() => serverAsk.set(null)}
      onAction={() => void done()}
    >
      <Field
        label={t("field.address")}
        placeholder="https://nas.local/dav"
        address
        autoFocus={!old()}
        value={form().address}
        error={wrong()}
        onChange={(address) => set({ address })}
        onSubmit={() => void done()}
      />
      <View class="flex-row gap-3">
        <View class="min-w-0 flex-1">
          <Field
            label={t("field.user")}
            address
            value={form().user}
            onChange={(user) => set({ user })}
            onSubmit={() => void done()}
          />
        </View>
        <View class="min-w-0 flex-1">
          <Field
            label={t("field.password")}
            secret
            placeholder={form().password === null ? t("field.kept") : undefined}
            value={form().password ?? ""}
            onChange={(password) => set({ password })}
            onSubmit={() => void done()}
          />
        </View>
      </View>
      <If when={errorAt(withLogin)}>
        {(error) => <Text class="-mt-2 text-label text-destructive">{error()}</Text>}
      </If>
      <Field
        label={t("field.nameOptional")}
        value={form().name}
        onChange={(name) => set({ name })}
        onSubmit={() => void done()}
      />
      <Line title={t("server.anyCertificate")} note={t("server.anyCertificateNote")}>
        <Switch
          label={t("server.anyCertificate")}
          on={form().anyCertificate}
          onChange={(anyCertificate) => set({ anyCertificate })}
        />
      </Line>
    </Dialog>
  );
}
