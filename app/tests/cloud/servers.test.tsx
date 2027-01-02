// Servers, from the form to their films. `tools/test.sh` starts them, with the sample films on each: one is open to
// everybody, another wants a login, and one shares them over NFS.
import { type App, describe, expect, open, test } from "nsh/test";

const FREE = "http://127.0.0.1:18391";
const LOCKED = "http://127.0.0.1:18392";
const SHARED = "127.0.0.1:18394";
/** With films that have nothing in them. */
const EMPTY = "http://127.0.0.1:18393";
/** With such films in 40 folders. It takes its time for each of these. */
const MANY = "http://127.0.0.1:18396";

async function start(entry = "../../App.tsx") {
  const app = await open(entry, { platform: "linux", width: 1180, height: 760, locale: "en-US" });
  await app.waitFor("id:library");
  return app;
}

async function added(address: string, name: string, login = false, film = "Harbour (2019)") {
  const app = await start();
  await add(app, address, name, login, film);
  return app;
}

async function add(app: App, address: string, name: string, login = false, film = "Harbour (2019)") {
  await app.press("role:button[Add server] >> nth=0");
  await app.type("label:Address", address);
  await app.type("label:Name (optional)", name);
  if (login) {
    await app.type("label:User name", "kadro");
    await app.type("label:Password", "sesame");
  }
  await app.press("Connect");
  await app.waitFor(`Added ${name}`, { timeout: 20_000 });
  await app.waitFor(film);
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

  test("shows what came while the user was elsewhere", async () => {
    const errand = await open("../parts/errand.tsx", { network: "live", platform: "linux" });
    await errand.press("label:Take it away");
    await errand.waitFor("DELETE");
    const app = await added(EMPTY, "Drawer", false, "Long");
    expect(app.shows("Short")).toBe(false);
    await app.setLifecycle("inactive");
    await errand.press("label:Bring it back");
    await errand.waitFor("PUT");
    await app.wait(1200);
    expect(app.shows("Short")).toBe(false);
    await app.setLifecycle("active");
    await app.waitFor("Short");
  });

  test("shows its films side by side, on columns that fill the page", async () => {
    const app = await added(FREE, "Shelf");
    await app.press("Lighthouse");
    await app.waitFor("Lighthouse E10");
    const films = () => ["E01", "E02", "E03", "E10"].map((mark) => app.layout(`role:button[/${mark}/]`)!);
    const cards = films();
    const end = ({ x, width }: (typeof cards)[number]) => x + width;
    expect(cards.map(({ y }) => y)).toEqual(cards.map(() => cards[0]!.y));
    expect(cards.slice(1).map(({ x }, before) => x - end(cards[before]!))).toEqual([16, 16, 16]);
    // The last of them ends where the tools above them do.
    expect(end(cards[3]!)).toBe(end(app.layout("role:button[Play all]")!));
    // Or one below the other, for who wants a list.
    await app.press("label:Show as a list");
    await app.waitUntil(() => new Set(films().map(({ x }) => x)).size === 1);
    expect(new Set(films().map(({ y }) => y)).size).toBe(4);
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

describe("shared folders", () => {
  const NUMBERS = "label:User and group number (optional)";

  test("are all there for who knows the name of the server", async () => {
    const app = await start();
    await app.press("role:button[Add server] >> nth=0");
    await app.press("role:radio[NFS]");
    expect(app.shows("label:Password")).toBe(false);
    await app.type("label:Address", SHARED);
    await app.type(NUMBERS, "kadro");
    await app.press("Connect");
    await app.waitFor("This takes numbers, such as 1000:100.");
    await app.clear(NUMBERS);
    await app.type(NUMBERS, "1000:100");
    await app.press("Connect");
    await app.waitFor("Added 127.0.0.1", { timeout: 20_000 });
    await app.press("films");
    await app.press("Lighthouse");
    await app.waitFor("Lighthouse E10");
    await app.press("Play all");
    await app.waitFor("1/4");
    await app.waitUntil(() => app.texts().some((text) => text.endsWith("B/s")), { timeout: 20_000 });
    await app.press("id:subtitles-open");
    await app.waitFor("role:radio[English]", { timeout: 20_000 });
  });

  test("tell by their address how to get to them", async () => {
    const app = await start();
    await app.press("role:button[Add server] >> nth=0");
    const speaks = async (address: string) => {
      await app.clear("label:Address");
      await app.type("label:Address", address);
      const all = ["SMB", "NFS", "WebDAV"];
      return all.filter((name) => app.accessibility(`role:radio[${name}]`)?.checked === "true").join();
    };
    expect(await speaks("nas/films")).toBe("SMB");
    expect(await speaks("nfs://nas/films")).toBe("NFS");
    expect(await speaks("\\\\nas\\films")).toBe("SMB");
    expect(await speaks("https://nas/films")).toBe("WebDAV");
    // What contradicts the choice goes.
    await app.press("role:radio[SMB]");
    expect(app.value("label:Address")).toBe("nas/films");
    expect(app.accessibility("role:radio[SMB]")?.checked).toBe("true");
  });

  test("open from an address, once their server is added", async () => {
    const app = await start();
    const openAddress = async () => {
      await app.keyboard.press("mod+u");
      await app.clear("label:Address");
      await app.type("label:Address", `nfs://${SHARED}/films/Lighthouse`);
      await app.submit("label:Address");
    };
    await openAddress();
    await app.waitFor("label:Name (optional)");
    expect(app.value("label:Address")).toBe(`nfs://${SHARED}/films/Lighthouse`);
    await app.press("Connect");
    // It is called what the folder is called.
    await app.waitFor("Added Lighthouse", { timeout: 20_000 });
    await app.waitFor("Lighthouse E10");
    await app.press("role:link[Library]");
    await app.waitFor("id:library");
    await openAddress();
    await app.waitFor("Lighthouse E10", { timeout: 20_000 });
  });
});

describe("a folder on a server", () => {
  test("stays at hand beside it", async () => {
    const app = await added(FREE, "Attic");
    await app.rightClick("Lighthouse");
    await app.press("role:menuitem[Keep in the sidebar]");
    // The one in the sidebar: the page's own way here has it too.
    const server = "role:link[Attic] >> nth=0";
    const way = "role:link[Lighthouse, Attic]";
    await app.press("role:link[Library]");
    await app.press(way);
    await app.waitFor("Lighthouse E10");
    expect(app.accessibility(way)?.selected).toBe(true);
    expect(app.accessibility(server)?.selected).toBe(false);
    await app.press("role:button[Remove from the sidebar]");
    await app.waitFor(way, { state: "gone" });
    // Its page is still there, and has it back with a press.
    await app.press("role:button[Keep in the sidebar]");
    await app.waitFor(way);
    // It goes with its server.
    await app.rightClick(server);
    await app.press("role:menuitem[Remove server]");
    await app.press("role:button[Remove]");
    await app.waitFor(way, { state: "gone" });
  });
});

describe("all the videos on a server", () => {
  const ALL = "label:Show all videos";

  test("are shown like those of a folder here, as long as the server is there", async () => {
    const app = await added(FREE, "Attic");
    await app.press(ALL);
    await app.waitFor("Lighthouse E10");
    expect(app.shows("Harbour (2019)")).toBe(true);
    expect(app.texts("id:folder")[0]).toMatch(/Lighthouse E02\s*Lighthouse · [\d.]+\skB/);
    await app.press("role:link[Library]");
    await app.press("role:link[Attic]");
    await app.waitFor("Lighthouse E10");
    await app.rightClick("role:link[Attic]");
    await app.press("role:menuitem[Remove server]");
    await app.press("role:button[Remove]");
    await app.waitFor("id:library");
    // Another one in its place has nothing of it.
    await add(app, LOCKED, "Cellar", true);
    expect([app.shows(ALL), app.shows("Lighthouse E10")]).toEqual([true, false]);
  });

  test("are those of all that it shares", async () => {
    const app = await added(`nfs://${SHARED}`, "Nas", false, "films");
    await app.press(ALL);
    await app.waitFor("Lighthouse E10");
    expect(app.texts("id:folder")[0]).toMatch(/Lighthouse E02\s*films \/ Lighthouse · [\d.]+\skB/);
  });

  test("come as they are found, and are there at once the next time", async () => {
    const app = await added(MANY, "Depot", false, "Reel 01, 50%");
    await app.press(ALL);
    await app.waitFor("Looking for more videos…");
    expect(app.texts("id:folder")[0]).toMatch(/Film 01\s*Reel 01, 50% · [\d.]+\sMB/);
    // The last of them may be too far down to be seen.
    await app.type("label:Filter", "reel 40, 50%");
    await app.waitFor("Film 40", { timeout: 20_000 });
    await app.press("label:Clear");
    await app.press("Play all");
    await app.waitFor("1/40");
    await app.keyboard.press("escape");
    await app.press("role:link[Library]");
    await app.press("role:link[Depot]");
    await app.waitFor("Film 01");
    await app.type("label:Filter", "reel 40, 50%");
    expect([app.shows("Film 40"), app.shows("Looking for more videos…")]).toEqual([true, false]);
  });

  test("stay when the server is lost on the way, and say so below", async () => {
    const app = await start("../parts/lost.tsx");
    await add(app, FREE, "Attic");
    await app.press(ALL);
    await app.waitFor("role:button[Try again]");
    expect(app.texts("id:folder")[0]).toMatch(/Harbour \(2019\).*The server cannot be reached/s);
    await app.press("role:button[Try again]");
    await app.waitFor("Lighthouse E10");
    expect(app.shows("role:button[Try again]")).toBe(false);
  });
});

describe("a playlist", () => {
  const titles = (app: App) => app.texts().filter((text) => text.startsWith("Lighthouse E"));

  test("takes the films of a shared folder, and single ones by their address", async () => {
    const app = await start();
    await app.press("role:button[/New playlist/]");
    await app.type("label:Name", "Evenings");
    await app.submit("label:Name");
    // It opens by itself: filling it comes next.
    await app.press("role:button[Add address…]");
    await app.type("label:Address", `nfs://${SHARED}/films/Lighthouse/`);
    await app.press("role:button[Add]");
    await app.waitUntil(() => titles(app).length === 4, { timeout: 20_000 });
    expect(titles(app)).toEqual(["Lighthouse E01", "Lighthouse E02", "Lighthouse E03", "Lighthouse E10"]);
    await app.rightClick("Lighthouse E02");
    await app.press("role:menuitem[Copy address]");
    expect(app.clipboard()).toBe(`nfs://${SHARED}/films/Lighthouse/Lighthouse%20E02.mkv`);
    // The form has at once what was copied.
    await app.rightClick("role:link[Evenings]");
    await app.press("role:menuitem[Add address…]");
    await app.waitUntil(() => app.value("label:Address")?.startsWith("nfs:") ?? false);
    await app.press("role:button[Add]");
    await app.waitUntil(() => titles(app).length === 5, { timeout: 20_000 });
    await app.press("Play all");
    await app.waitFor("1/5");
    await app.waitUntil(() => app.texts().some((text) => text.endsWith("B/s")), { timeout: 20_000 });
  });

  test("calls a film by its name, whichever way its address is written", async () => {
    const app = await start();
    await app.press("role:button[/New playlist/]");
    await app.type("label:Name", "Mornings");
    await app.submit("label:Name");
    await app.press("role:button[Add address…]");
    await app.type("label:Address", `${FREE}/Harbour%20(2019).mp4`);
    await app.press("role:button[Add]");
    await app.waitFor("role:button[/2019/]", { timeout: 20_000 });
    expect(app.texts()).toContain("Harbour (2019)");
  });
});
