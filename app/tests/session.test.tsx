// What the page is told of a film, by a player that the test plays.
import { type App, expect, open, type OpenOptions, test } from "nsh/test";

async function plays(film: string, options: OpenOptions = { platform: "ios" }) {
  const app = await open("./parts/session.tsx", { network: "live", ...options });
  await app.press(`role:button[${film}]`);
  await app.waitFor("text:loaded", { timeout: 10_000 });
  return app;
}
const told = async (app: App) => {
  await app.press("label:Where is it?");
  return Number(app.texts("id:told")[0]);
};
/** Whether a notice begins like that. */
const says = (app: App, text: string) => app.waitUntil(() => app.texts().some((all) => all.startsWith(text)));

test("what goes by while a film waits for data is not played", async () => {
  const app = await plays("A long film");
  await app.press("label:It plays at ten seconds");
  const before = await told(app);
  expect(before).toBeGreaterThanOrEqual(10);
  await app.press("label:It waits for data");
  await app.wait(1500);
  await app.press("label:It goes on");
  expect(Number(app.texts("id:told")[0])).toBeLessThan(before + 0.3);
  await app.wait(500);
  const after = await told(app);
  expect(after).toBeGreaterThan(10.4);
  expect(after).toBeLessThan(11.4);
});

test("a film on its way to another place waits until it goes on there", async () => {
  const app = await plays("A long film");
  const waits = () => app.texts("id:waits")[0];
  await app.press("label:It plays at ten seconds");
  await app.press("label:Far on");
  await app.press("label:It waits for data");
  expect(waits()).toBe("yes");
  // Its player has what it asked for, and no picture yet.
  await app.press("label:It goes on");
  await app.wait(500);
  expect(waits()).toBe("yes");
  await app.press("label:It plays far on");
  await app.waitUntil(() => waits() === "no");
  // Nor does one wait that is paused on the spot.
  await app.press("label:It waits for data");
  expect(waits()).toBe("yes");
  await app.press("label:Play or pause");
  expect(waits()).toBe("no");
});

test("the pages know what is watched while it plays", async () => {
  const app = await plays("A long film");
  expect(app.texts("id:begun")).toEqual(["none"]);
  await app.press("label:It plays far on");
  await app.waitUntil(() => app.texts("id:begun")[0] === "Long");
});

test("the pages know at once when a film becomes one to go on with, and when it is over", async () => {
  const app = await plays("A long film");
  const first = () => app.texts("id:begun")[0];
  // They were told that it plays. Its first seconds are not worth going back to.
  await app.press("label:It plays at one second");
  await app.wait(1500);
  expect(first()).toBe("none");
  await app.press("label:It plays far on");
  await app.waitUntil(() => first() === "Long", { timeout: 1000 });
  await app.press("label:Its credits roll");
  await app.waitUntil(() => first() === "none", { timeout: 1000 });
});

test("a film sent elsewhere before it begins shows what it plays there", async () => {
  const app = await plays("A long film");
  const picture = () => app.texts("id:picture")[0];
  const again = async () => {
    await app.press("label:Leave it");
    await app.press("role:button[A long film]");
    await app.waitFor("text:loaded", { timeout: 10_000 });
    expect(app.texts("id:resumed")).toEqual(["4000"]);
    expect(Math.round(await told(app))).toBe(4000);
    expect(picture()).toBe("none yet");
  };
  await app.press("label:It plays far on");
  expect(picture()).toBe("its own");
  expect(app.texts("id:resumed")).toEqual(["no"]);
  await again();
  await app.press("label:From the start");
  expect(app.texts("id:resumed")).toEqual(["no"]);
  expect(picture()).toBe("none yet");
  await app.press("label:It plays at one second");
  expect(picture()).toBe("its own");
  await app.press("label:Far on");
  await app.press("label:It plays far on");
  // Paused, it says nothing.
  await again();
  await app.press("label:Play or pause");
  expect(picture()).toBe("none yet");
  await app.press("label:Nearer");
  expect(picture()).toBe("its own");
  expect(await told(app)).toBe(2000);
});

