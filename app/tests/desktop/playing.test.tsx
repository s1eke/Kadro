// Films that play: with the system's own windows and player, on a screen nobody sees.
//   tools/test.sh --desktop
// On Windows every step takes two seconds while one plays: a test cannot count on where the film is after it.
import { type App, describe, expect, open, test } from "nsh/test";
import { film, onLinux, start } from "./start";

const seconds = (clock: string) => clock.split(":").reduce((sum, part) => sum * 60 + Number(part), 0);

/** Where the film is, in seconds, and how long it is. */
function clock(app: App) {
  const text = app.texts().find((text) => /^[\d:]+ \/ [\d:]+$/.test(text));
  const [now, length] = (text ?? "0:00 / 0:00").split(" / ").map(seconds);
  return { now: now!, length: length! };
}

/** Once its picture is there and its time goes on. */
async function playing(app: App) {
  const begun = clock(app).now;
  await app.waitUntil(() => clock(app).length > 0 && clock(app).now > begun, { timeout: 20_000 });
}

async function plays(name: string) {
  const app = await start();
  await app.dropFiles("id:library", [film(name)]);
  await app.waitFor("id:video", { timeout: 20_000 });
  await playing(app);
  return app;
}

/** Brings the controls back, which go when nothing moves. */
async function controls(app: App) {
  await app.hover("id:seek");
  await app.wait(300);
}

/** Has it say that there is no film in this very file, and gives the place of that. */
async function says(app: App) {
  await app.dropFiles("id:video", [film("../desktop/playing.test.tsx")]);
  await app.waitFor("role:alert");
  return app.layout("role:alert")!;
}

/** Seconds of film in `ms` of the wall's clock. */
async function gone(app: App, ms: number) {
  const from = clock(app).now;
  const began = Date.now();
  await app.wait(ms);
  return ((clock(app).now - from) * ms) / (Date.now() - began);
}

