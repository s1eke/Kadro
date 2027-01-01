#!/usr/bin/env python3
"""Draws the app icon: a play mark between the corner marks of a viewfinder.

Each system masks or insets an icon in its own way, so the same drawing goes
into several files under assets/app-icon/. Run it again after a change here.
Android's layers have to be PNG: `rsvg-convert` (librsvg2-bin) makes those.

It is shrunk to as little as 16 pixels. The marks begin and end on multiples of
128, which are whole pixels at 16, 24, 32, 48 and 64, and so does the play mark
at its left. The marks are 86 wide, which is two pixels at 24.
"""

import subprocess
from pathlib import Path

WHITE = "#ffffff"
AMBER = "#ffb22e"

OUT = Path(__file__).resolve().parent.parent / "assets" / "app-icon"


def sign(marks: str, play: str) -> str:
    """The four marks, each a quarter turn after the other, and the play mark with its weight in the middle."""
    corner = "M128 384 V304 A176 176 0 0 1 304 128 H384 V214 H304 A90 90 0 0 0 214 304 V384 Z"
    corners = "".join(f'<path d="{corner}" transform="rotate({turn} 512 512)"/>' for turn in (0, 90, 180, 270))
    mark = "M384 365 A36 36 0 0 1 437 334 L702 481 A36 36 0 0 1 702 543 L437 690 A36 36 0 0 1 384 659 Z"
    return f'<g fill="{marks}">{corners}</g><path fill="{play}" d="{mark}"/>'


def ground(shape: str) -> str:
    """A shape, nearly black, on which a little light falls from two sides."""
    defs = gradient("linear", "ground", 'x2="0" y2="1"', [(0, "#17171d", 1), (1, "#0b0b0e", 1)])
    body = f'<{shape} fill="url(#ground)"/>'
    for name, colour, strength, x, y, reach in (
        ("cold", "#4a5fd0", 0.42, 90, 40, 780),
        ("warm", "#b0457f", 0.33, 980, 980, 720),
    ):
        # So many steps because fewer are seen as rings.
        fall = [(step / 8, colour, strength * (1 - (step / 8) ** 2) ** 3) for step in range(9)]
        place = f'gradientUnits="userSpaceOnUse" cx="{x}" cy="{y}" r="{reach}"'
        defs += gradient("radial", name, place, fall)
        body += f'<{shape} fill="url(#{name})"/>'
    return f"<defs>{defs}</defs>{body}"


def gradient(kind: str, name: str, place: str, stops: list[tuple[float, str, float]]) -> str:
    inside = "".join(
        f'<stop offset="{at:g}" stop-color="{colour}" stop-opacity="{opacity:.3g}"/>' for at, colour, opacity in stops
    )
    return f'<{kind}Gradient id="{name}" {place}>{inside}</{kind}Gradient>'


def rounded(radius: float) -> str:
    """The icon on a rounded square, with an edge that parts it from a dark ground."""
    light = gradient("linear", "edge", 'x2="0" y2="1"', [(0, WHITE, 0.2), (1, WHITE, 0.07)])
    edge = f'<rect x="6" y="6" width="1012" height="1012" rx="{radius - 6:g}" fill="none" stroke="url(#edge)"'
    shape = f'rect width="1024" height="1024" rx="{radius:g}"'
    return f'{ground(shape)}<defs>{light}</defs>{edge} stroke-width="12"/>{sign(WHITE, AMBER)}'


def smaller(scale: float, body: str) -> str:
    """In the middle, with room around it."""
    room = 512 * (1 - scale)
    return f'<g transform="translate({room:g} {room:g}) scale({scale:g})">{body}</g>'


def svg(name: str, body: str) -> None:
    head = '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">'
    (OUT / f"{name}.svg").write_text(f"{head}{body}</svg>\n")


def png(name: str, body: str) -> None:
    """At four times the size Android shows it, for the densest screens."""
    svg(name, body)
    drawing = OUT / f"{name}.svg"
    subprocess.run(["rsvg-convert", "-w", "432", "-o", drawing.with_suffix(".png"), drawing], check=True)
    drawing.unlink()


OUT.mkdir(parents=True, exist_ok=True)
# iOS masks the square itself.
svg("full", ground('rect width="1024" height="1024"') + sign(WHITE, AMBER))
# Windows and Linux show it as it is.
svg("round", rounded(220))
# macOS: 824 of 1024.
size = 824 / 1024
svg("inset", smaller(size, rounded(185 / size)))
# Android masks and moves two layers: 72 of 108 dp show, 66 are safe.
shown, safe = 72 / 108, 66 / 108
png("background", smaller(shown, ground('rect x="-256" y="-256" width="1536" height="1536"')))
png("foreground", smaller(safe, sign(WHITE, AMBER)))
png("monochrome", smaller(safe, sign(WHITE, WHITE)))
