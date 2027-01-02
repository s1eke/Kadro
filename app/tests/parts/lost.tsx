// Kadro, which loses a server the first time it looks for all the videos on it.
import { Browser } from "kadro-native";
import "../../App";

const { all } = Browser;
let lost = false;
Browser.all = async (place, hears) => {
  if (lost) return all(place, hears);
  lost = true;
  const { way, entries } = await Browser.list(place);
  await hears({ way, entries: entries.filter((entry) => !entry.folder), more: true });
  throw Object.assign(new Error("it is gone"), { code: "unreachable" });
};