test("a film that is opened while it is on goes on", async () => {
  const app = await plays("A long film");
  const [opened] = app.texts("id:opened");
  const begins = async (press: string) => {
    await app.press("label:It plays far on");
    expect(await told(app)).toBeGreaterThanOrEqual(4000);
    await app.press(`label:${press}`);
    expect(await told(app)).toBeLessThan(1);
    expect(app.texts("id:playing")).toEqual(["playing"]);
    expect(app.texts("id:state")).toEqual(["going on"]);
    await app.press("label:It plays at one second");
  };
  await app.press("label:It plays far on");
  await app.press("label:Open it once more");
  expect(await told(app)).toBeGreaterThanOrEqual(4000);
  await app.press("label:Play or pause");
  expect(app.texts("id:playing")).toEqual(["paused"]);
  const paused = await told(app);
  await app.press("label:Open it once more");
  expect(app.texts("id:playing")).toEqual(["playing"]);
  expect(await told(app)).toBeGreaterThanOrEqual(paused);
  expect(await told(app)).toBeLessThan(paused + 2);

  await begins("Open it from the start");
  await begins("The next is the same");
  // One that is over begins anew, and so does any if nothing goes on where it was left.
  await app.press("label:It plays far on");
  await app.press("label:It ends");
  expect(app.texts("id:state")).toEqual(["ended"]);
  await app.press("label:Open it once more");
  expect(app.texts("id:state")).toEqual(["going on"]);
  expect(await told(app)).toBeLessThan(1);
  await app.press("label:It plays at one second");
  await app.press("label:Films begin at their start");
  await begins("Open it once more");
  expect(app.texts("id:opened")).toEqual([opened]);
});

test("a film is called what its server calls it, whatever a list has", async () => {
  const app = await plays("A long film");
  expect(app.texts("id:title")).toEqual(["Long"]);
  await app.press("label:The next is called otherwise in its list");
  await app.waitUntil(() => app.texts("id:title")[0]!.startsWith("F"));
  expect(app.texts("id:title")).toEqual(["First"]);
});

test("a film its player gives up on is one that cannot be played", async () => {
  const app = await plays("A long film");
  await app.press("label:It gives up");
  await app.waitUntil(() => app.texts("id:state")[0] === "unplayable");
});

test("a film that breaks off is not over", async () => {
  const app = await plays("One its server loses");
  const state = () => app.texts("id:state")[0];
  await app.press("label:It plays at ten seconds");
  await app.press("label:Its server loses it");
  await app.press("label:Far on");
  await app.wait(1000);
  expect(state()).toBe("going on");
  // What Android's player says once it has played what it had.
  await app.press("label:It ends");
  expect(state()).toBe("notFound");
  expect(await told(app)).toBeGreaterThan(3990);
});

const FROM_ITS_BEGINNING = "This server can only send the file from its beginning.";

test("a film that comes in order goes nowhere it is not soon", async () => {
  const app = await plays("One that comes in order", { platform: "linux" });
  await app.press("label:It plays at ten seconds");
  const [opened] = app.texts("id:opened");
  await app.press("label:Far on");
  await says(app, `${FROM_ITS_BEGINNING} That part will be here in about`);
  expect(await told(app)).toBeLessThan(15);
  // Another speed is a jump on the spot there.
  await app.press("label:Twice as fast");
  await says(app, `${FROM_ITS_BEGINNING} Speed and audio can be changed in about`);
  expect(app.texts("id:speed")).toEqual(["1"]);
  expect(app.texts("id:opened")).toEqual([opened]);
  // Its beginning is always there.
  await app.press("label:From the start");
  await app.waitUntil(() => app.texts("id:opened")[0] !== opened);
  await app.waitFor("text:loaded", { timeout: 10_000 });
  expect(await told(app)).toBeLessThan(1);
  expect(app.texts("id:state")).toEqual(["going on"]);
});

test("a film there is no room for plays from its beginning on, and that is all", async () => {
  const app = await plays("One there is no room for", { platform: "linux" });
  await app.press("label:It plays at ten seconds");
  await app.press("label:Far on");
  await says(app, "This source can only be played from its beginning on.");
  expect(await told(app)).toBeLessThan(15);
  // What a player says when it cannot ask for the rest again.
  await app.press("label:It ends");
  expect(app.texts("id:state")).toEqual(["unreachable"]);
});

test("who pays for data hears that a film is fetched as a whole", async () => {
  const app = await open("./parts/session.tsx", { platform: "android", network: "live" });
  await app.setNetworkState({ kind: "cellular", expensive: true });
  await app.press("role:button[One that comes in order]");
  await says(app, "This server can only send the file from its beginning, so all of it is downloaded");
});
