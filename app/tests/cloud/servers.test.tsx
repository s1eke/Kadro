// Servers, from the form to their films. `tools/test.sh` starts the two of them, with the sample films on both:
// one is open to everybody, the other wants a login.
import { describe, expect, open, test } from "nsh/test";

const FREE = "http://127.0.0.1:18391";
const LOCKED = "http://127.0.0.1:18392";

async function start() {
  const app = await open("../../App.tsx", { platform: "linux", width: 1180, height: 760, locale: "en-US" });
  await app.waitFor("id:library");
  return app;
}

async function added(address: string, name: string, login = false) {
  const app = await start();
  await app.press("role:button[Add server] >> nth=0");
  await app.type("label:Address", address);
  await app.type("label:Name (optional)", name);
  if (login) {
    await app.type("label:User name", "kadro");
    await app.type("label:Password", "sesame");
  }
  await app.press("Connect");
  await app.waitFor(`Added ${name}`, { timeout: 20_000 });
  await app.waitFor("Harbour (2019)");
  return app;
}

describe("a server", () => {
  test("that wants a login says so, and lets in who has it", async () => {
    const app = await start();
    await app.press("role:button[Add server] >> nth=0");
    await app.type("label:Address", LOCKED);
    await app.press("Connect");
    await app.waitFor("It takes a user name and a password.", { timeout: 20_000 });
    await app.type("label:User name", "kadro");
    await app.type("label:Password", "open");
    await app.press("Connect");
    await app.waitFor("The user name or password is wrong.", { timeout: 20_000 });
    await app.clear("label:Password");
    await app.type("label:Password", "sesame");
    await app.press("Connect");
    await app.waitFor("Harbour (2019)", { timeout: 20_000 });
    // Folders before films.
    expect(app.texts().indexOf("Lighthouse")).toBeLessThan(app.texts().indexOf("Harbour (2019)"));
  });

  test("shows its folders, and plays one as a queue", async () => {
    const app = await added(LOCKED, "Attic", true);
    await app.press("Lighthouse");
    await app.waitFor("Lighthouse E10");
    expect(app.texts()).not.toContain("notes.txt");
    await app.press("Play all");
    await app.waitFor("1/4");
    await app.keyboard.press("escape");
    await app.waitFor("id:folder");
  });

  test("shows its films side by side, as one piece of film", async () => {
    const app = await added(FREE, "Shelf");
    await app.press("label:Show pictures");
    await app.press("Lighthouse");
    await app.waitFor("Lighthouse E10");
    const [first, second] = ["E01", "E02"].map((mark) => app.layout(`role:button[/${mark}/]`)!);
    expect(second!.y).toBe(first!.y);
    expect(second!.x - first!.x).toBe(first!.width);
  });

  test("opens the addresses of its films, and can be added from one that is locked", async () => {
    const app = await start();
    const openAddress = async (address: string) => {
      await app.keyboard.press("mod+u");
      await app.type("label:Address", address);
      await app.press("role:button[Play]");
      await app.waitFor("id:player");
    };
    await openAddress(`${LOCKED}/Lighthouse/Lighthouse%20E01.mkv`);
    await app.waitFor("It takes a user name and a password.", { timeout: 20_000 });
    await app.press("role:button[Add server]");
    expect(app.value("label:Address")).toBe(`${LOCKED}/Lighthouse/`);
    await app.type("label:User name", "kadro");
    await app.type("label:Password", "sesame");
    await app.press("Connect");
    // It plays: this address, and any other one on that server.
    await app.waitFor("It takes a user name and a password.", { state: "gone", timeout: 20_000 });
    await app.keyboard.press("escape");
    await openAddress(`${LOCKED.replace("http", "webdav")}/Lighthouse/Lighthouse%20E02.mkv`);
    await app.waitFor("Lighthouse E02");
    // How fast it comes in.
    await app.waitUntil(() => app.texts().some((text) => text.endsWith("B/s")), { timeout: 20_000 });
  });

  test("is asked which subtitles lie beside the address of a film", async () => {
    const app = await start();
    await app.keyboard.press("mod+u");
    await app.type("label:Address", `${FREE}/Lighthouse/Lighthouse%20E01.mkv`);
    await app.press("role:button[Play]");
    await app.waitFor("id:player");
    await app.press("id:subtitles-open");
    // Only what is there, not every name it could have.
    await app.waitFor("role:radio[English]", { timeout: 20_000 });
    expect(app.accessibility("role:radio[English]")?.checked).toBe("true");
    expect(app.texts().filter((text) => /\.(srt|ass|vtt)$/.test(text))).toEqual(["Lighthouse E01.en.srt"]);
  });

  test("can be changed, and removed after a question", async () => {
    const app = await added(FREE, "Attic");
    const edit = async () => {
      await app.rightClick("role:link[Attic]");
      await app.press("role:menuitem[Edit server]");
      await app.waitFor("label:Password");
    };
    await edit();
    await app.clear("label:Address");
    await app.type("label:Address", LOCKED);
    await app.press("role:button[Save]");
    await app.waitFor("It takes a user name and a password.", { timeout: 20_000 });
    await app.type("label:User name", "kadro");
    await app.type("label:Password", "sesame");
    await app.press("role:button[Save]");
    await app.waitFor("label:Password", { state: "gone", timeout: 20_000 });
    await app.waitFor("Harbour (2019)");
    // The password it has now is kept while something else changes.
    await edit();
    await app.clear("label:Name (optional)");
    await app.type("label:Name (optional)", "Cellar");
    await app.press("role:button[Save]");
    await app.waitFor("role:link[Cellar]", { timeout: 20_000 });
    await app.waitFor("Harbour (2019)");
    await app.rightClick("role:link[Cellar]");
    await app.press("role:menuitem[Remove server]");
    await app.waitFor("Remove “Cellar”?");
    await app.press("role:button[Remove]");
    await app.waitFor("role:link[Cellar]", { state: "gone" });
    await app.waitFor("id:library");
  });
});
