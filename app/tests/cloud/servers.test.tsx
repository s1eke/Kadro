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
    await app.waitFor("The user name or password is wrong.", { timeout: 20_000 });
    await app.type("label:User name", "kadro");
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
    await app.waitFor("The user name or password is wrong.", { timeout: 20_000 });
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
