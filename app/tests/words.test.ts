// What Kadro reads out of names and addresses, and how it writes numbers.
import { setLocale } from "nsh/i18n";
import { afterEach, describe, expect, test } from "nsh/test";
import { titleOf } from "../src/player/queue";
import { isAddress, nameAt, plainAddress, serverAt, splitLogin, tidyAddress } from "../src/store/address";
import { bytes, clock, day, labelOf, pace, roughly, span, speed, timecode, together } from "../src/store/format";
import { markOf } from "../src/store/library";
import { folderName, pathsOf } from "../src/store/open";
import { codeOf, ofGuest, ofServer } from "../src/store/words";

/** A test for each line of a table: what goes in, and what comes out. */
function each<T>(name: string, does: (given: T) => unknown, table: readonly (readonly [T, unknown])[]) {
  describe(name, () => {
    for (const [given, wanted] of table) test(JSON.stringify(given), () => expect(does(given)).toEqual(wanted));
  });
}

each("an address as it was meant", tidyAddress, [
  ["  https://example.com/a.mp4 ", "https://example.com/a.mp4"],
  ["https：／／example。com／电影／a.mp4", "https://example.com/电影/a.mp4"],
  ["ｈｔｔｐ://192。168。1。5：5244/dav", "http://192.168.1.5:5244/dav"],
  // Behind the server's name they may belong to a file.
  ["https://example.com/第1集：开始。.mp4", "https://example.com/第1集：开始。.mp4"],
  ["", ""],
]);

// `crates/kadro-stream/src/drive.rs` writes them the same way.
each("an address of a shared folder", tidyAddress, [
  ["\\\\NAS\\films\\影片\\a #1.mkv", "smb://nas/films/%E5%BD%B1%E7%89%87/a%20%231.mkv"],
  ['"\\\\nas\\films\\a b.mkv"', "smb://nas/films/a%20b.mkv"],
  ["、、192。168。1。5、films", "smb://192.168.1.5/films"],
  ["smb：／／nas／电影", "smb://nas/%E7%94%B5%E5%BD%B1"],
  ["CIFS://nas:445//films/影片/a%20%231.mkv", "smb://nas/films/%E5%BD%B1%E7%89%87/a%20%231.mkv"],
  ["smb://nas/films/%e5%bd%b1/What? 100% (1).mkv", "smb://nas/films/%E5%BD%B1/What%3F%20100%25%20(1).mkv"],
  ["smb://NAS", "smb://nas/"],
  ["smb://nas:4450/films/", "smb://nas:4450/films/"],
  ["smb://HOME;me:p w@nas/films/a.mkv", "smb://HOME%3Bme:p%20w@nas/films/a.mkv"],
  // As `mount` has it.
  ["nfs://nas:/volume1/films", "nfs://nas/volume1/films"],
  ["nfs://nas:2049/films/%b5%E7.mkv", "nfs://nas/films/%B5%E7.mkv"],
  ["smb:///films", "smb:///films"],
  ["smb://nas/a\nsmb://nas/b", "smb://nas/a\nsmb://nas/b"],
]);

each("the server something is on", serverAt, [
  ["https://nas.local/dav/films/a%20b.mkv?key=1", "https://nas.local/dav/films/"],
  ["webdavs://nas.local/dav/a.mkv", "https://nas.local/dav/"],
  ["https://me:secret@nas.local", "https://nas.local/"],
  ["smb://me@nas:4450/films/2024/a.mkv", "smb://nas:4450/films/"],
  ["smb://nas/films", "smb://nas/"],
  ["nfs://nas/volume1/films/a.mkv", "nfs://nas/volume1/films/"],
  ["rtsp://camera.local/1", null],
  ["no address", null],
]);

each("what is an address", isAddress, [
  ["https://example.com/a.mp4", true],
  ["rtsp://camera.local/1", true],
  ["file:///home/me/a.mp4", true],
  ["example.com/a.mp4", false],
  ["/home/me/a film.mp4", false],
  ["C:\\Films\\a.mp4", false],
  ["https://", false],
  ["smb:///films", false],
]);

each("an address as people read it", plainAddress, [
  ["smb://nas/films/%E5%BD%B1%E7%89%87%20%231/", "smb://nas/films/影片 #1/"],
  ["https://nas.local/dav/%E5%BD%B1%E7%89%87%20%26%20b/", "https://nas.local/dav/影片 & b/"],
  ["nfs://nas/films/%B5%E7/", "nfs://nas/films/%B5%E7/"],
  // These would lead elsewhere.
  ["https://nas.local/dav/a%3Fb/", "https://nas.local/dav/a%3Fb/"],
  ["smb://nas/films/a%2Fb/", "smb://nas/films/a%2Fb/"],
  ["smb://nas/films/%2541/", "smb://nas/films/%2541/"],
]);

each("the login in an address", splitLogin, [
  ["smb://nas/films/", null],
  [
    "smb://HOME%3Bme:secret%20%40@nas/films/",
    { address: "smb://nas/films/", user: "HOME;me", password: "secret @" },
  ],
  ["https://me@nas.local/dav/", { address: "https://nas.local/dav/", user: "me", password: "" }],
]);

each("the name at the end of an address", nameAt, [
  ["https://example.com/films/Sintel.mkv", "Sintel.mkv"],
  ["https://example.com/%E9%92%A2%E9%93%81.mp4?key=1#t=5", "钢铁.mp4"],
  ["https://example.com/100%.mp4", "100%.mp4"],
  ["https://example.com/films/", "films"],
  ["https://example.com", "example.com"],
]);

