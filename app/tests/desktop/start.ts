import { platform } from "os";
import { open, test } from "nsh/test";

/** The app in a window of its own, in English whatever the system speaks. */
export async function start({ width = 1180, height = 760 } = {}) {
  const app = await open("../../App.tsx", {
    platform: "linux",
    width,
    height,
    locale: "en-US",
    localeSettings: { languages: ["en-US"] },
    network: "live",
  });
  await app.waitFor("id:library", { timeout: 20_000 });
  return app;
}

export const film = (name: string) => new URL(`../films/${encodeURI(name)}`, import.meta.url).href;

/** What only Linux does, or only there can be made to happen. */
export const onLinux = platform() === "linux" ? test : test.skip;
