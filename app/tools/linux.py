#!/usr/bin/env python3
"""Packages Kadro for Linux.

    tools/linux.py

writes to .nsh/out/:

    kadro_VERSION_ARCH.deb              for Debian, Ubuntu and their kin
    kadro-VERSION-linux-ARCH.tar.gz     for any other: a tree to unpack in
                                        /usr/local or ~/.local

`nsh package` builds the app. This adds what it has no place for: the GStreamer
plug-ins it needs, the types of files it opens, texts in ten languages, and the
licences of what is built in. It needs dpkg-deb and dpkg-shlibdeps (`dpkg-dev`).

Libraries only grow newer: a package runs on the system it was built on, and on
later ones.
"""

import gzip
import hashlib
import json
import os
import platform
import shutil
import subprocess
import tarfile
import tempfile
import xml.etree.ElementTree as xml
from datetime import datetime, timezone
from pathlib import Path

APP = Path(__file__).resolve().parent.parent
OUT = APP / ".nsh" / "out"
NOTICES = APP / "assets" / "NOTICES.txt"
SETTINGS = json.loads((APP / "nsh.json").read_text())
ID, VERSION = SETTINGS["id"], SETTINGS["version"]
# What comes before a release, as 0.2.0-nightly.1 does, has to sort before it: Debian writes that with a tilde.
DEBIAN_VERSION = VERSION.replace("-", "~", 1)

# Without them films do not play: `playbin3`; Matroska, MP4, HTTP and the sound;
# MPEG streams, H.264 and H.265, the graphics cards; pictures in GTK; the
# decoders of FFmpeg.
DEPENDS = [
    "gstreamer1.0-plugins-base",
    "gstreamer1.0-plugins-good",
    "gstreamer1.0-plugins-bad",
    "gstreamer1.0-gl",
    "gstreamer1.0-libav",
]
# Windows Media and RealMedia; decoding on Intel's and AMD's cards.
RECOMMENDS = ["gstreamer1.0-plugins-ugly", "va-driver-all | va-driver"]

DESCRIPTION = """\
video player for files and servers
 Kadro plays videos from this computer, from SMB, NFS and WebDAV servers, and
 from web addresses. It reads ahead over several connections and keeps what it
 has read, so films from the network stay smooth when they are sought or played
 faster.
 .
 The speed goes from 0.25x to 4x with voices at their pitch. It finds subtitle
 files, goes on where a film was left, and has playlists and a history.
"""

COPYRIGHT = """\
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Kadro

Files: *
Copyright: 2026 Kadro contributors
License: Apache-2.0
 On Debian systems the text of the Apache License, version 2.0, is in
 /usr/share/common-licenses/Apache-2.0. What is built into the program from
 other projects is listed with its licences in NOTICES.txt.gz next to this file.
"""


def output(*command: str | Path, **options) -> str:
    return subprocess.run(command, check=True, text=True, stdout=subprocess.PIPE, **options).stdout


def made_at() -> datetime:
    """When the sources were last changed: the same package comes of them on any day."""
    given = os.environ.get("SOURCE_DATE_EPOCH")
    seconds = given or output("git", "log", "-1", "--format=%ct", cwd=APP)
    return datetime.fromtimestamp(int(seconds), timezone.utc)


def tree(root: Path, made: datetime) -> None:
    """Lays the app out below `root` (`usr` in a package)."""
    built = OUT / SETTINGS["name"]
    home = root / "lib" / ID
    home.mkdir(parents=True)
    shutil.copy2(built / SETTINGS["name"], home / "kadro")
    shutil.copytree(built / "nsh", home / "nsh")
    (root / "bin").mkdir()
    (root / "bin" / "kadro").symlink_to(f"../lib/{ID}/kadro")

    share = root / "share"
    entry = APP / "linux" / f"{ID}.desktop"
    put(share / "applications" / entry.name, entry.read_bytes())
    put(share / "metainfo" / f"{ID}.metainfo.xml", metainfo(entry.read_text(), made))
    icons = share / "icons" / "hicolor"
    put(icons / "256x256" / "apps" / f"{ID}.png", (built / f"{ID}.png").read_bytes())
    put(icons / "scalable" / "apps" / f"{ID}.svg", (APP / SETTINGS["icon"]["linux"]).read_bytes())
    papers = share / "doc" / "kadro"
    put(papers / "copyright", COPYRIGHT.encode())
    put(papers / "NOTICES.txt.gz", gzip.compress(NOTICES.read_bytes(), mtime=0))

    # Not as the umask of whoever built the app left them.
    for path in root.rglob("*"):
        if not path.is_symlink():
            path.chmod(0o755 if path.is_dir() or path == home / "kadro" else 0o644)