describe("a film", () => {
  test("runs at the speed it is told", async () => {
    const app = await plays("Harbour (2019).mp4");
    expect(clock(app).length).toBe(5400);
    await controls(app);
    await app.press("id:speed-open");
    // That is the fastest, and more than Windows' decoders say they can do.
    await app.drag("id:speed", { x: -600 });
    await app.waitFor("text:4.00×");
    await app.wait(500);
    // The clock shows whole seconds.
    expect(Math.abs((await gone(app, 5000)) - 20)).toBeLessThanOrEqual(2.4);
    await controls(app);
    await app.press("role:button[1×]");
    await app.keyboard.press("escape");
    await app.wait(500);
    expect(Math.abs((await gone(app, 5000)) - 5)).toBeLessThanOrEqual(1.2);
    await app.keyboard.press("space");
    await app.wait(300);
    expect(await gone(app, 1500)).toBe(0);
  }, 60_000);

  test("goes on where it was left, and starts over when asked", async () => {
    const app = await plays("Harbour (2019).mp4");
    for (let n = 0; n < 5; n++) await app.keyboard.press("shift+right");
    await app.waitUntil(() => clock(app).now >= 300);
    await playing(app);
    await app.keyboard.press("escape");
    await app.waitFor("Continue watching");
    await app.press("role:button[Resume, Harbour (2019)]");
    await app.waitUntil(() => app.texts().some((text) => /^Resumed at 0:05:\d\d$/.test(text)), { timeout: 20_000 });
    await playing(app);
    expect(clock(app).now).toBeGreaterThanOrEqual(300);
    // The offer to start over is that film's: it goes with it.
    const offers = () => app.texts().some((text) => text.startsWith("Resumed at"));
    await app.keyboard.press("escape");
    await app.waitFor("Continue watching");
    await app.waitUntil(() => !offers(), { timeout: 2000 });
    await app.press("role:button[Resume, Harbour (2019)]");
    await app.waitUntil(offers, { timeout: 20_000 });
    await app.press("role:button[Play from the start]");
    await app.waitUntil(() => clock(app).now < 10);
    await playing(app);
    expect(clock(app).now).toBeLessThan(10);
  }, 60_000);

  test("that is opened while it is on goes on", async () => {
    const app = await plays("Harbour (2019).mp4");
    for (let n = 0; n < 5; n++) await app.keyboard.press("shift+right");
    await app.waitUntil(() => clock(app).now >= 300);
    await app.keyboard.press("space");
    await controls(app);
    const { now } = clock(app);
    await app.dropFiles("id:player", [film("Harbour (2019).mp4")]);
    await playing(app);
    expect(clock(app).now).toBeGreaterThanOrEqual(now);
    expect(clock(app).now).toBeLessThan(now + 30);
  }, 60_000);

  test("leaves a picture of where it was when its window is closed", async () => {
    const app = await open("../parts/left.tsx", { platform: "linux", width: 1180, height: 760, network: "live" });
    await app.waitFor("id:library", { timeout: 20_000 });
    // The others are of one colour, which says nothing: no picture of them is kept.
    await app.dropFiles("id:library", [film("../../../crates/kadro-aac/tests/films/sides.mkv")]);
    await app.waitUntil(() => clock(app).now > 0, { timeout: 20_000 });
    await app.keyboard.press("space");
    await app.window("main").pressClose();
    await app.waitUntil(() => Number(app.texts("id:position")[0]) > 0.5);
    expect(app.texts("id:picture")[0]).toMatch(/\.jpg$/);
  }, 60_000);

  test("shows its subtitles when they are due", async () => {
    const app = await plays("Lighthouse/Lighthouse E01.mkv");
    await app.waitFor("Good morning.", { timeout: 20_000 });
    for (let n = 0; n < 10; n++) await app.keyboard.press("shift+right");
    await app.waitFor("Good night.", { timeout: 20_000 });
    expect(app.texts()).not.toContain("Good morning.");
    // A minute before, it was not due yet.
    await app.keyboard.press("mod+left");
    await app.keyboard.press("mod+left");
    await app.waitFor("Good morning.", { timeout: 20_000 });
  }, 60_000);

  test("says nothing where lines will be", async () => {
    const app = await plays("Harbour (2019).mp4");
    await app.dropFiles("id:video", [film("../lines.srt")]);
    // Two lines come after a minute.
    while (clock(app).now < 45) await app.keyboard.press("right");
    await app.waitUntil(() => clock(app).now >= 55, { timeout: 20_000 });
    const { y, height } = await says(app);
    // Under the pointer it stays.
    await app.hover("role:alert");
    await app.waitFor("text:And one with it.", { timeout: 20_000 });
    expect(app.layout("role:alert")!.y).toBe(y);
    const lines = ["One at the time.", "And one with it."].map((text) => app.layout(`text:${text} >> nth=0`)!.y);
    expect(y + height).toBeLessThan(Math.min(...lines));
  }, 60_000);

  test("repeats a part of it", async () => {
    const app = await plays("Harbour (2019).mp4");
    await app.keyboard.press("mod+right");
    await app.waitUntil(() => clock(app).now >= 30);
    await playing(app);
    await app.keyboard.press("[");
    await app.wait(2500);
    await app.keyboard.press("]");
    const said = app.texts().find((text) => text.startsWith("Looping"))!;
    const [from, to] = said.match(/[\d:]+/g)!.map(seconds);
    for (let n = 0; n < 2; n++) {
      let last = clock(app).now;
      await app.waitUntil(() => {
        const { now } = clock(app);
        const back = now < last;
        last = now;
        return back;
      }, { timeout: 20_000 });
      expect(clock(app).now).toBeGreaterThanOrEqual(from!);
    }
    await app.keyboard.press("\\");
    await app.waitUntil(() => clock(app).now > to! + 1, { timeout: 20_000 });
  }, 60_000);

  test("that is over stays at its end, and starts over when asked", async () => {
    const app = await plays("Harbour (2019).mp4");
    await controls(app);
    const { width } = app.layout("id:seek")!;
    await app.drag("id:seek", { x: width / 2 - 2 });
    await app.waitFor("role:button[Play]", { timeout: 20_000 });
    expect(clock(app).now).toBe(5400);
    // The menu says so as well.
    await app.rightClick("id:video");
    await app.waitFor("role:menuitem[/^Play/]");
    await app.keyboard.press("escape");
    await app.press("role:button[Play]");
    await app.waitUntil(() => clock(app).now < 20, { timeout: 20_000 });
    await playing(app);
  }, 60_000);

  test("that ends is followed by the next, after a countdown", async () => {
    const app = await plays("Lighthouse/Lighthouse E01.mkv");
    await controls(app);
    // To some seconds before its end: where no graphics card draws, this step takes longer than the countdown.
    const { width } = app.layout("id:seek")!;
    await app.drag("id:seek", { x: width / 2 - 17 });
    await app.waitFor("Next: Lighthouse E02", { timeout: 30_000 });
    await app.waitFor("2/4", { timeout: 20_000 });
    await playing(app);
    expect(clock(app).length).toBe(1410);
  }, 60_000);

  // `tools/test.sh` takes the decoders away.
  onLinux("goes on without what cannot be decoded, and says so", async () => {
    const app = await plays("../films-unplayable/Foghorn.mkv");
    await app.waitFor("This device cannot decode Theora, so there is only sound.", { timeout: 5000 });
    expect(await gone(app, 2000)).toBeGreaterThanOrEqual(1);
    await app.dropFiles("id:player", [film("../films-unplayable/Semaphore.mkv")]);
    const notice = (text: string) => text.startsWith("This device cannot decode Vorbis, so there is no sound.");
    await app.waitUntil(() => app.texts().some(notice), { timeout: 20_000 });
    expect(app.texts().some((text) => text.includes("Theora"))).toBe(false);
    await playing(app);
  }, 60_000);

  test("has its own sounds and subtitles to choose from, and the next one goes on with them", async () => {
    const checked = (row: string) => app.accessibility(`role:radio[${row}]`)?.checked === "true";
    const panel = async (part: string) => {
      await controls(app);
      await app.press("id:subtitles-open");
      await app.waitFor(`role:radio[${part}]`);
      await app.press(`role:radio[${part}]`);
    };
    const app = await plays("../films-tracks/Regatta E01.mkv");
    // They speak Japanese in it: the English subtitles come by themselves.
    await app.waitFor("On your marks.", { timeout: 20_000 });
    await panel("Audio");
    expect(checked("Japanese")).toBe(true);
    const [before, began] = [clock(app).now, Date.now()];
    await app.press("role:radio[English · Commentary]");
    await app.waitUntil(() => checked("English · Commentary"));
    expect(clock(app).now).toBeGreaterThanOrEqual(before);
    expect(clock(app).now - before).toBeLessThanOrEqual((Date.now() - began) / 1000 + 1);
    await app.press("role:radio[Subtitles]");
    expect(checked("English")).toBe(true);
    await app.press("role:radio[German]");
    await app.keyboard.press("escape");
    await app.keyboard.press("mod+left");
    await app.waitFor("Auf die Plätze.");

    // Nothing is said in this one for long, and it does not wait for that. It has no German subtitles.
    await app.keyboard.press("pagedown");
    await app.waitFor("2/2", { timeout: 20_000 });
    await playing(app);
    await panel("Audio");
    expect(checked("English")).toBe(true);
    await app.keyboard.press("escape");
    await app.waitFor("Around the last buoy.", { timeout: 30_000 });

    // The first is as it was left.
    await app.keyboard.press("pageup");
    await app.waitFor("1/2", { timeout: 20_000 });
    await playing(app);
    await panel("Audio");
    expect(checked("English · Commentary")).toBe(true);
    await app.press("role:radio[Subtitles]");
    expect(checked("German")).toBe(true);
  }, 150_000);

  test("shows subtitles that are pictures where they belong", async () => {
    const app = await plays("../films-tracks/Regatta E01.mkv");
    await controls(app);
    await app.press("id:subtitles-open");
    await app.press("role:radio[French]");
    await app.keyboard.press("escape");
    await app.keyboard.press("mod+left");
    await app.waitFor("id:painted");
    await app.waitFor("On your marks.", { state: "gone" });
    // They make room for the controls.
    await app.wait(3000);
    // On the disc they end 70 lines above its lower edge. The film stands in the middle of the window, as wide as that.
    // The screen may have less room than the window asks for.
    const { x, y, width, height } = app.layout("id:painted")!;
    const room = app.layout("id:player")!;
    const film = { height: (room.width * 9) / 16, top: (room.height - (room.width * 9) / 16) / 2 };
    expect(Math.abs(x + width / 2 - room.width / 2)).toBeLessThanOrEqual(1);
    expect(Math.abs(y + height - film.top - (film.height * 1010) / 1080)).toBeLessThanOrEqual(1);
    // What is said meanwhile stands right above where the controls would have them.
    const said = await says(app);
    const between = app.layout("id:painted")!.y - said.y - said.height;
    expect(between).toBeGreaterThan(0);
    expect(between).toBeLessThan(42);
    for (let n = 0; n < 2; n++) await app.keyboard.press("right");
    await app.waitFor("id:painted", { state: "gone", timeout: 20_000 });
  }, 60_000);

  test("that is none says so, and leaves a way back", async () => {
    const app = await start();
    await app.keyboard.press("mod+u");
    await app.type("label:Address", "http://127.0.0.1:18391/Lighthouse/notes.txt");
    await app.submit("label:Address");
    await app.waitFor("This did not open", { timeout: 20_000 });
    await app.wait(3000);
    await app.press("role:button[Back]");
    await app.waitFor("id:library");
  }, 60_000);
});

describe("a film on a server", () => {
  test("plays, goes where it is sent, and keeps its time", async () => {
    const app = await start();
    await app.keyboard.press("mod+u");
    await app.type("label:Address", "http://127.0.0.1:18391/Harbour%20(2019).mp4");
    await app.submit("label:Address");
    await app.waitFor("id:video", { timeout: 20_000 });
    await playing(app);
    expect(app.texts()).toContain("Harbour (2019)");
    await controls(app);
    await app.drag("id:seek", { x: 200 });
    await app.waitUntil(() => clock(app).now > 3000, { timeout: 20_000 });
    await playing(app);
    expect(Math.abs((await gone(app, 4000)) - 4)).toBeLessThanOrEqual(1.2);
  }, 60_000);
});