each("a title without what says it is a video", titleOf, [
  ["Sintel.mkv", "Sintel"],
  ["Tears of Steel (2012).mov", "Tears of Steel (2012)"],
  ["S01E02.1080p.mkv", "S01E02.1080p"],
  [".mkv", ".mkv"],
]);

each("the mark of a title", markOf, [
  ["钢铁之泪 第03集", "3"],
  ["Show S02E11 The End", "11"],
  ["Show EP 7", "7"],
  ["[Group] Show - 05 [1080p]", "5"],
  ["드라마 12화", "12"],
  ["Serie Folge 4", "4"],
  ["Série épisode 9", "9"],
  ["Serie capítulo 21", "21"],
  ["Сериал 3 серия", "3"],
  ["Сериал серия 8", "8"],
  // A year is no episode, and neither is a part of a word.
  ["Metropolis 1927", "M"],
  ["Sintel", "S"],
  ["élan vital", "É"],
  ["😀 fun", "😀"],
  ["", "K"],
]);

each("folders by their last part", folderName, [
  ["/home/me/Videos/", "Videos"],
  ["C:\\Films\\Old", "Old"],
  ["/", "/"],
]);

each("dropped files", pathsOf, [
  [["file:///home/me/a%20film%23.mp4", "https://example.com/b.mp4"], ["/home/me/a film#.mp4"]],
  [["file:///C:/Films/a.mp4"], ["C:\\Films\\a.mp4"]],
  [["file://nas/films/a%20b.mp4"], ["\\\\nas\\films\\a b.mp4"]],
]);

test("who gave no login is asked for one, and not told that it is wrong", () => {
  expect(codeOf(ofGuest({ code: "unauthorized" }))).toBe("loginNeeded");
  expect(codeOf(ofGuest({ code: "forbidden" }))).toBe("forbidden");
  // Another login may mend it. That does not bring back a server that is off.
  expect(ofServer({ code: "unauthorized" })).toBe(true);
  expect(ofServer({ code: "unreachable" })).toBe(false);
});

test("the last characters of a large title in Chinese stay on one line", () => {
  const shown = (title: string) => together(title).replaceAll("\u2060", "_");
  expect(shown("Big Buck Bunny (2008) 预告片")).toBe("Big Buck Bunny (2008) 预_告_片");
  // Of a long one, enough of them for a line of their own.
  expect(shown("一个名字很长很长、一行里放不下的播放列表")).toBe("一个名字很长很长、一行里放不下_的_播_放_列_表");
  expect(["Sintel (2010)", "钢铁之泪 第 12 集", ""].map(shown)).toEqual(["Sintel (2010)", "钢铁之泪 第 12 集", ""]);
});

test("a clock", () => {
  expect(clock(null)).toBe("–:––");
  expect(clock(5)).toBe("0:05");
  expect(clock(245.9)).toBe("4:05");
  expect(clock(3729)).toBe("1:02:09");
  // As wide as it will get.
  expect(clock(5, 900)).toBe("00:05");
  expect(clock(5, 7200)).toBe("0:00:05");
  expect(timecode(2530)).toBe("00:42:10");
});

describe("numbers are written as the language writes them", () => {
  afterEach(() => setLocale(null));
  const all = () => [bytes(0), bytes(640_300), bytes(1_440_000_000), pace(3_210_000), speed(1.25), speed(2, 2)];
  const wanted: Record<string, string[]> = {
    en: ["0 kB", "640 kB", "1.4 GB", "3.2 MB/s", "1.25×", "2.00×"],
    zh: ["0 kB", "640 kB", "1.4 GB", "3.2 MB/s", "1.25×", "2.00×"],
    de: ["0 kB", "640 kB", "1,4 GB", "3,2 MB/s", "1,25×", "2,00×"],
    fr: ["0 ko", "640 ko", "1,4 Go", "3,2 Mo/s", "1,25×", "2,00×"],
    ru: ["0 кБ", "640 кБ", "1,4 ГБ", "3,2 МБ/с", "1,25×", "2,00×"],
  };
  for (const [tag, written] of Object.entries(wanted)) {
    test(tag, () => {
      setLocale(tag);
      // Whatever kind of space keeps them together.
      expect(all().map((text) => text.replace(/\s/g, " "))).toEqual(written);
    });
  }
});

describe("lengths and labels", () => {
  afterEach(() => setLocale(null));
  test("in English", () => {
    setLocale("en");
    expect([0, 52, 60, 1380, 3600, 4320].map(span)).toEqual(["1 s", "52 s", "1 min", "23 min", "1 h", "1 h 12 min"]);
    // As the clock beside it counts.
    expect([32.7, 59.9].map((length) => [span(length), clock(length)])).toEqual([["32 s", "0:32"], ["59 s", "0:59"]]);
    expect([3.2, 41, 52, 90].map(roughly)).toEqual(["10 s", "50 s", "1 min", "2 min"]);
    expect(labelOf("Sintel", "14 min")).toBe("Sintel, 14 min");
    expect(labelOf("Sintel", null)).toBe("Sintel");
  });
  test("in Chinese", () => {
    setLocale("zh");
    expect([52, 1380, 4320].map(span)).toEqual(["52 秒", "23 分钟", "1 小时 12 分钟"]);
    expect(labelOf("Sintel", "14 分钟")).toBe("Sintel，14 分钟");
  });
});

describe("a day that heads a part begins with a capital", () => {
  afterEach(() => setLocale(null));
  for (const tag of ["en", "de", "fr", "es", "pt", "ru"]) {
    test(tag, () => {
      setLocale(tag);
      // Today, yesterday, and five by their names.
      for (let ago = 0; ago < 7; ago++) {
        const name = day(Date.now() - ago * 86_400_000);
        expect(name.charAt(0)).toBe(name.charAt(0).toUpperCase());
      }
    });
  }
});