def put(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


def metainfo(entry: str, made: datetime) -> bytes:
    """The description with what the desktop entry and nsh.json know."""
    fields = dict(line.split("=", 1) for line in entry.splitlines() if "=" in line)
    keep = xml.TreeBuilder(insert_comments=False)
    root = xml.parse(APP / "linux" / f"{ID}.metainfo.xml", xml.XMLParser(target=keep)).getroot()
    provides = xml.SubElement(root, "provides")
    xml.SubElement(provides, "binary").text = "kadro"
    for kind in fields["MimeType"].rstrip(";").split(";"):
        xml.SubElement(provides, "mediatype").text = kind
    categories = xml.SubElement(root, "categories")
    for category in fields["Categories"].rstrip(";").split(";"):
        xml.SubElement(categories, "category").text = category
    releases = xml.SubElement(root, "releases")
    xml.SubElement(releases, "release", version=VERSION, date=made.date().isoformat())
    xml.indent(root)
    return xml.tostring(root, encoding="UTF-8", xml_declaration=True) + b"\n"


def libraries(program: Path) -> list[str]:
    """The packages whose libraries `program` is linked to, and since which version."""
    with tempfile.TemporaryDirectory() as folder:
        put(Path(folder, "debian", "control"), b"Source: kadro\n\nPackage: kadro\nArchitecture: any\n")
        found = output("dpkg-shlibdeps", "-O", f"-e{program}", cwd=folder, stderr=subprocess.DEVNULL)
    return found.strip().removeprefix("shlibs:Depends=").split(", ")


def debian(stage: Path) -> Path:
    files = sorted(path for path in stage.rglob("*") if path.is_file() and not path.is_symlink())
    size = sum(path.stat().st_size for path in files)
    arch = output("dpkg", "--print-architecture").strip()
    fields = {
        "Package": "kadro",
        "Version": DEBIAN_VERSION,
        "Architecture": arch,
        "Maintainer": "Kadro contributors",
        "Installed-Size": str(size // 1024),
        "Depends": ", ".join(libraries(stage / "usr" / "lib" / ID / "kadro") + DEPENDS),
        "Recommends": ", ".join(RECOMMENDS),
        "Section": "video",
        "Priority": "optional",
        "Description": DESCRIPTION.rstrip("\n"),
    }
    sums = [f"{hashlib.md5(path.read_bytes()).hexdigest()}  {path.relative_to(stage)}\n" for path in files]
    control = "".join(f"{name}: {value}\n" for name, value in fields.items())
    put(stage / "DEBIAN" / "control", control.encode())
    put(stage / "DEBIAN" / "md5sums", "".join(sums).encode())
    package = OUT / f"kadro_{DEBIAN_VERSION}_{arch}.deb"
    # Debian 11 reads xz only.
    subprocess.run(["dpkg-deb", "--root-owner-group", "-Zxz", "--build", stage, package], check=True)
    return package


def archive(root: Path, made: datetime) -> Path:
    name = f"kadro-{VERSION}-linux-{platform.machine()}"

    def anonymous(entry: tarfile.TarInfo) -> tarfile.TarInfo:
        entry.uid = entry.gid = 0
        entry.uname = entry.gname = ""
        entry.mtime = int(made.timestamp())
        return entry

    path = OUT / f"{name}.tar.gz"
    with (
        path.open("wb") as file,
        gzip.GzipFile("", "wb", fileobj=file, mtime=0) as packed,
        tarfile.open(fileobj=packed, mode="w") as tar,
    ):
        tar.add(root, name, filter=anonymous)
    return path


def main() -> None:
    os.umask(0o022)
    subprocess.run(["nsh", "package", ".", "--target", "linux"], cwd=APP, check=True)
    made = made_at()
    os.environ["SOURCE_DATE_EPOCH"] = str(int(made.timestamp()))
    with tempfile.TemporaryDirectory() as folder:
        stage = Path(folder, "kadro")
        tree(stage / "usr", made)
        for path in [archive(stage / "usr", made), debian(stage)]:
            print(f"app/{path.relative_to(APP)}  {path.stat().st_size / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
