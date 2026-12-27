#!/usr/bin/env python3
"""Draws the app icon: a frame of film with a play mark in it.

Each system masks or insets an icon in its own way, so the same drawing goes
into several files under assets/app-icon/. Run it again after a change here.
Android's layers have to be PNG: `rsvg-convert` (librsvg2-bin) makes those.
"""

import subprocess
from pathlib import Path

FILM = "#121416"
HOLE = "#e9ecee"
AMBER = "#ffb22e"

OUT = Path(__file__).resolve().parent.parent / "assets" / "app-icon"


def holes(fill: str) -> str:
    """Two rows of five perforations, a strip's edge cutting through none."""
    pitch, width, height = 1024 / 5, 92, 66
    rects = []
    for top in (92, 1024 - 92 - height):
        for n in range(5):
            x = pitch * (n + 0.5) - width / 2
            rects.append(f'<rect x="{x:g}" y="{top}" width="{width}" height="{height}" rx="18"/>')
    return f'<g fill="{fill}">{"".join(rects)}</g>'


def frame(fill: str, mark: str | None) -> str:
    """The picture. Without `mark` the play mark is cut out of it."""
    play = "M446 401 Q446 377 467 389 L640 496 Q659 512 640 528 L467 635 Q446 647 446 623 Z"
    if mark is None:
        body = "M172 246 H852 Q876 246 876 270 V754 Q876 778 852 778 H172 Q148 778 148 754 V270 Q148 246 172 246 Z"
        return f'<path fill="{fill}" fill-rule="evenodd" d="{body} {play}"/>'
    return (
        f'<rect x="148" y="246" width="728" height="532" rx="24" fill="{fill}"/>'
        f'<path fill="{mark}" d="{play}"/>'
    )


def svg(name: str, body: str) -> None:
    head = '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">'
    (OUT / f"{name}.svg").write_text(f"{head}{body}</svg>\n")


def png(name: str, body: str) -> None:
    """At four times the size Android shows it, for the densest screens."""
    svg(name, body)
    drawing = OUT / f"{name}.svg"
    subprocess.run(["rsvg-convert", "-w", "432", "-o", drawing.with_suffix(".png"), drawing], check=True)
    drawing.unlink()


def rounded(inset: float, radius: float) -> str:
    """The drawing on a rounded square, `inset` from the edges."""
    scale = (1024 - 2 * inset) / 1024
    return (
        f'<defs><clipPath id="c"><rect width="1024" height="1024" rx="{radius / scale:g}"/></clipPath></defs>'
        f'<g transform="translate({inset:g} {inset:g}) scale({scale:g})" clip-path="url(#c)">'
        f'<rect width="1024" height="1024" fill="{FILM}"/>{holes(HOLE)}{frame(AMBER, FILM)}</g>'
    )


OUT.mkdir(parents=True, exist_ok=True)
# iOS masks the square itself.
svg("full", f'<rect width="1024" height="1024" fill="{FILM}"/>{holes(HOLE)}{frame(AMBER, FILM)}')
# Windows and Linux show it as it is.
svg("round", rounded(32, 200))
# macOS: 824 of 1024.
svg("inset", rounded(100, 185))
# Android masks and moves two layers: 72 of 108 dp show, 66 are safe.
near = 66 / 108
far = 72 / 108
png(
    "background",
    f'<rect width="1024" height="1024" fill="{FILM}"/>'
    f'<g transform="translate({512 * (1 - far):g} {512 * (1 - far):g}) scale({far:g})">{holes(HOLE)}</g>',
)
layer = '<g transform="translate({o:g} {o:g}) scale({s:g})">{b}</g>'
small = near * 0.92
png("foreground", layer.format(o=512 * (1 - small), s=small, b=frame(AMBER, FILM)))
png("monochrome", layer.format(o=512 * (1 - small), s=small, b=frame("#ffffff", None)))
