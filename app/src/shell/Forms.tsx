// The forms anything may open (`store/asks.ts`).
import { type SourceForm, Sources } from "kadro-native";
import { Clipboard, effect, linkedSignal, Text, untracked, View } from "nsh";
import { t } from "nsh/i18n";
import { open, root } from "../nav";
import { isAddress, plainAddress, splitLogin, tidyAddress } from "../store/address";
import { addressAsk, nameAsk, serverAsk } from "../store/asks";
import { isFolder, openAddress } from "../store/open";
import { addAddress } from "../store/playlists";
import { codeOf, explain, ofGuest } from "../store/words";
import { Choice, Line, Switch } from "../ui/control";
import { Dialog, useAsked } from "../ui/dialog";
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
  const asked = useAsked(nameAsk);
  const name = linkedSignal(() => asked()?.value ?? "");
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
      title={asked()?.title ?? ""}
      action={asked()?.action ?? ""}
      disabled={!name().trim()}
      onClose={() => answer(null)}
      onAction={done}
    >
      <Field label={t("field.name")} value={name()} autoFocus onChange={(text) => name.set(text)} onSubmit={done} />
    </Dialog>
  );
}

function AddressForm() {
  const asked = useAsked(addressAsk);
  const address = linkedSignal(() => (asked(), ""));
  const list = () => asked()?.list;
  effect(() => {
    if (!addressAsk()) return;
    // Who opens this has most likely just copied one.
    void Clipboard.readText().then((text) => {
      const copied = text?.trim() ?? "";
      if (isAddress(tidyAddress(copied)) && !address()) address.set(copied);
    });
  });
  const meant = () => tidyAddress(address());
  const good = () => isAddress(meant());
  const done = () => {
    if (!good()) return;
    const [to, wanted] = [list(), meant()];
    // This empties the field.
    addressAsk.set(null);
    if (to) void addAddress(to, wanted);
    else openAddress(wanted);
  };
  return (
    <Dialog
      open={!!addressAsk()}
      title={list() ? t("playlist.addAddress") : t("open.address")}
      message={t("open.addressNote")}
      action={list() ? t("action.add") : isFolder(meant()) ? t("action.open") : t("action.play")}
      disabled={!good()}
      onClose={() => addressAsk.set(null)}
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

/** What a server speaks: the scheme of its address, and for WebDAV any of the web's. */
type Speech = "smb" | "nfs" | "dav";

const SPEECHES: { value: Speech; text: string; example: string }[] = [
  { value: "smb", text: "SMB", example: "nas.local/films" },
  { value: "nfs", text: "NFS", example: "nas.local/volume1/films" },
  { value: "dav", text: "WebDAV", example: "https://nas.local/dav" },
];

/** What an address says of that. */
function speechOf(address: string): Speech | null {
  const scheme = /^([a-z]+):/i.exec(tidyAddress(address))?.[1]?.toLowerCase() ?? "";
  if (scheme === "smb" || scheme === "nfs") return scheme;
  return /^(?:https?|(?:web)?davs?)$/.test(scheme) ? "dav" : null;
}

const BLANK: SourceForm = { name: "", address: "", user: "", password: "", anyCertificate: false };

function ServerForm() {
  const asked = useAsked(serverAsk);
  // A password that is kept is not shown; left alone, it stays.
  const form = linkedSignal<SourceForm>(() => {
    const { server, address } = asked() ?? {};
    if (!server) return apart({ ...BLANK, address: plainAddress(address ?? "") });
    const { name, user, anyCertificate } = server;
    return { name, address: plainAddress(server.address), user, anyCertificate, password: user ? null : "" };
  });
  /** What it speaks when its address does not say so. */
  const chosen = linkedSignal<Speech>(() => (asked(), "smb"));
  const speech = () => speechOf(form().address) ?? chosen();
  const busy = linkedSignal(() => (asked(), false));
  const failed = linkedSignal<unknown>(() => (asked(), null));
  const set = (part: Partial<SourceForm>) => {
    failed.set(null);
    form.update((now) => ({ ...now, ...part }));
  };
  const choose = (next: Speech) => {
    const said = speechOf(form().address);
    // Numbers are no name, and a name is no number.
    if ((next === "nfs") !== (speech() === "nfs")) set({ user: "", password: "" });
    chosen.set(next);
    if (said && said !== next) {
      set({ address: plainAddress(tidyAddress(form().address)).replace(/^[^/]*:\/\//, "") });
    }
  };
  const old = () => asked()?.server;
  const done = async () => {
    if (!form().address.trim() || busy()) return;
    const told = apart({ ...form(), address: whole(form().address, speech()) });
    if (speech() === "nfs" && !/^(?:\d+(?::\d+)?)?$/.test(told.user.trim())) {
      return failed.set({ code: "numbers" });
    }
    busy.set(true);
    try {
      const ask = serverAsk();
      const { id, name, remembered } = await Sources.save(told, ask?.server?.id);
      serverAsk.set(null);
      if (!remembered) say(t("server.notRemembered"));
      else if (!ask?.server) say(t("server.added", { name }), { icon: "check" });
      if (ask?.then) {
        ask.then();
      } else if (!ask?.server) {
        root.popToRoot();
        open({ name: "folder", place: { kind: "server", source: id, path: "/" }, title: name });
      }
    } catch (error) {
      if (!codeOf(error)) console.warn("the server was not saved", error);
      failed.set(error);
      busy.set(false);
    }
  };
  const code = () => (failed() ? (codeOf(failed()) ?? "other") : null);
  /** What is wrong with the login. */
  const refused = () => {
    const now = code();
    if (!["unauthorized", "forbidden", "passwordNeeded", "numbers"].includes(now ?? "")) return null;
    return explain(form().user ? failed() : ofGuest(failed()));
  };
  /** What is wrong with the address, or behind it. */
  const wrong = () => {
    const now = code();
    if (!now || refused()) return null;
    if (now === "notFound") return t("server.noFolder");
    // Without a scheme it is taken for https, which many a server at home does not speak.
    const plain = speech() === "dav" && !speechOf(form().address);
    return now === "unreachable" && plain ? t("server.tryHttp") : explain(failed());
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
      <Choice label={t("server.protocol")} value={speech()} of={SPEECHES} onChange={choose} />
      <Field
        label={t("field.address")}
        placeholder={SPEECHES.find(({ value }) => value === speech())!.example}
        address
        autoFocus={!old() && !asked()?.address}
        value={form().address}
        hint={speech() === "dav" ? undefined : t("server.whole")}
        error={wrong()}
        onChange={(address) => set({ address })}
        onSubmit={() => void done()}
      />
      <If
        when={speech() !== "nfs"}
        else={
          <Field
            label={t("server.numbers")}
            address
            placeholder="1000:100"
            value={form().user}
            hint={t("server.numbersNote")}
            error={refused()}
            onChange={(user) => set({ user })}
            onSubmit={() => void done()}
          />
        }
      >
        <View class="gap-1.5">
          <View class="flex-row gap-3">
            <View class="min-w-0 flex-1">
              <Field
                label={t("field.user")}
                address
                autoFocus={!!asked()?.address || old()?.user === ""}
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
          <If when={refused()}>{(error) => <Text class="text-label text-destructive">{error()}</Text>}</If>
        </View>
      </If>
      <Field
        label={t("field.nameOptional")}
        value={form().name}
        onChange={(name) => set({ name })}
        onSubmit={() => void done()}
      />
      <If when={speech() === "dav"}>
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
      </If>
    </Dialog>
  );
}

/** The address of a server that speaks so, whatever of it was typed. */
function whole(address: string, speech: Speech): string {
  const typed = tidyAddress(address);
  // One of another kind is none for a server, which is said once it is tried.
  if (speech === "dav" || /^[a-z][a-z0-9+.-]*:\/\//i.test(typed)) return typed;
  return tidyAddress(`${speech}://${typed.replaceAll("\\", "/").replace(/^\/+/, "")}`);
}

/** Puts a login that is in the address where logins go. */
function apart(form: SourceForm): SourceForm {
  const login = splitLogin(form.address);
  if (!login) return form;
  const { address, user, password } = login;
  if (speechOf(address) !== "nfs") return { ...form, address, user, password };
  return { ...form, address, user: password ? `${user}:${password}` : user, password: "" };
}
