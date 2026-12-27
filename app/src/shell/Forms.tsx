// The forms anything may open (`store/asks.ts`).
import { type SourceForm, Sources } from "kadro-native";
import { Clipboard, effect, linkedSignal, Text, untracked, View } from "nsh";
import { t } from "nsh/i18n";
import { open } from "../nav";
import { fromAddress, play } from "../player/queue";
import { isAddress, tidyAddress } from "../store/address";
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

function AddressForm() {
  const address = linkedSignal(() => (addressAsk(), ""));
  effect(() => {
    if (!addressAsk()) return;
    // Who opens this has most likely just copied one.
    void Clipboard.readText().then((text) => {
      const copied = text?.trim() ?? "";
      if (isAddress(copied) && !address()) address.set(copied);
    });
  });
  const good = () => isAddress(tidyAddress(address()));
  const done = () => {
    if (!good()) return;
    const item = fromAddress(tidyAddress(address()));
    // This empties the field.
    addressAsk.set(false);
    play([item]);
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
    if (!server) return { ...BLANK, address: serverAsk()?.address ?? "" };
    const { name, address, user, anyCertificate } = server;
    return { name, address, user, anyCertificate, password: null };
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
      const ask = serverAsk();
      const { id, name, remembered } = await Sources.save(form(), ask?.server?.id);
      serverAsk.set(null);
      if (!remembered) say(t("server.notRemembered"));
      else if (!ask?.server) say(t("server.added", { name }), { icon: "check" });
      if (ask?.then) ask.then();
      else if (!ask?.server) open({ name: "folder", place: { kind: "dav", source: id, path: "/" }, title: name });
    } catch (error) {
      if (!codeOf(error)) console.warn("the server was not saved", error);
      failed.set(error);
    } finally {
      busy.set(false);
    }
  };
  const errorAt = (codes: string[]) => (failed() && codes.includes(codeOf(failed()) ?? "") ? explain(failed()) : null);
  const withLogin = ["unauthorized", "forbidden", "passwordNeeded"];
  /** What is wrong with the login. */
  const refused = () =>
    codeOf(failed()) === "unauthorized" && !form().user ? explain({ code: "loginNeeded" }) : errorAt(withLogin);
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
        autoFocus={!old() && !serverAsk()?.address}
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
            autoFocus={!!serverAsk()?.address}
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
      <If when={refused()}>
        {(error) => <Text class="-mt-2 text-label text-destructive">{error()}</Text>}
      </If>
      <Field
        label={t("field.nameOptional")}
        value={form().name}
        onChange={(name) => set({ name })}
        onSubmit={() => void done()}
      />
      <Line
        title={t("server.anyCertificate")}
        note={t("server.anyCertificateNote")}
        onPress={() => set({ anyCertificate: !form().anyCertificate })}
      >
        <Switch
          label={t("server.anyCertificate")}
          on={form().anyCertificate}
          onChange={(anyCertificate) => set({ anyCertificate })}
        />
      </Line>
    </Dialog>
  );
}
