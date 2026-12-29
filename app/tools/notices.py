#!/usr/bin/env python3
"""Writes assets/NOTICES.txt: what others made that is built into Kadro, on any
platform, and the licences it comes with. Every package holds it.

    tools/notices.py            after a change of Cargo.lock or a new NSH

It reads the workspace `nsh` generates (`nsh package` or `nsh run` makes it) and
the sources Cargo keeps. Options are passed on to Cargo, as in
`tools/notices.py --offline`.
"""

import json
import re
import subprocess
import sys
import tomllib
from collections import defaultdict
from pathlib import Path

APP = Path(__file__).resolve().parent.parent
WORKSPACE = APP / ".nsh" / "rust-describe"
TARGETS = {
    "linux": "x86_64-unknown-linux-gnu",
    "android": "aarch64-linux-android",
    "ios": "aarch64-apple-ios",
    "macos": "aarch64-apple-darwin",
    "windows": "x86_64-pc-windows-msvc",
}
# The parts of NSH the app uses: `nsh package --verbose` tells which it keeps.
FEATURES = {"js", "shader", "svg", "net", "webp", "media"}

# Of several licences to choose from, the first of these.
CHOICES = ["MIT", "ISC", "BSD-2-Clause", "BSD-3-Clause", "Zlib", "Apache-2.0", "Unlicense", "CC0-1.0"]

MIT = """\
MIT License

Copyright (c) {holder}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
"""

HEAD = """\
Kadro is made with the work of many others. What is built into it, on this
system or another, is named here, each part with its licence. The sources of
every crate are at https://crates.io/crates/NAME/VERSION.
"""


def cargo(*arguments: str, at: Path = WORKSPACE) -> str:
    command = ["cargo", *arguments, "--manifest-path", at / "Cargo.toml", *sys.argv[1:]]
    return subprocess.run(command, check=True, text=True, stdout=subprocess.PIPE).stdout


def built_in() -> set[tuple[str, str]]:
    """The crates in the programs, but for what only builds them."""
    found = set()
    for platform, target in TARGETS.items():
        app = "android" if platform == "android" else f"{platform}-app"
        package = f"nsh-app-kadro-native-{app}"
        parts = tomllib.loads((WORKSPACE / app / "Cargo.toml").read_text())["features"]
        features = ["--no-default-features", "--features", ",".join(FEATURES & parts.keys())]
        listed = cargo("tree", "-p", package, *features, "-e", "normal,no-proc-macro", "--target", target,
                       "--prefix", "none", "--format", "{p}")
        for line in listed.splitlines():
            name, version = line.split()[:2]
            found.add((name, version.removeprefix("v")))
    return found


def names_of(licence: str) -> list[str]:
    """The licences that hold, of an expression such as `(MIT OR Zlib) AND ISC`."""
    chosen = []
    for part in re.split(r"\s+AND\s+", licence.replace("/", " OR ")):
        options = [option.strip(" ()") for option in re.split(r"\s+OR\s+", part)]
        first = [choice for choice in CHOICES if choice in options]
        chosen.append(first[0] if first else options[0])
    return chosen


def is_of(name: str, licence: str) -> bool:
    """Whether a file called `name` is the text of `licence`, or of any when it does not say."""
    known = {
        "MIT": "mit", "Apache-2.0": "apache", "ISC": "isc", "Zlib": "zlib", "Unlicense": "unlicen",
        "BSD-2-Clause": "bsd", "BSD-3-Clause": "bsd", "MPL-2.0": "mpl", "CC0-1.0": "cc0",
    }
    name = name.lower()
    mentioned = [word for word in {*known.values(), "bsl", "boost", "0bsd", "llvm"} if word in name]
    return not mentioned or known.get(licence, licence.lower()) in mentioned


def texts_of(crate: dict) -> list[str]:
    folder = Path(crate["manifest_path"]).parent
    kinds = r"(?i)(un)?licen[sc]e|copying|copyright|notice|ofl"
    files = sorted(path for path in folder.rglob("*") if re.match(kinds, path.name) and path.is_file())
    files = [path for path in files if path.suffix.lower() in ("", ".txt", ".md", ".mit", ".apache", ".html")
             or path.name.lower().startswith("license-")]
    top = [path for path in files if path.parent == folder]
    # What a crate brings along of others keeps its own licences.
    deeper = [path for path in files if path.parent != folder and not {"tests", "examples", "benches"} & {*path.parts}]
    wanted = names_of(crate["license"] or "")
    ours = [path for path in top if any(is_of(path.name, licence) for licence in wanted)]
    texts = [path.read_text(errors="replace") for path in (ours or top) + deeper]
    if not ours and not top:
        holder = ", ".join(re.sub(r"\s*<.*?>", "", name) for name in crate["authors"]) or f"the authors of {crate['name']}"
        for licence in wanted:
            if licence == "MIT":
                texts.append(MIT.format(holder=holder))
            elif licence == "Apache-2.0":
                texts.append((APP.parent / "LICENSE").read_text())
            else:
                raise SystemExit(f"{crate['name']} {crate['version']}: no text of {licence}")
    return texts


def main() -> None:
    known = json.loads(cargo("metadata", "--format-version", "1"))["packages"]
    known = {(crate["name"], crate["version"]): crate for crate in known}
    here = str(APP.parent)
    by_text: dict[str, tuple[str, list[str]]] = {}
    under = defaultdict(list)
    for key in sorted(built_in()):
        crate = known[key]
        if crate["manifest_path"].startswith(here):
            continue
        title = f"{crate['name']} {crate['version']} ({crate['license']})"
        for text in texts_of(crate):
            words = " ".join(text.split())
            by_text.setdefault(words, (text.strip(), []))[1].append(title)
        under[crate["license"]].append(title)
    for title, path in [
        ("Lucide, the icons", APP / "assets" / "icons" / "LICENSE"),
        ("Martian Mono, the font of numbers", APP / "assets" / "fonts" / "OFL.txt"),
    ]:
        text = path.read_text()
        by_text.setdefault(" ".join(text.split()), (text.strip(), []))[1].append(title)

    line = "\n" + "=" * 78 + "\n"
    parts = [HEAD]
    # The licences most share come first.
    for text, titles in sorted(by_text.values(), key=lambda part: (-len(part[1]), part[1])):
        parts.append("\n".join(dict.fromkeys(titles)) + "\n\n" + text + "\n")
    path = APP / "assets" / "NOTICES.txt"
    path.write_text(line.join(parts))
    count = sum(map(len, under.values()))
    print(f"app/{path.relative_to(APP)}: {count} crates, {len(by_text)} texts, {path.stat().st_size // 1000} KB")


if __name__ == "__main__":
    main()
