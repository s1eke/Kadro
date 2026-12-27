#!/usr/bin/env python3
"""Lists the icons in assets/icons/ for TypeScript: writes src/ui/icons.ts.

With --unused it names those no code asks for instead.
"""

import re
import sys
from pathlib import Path

APP = Path(__file__).resolve().parent.parent
names = sorted(path.stem for path in (APP / "assets" / "icons").glob("*.svg"))

if "--unused" in sys.argv:
    code = "\n".join(
        path.read_text()
        for path in [*APP.glob("*.tsx"), *(APP / "src").rglob("*.ts*")]
        if path.name != "icons.ts"
    )
    print("\n".join(name for name in names if not re.search(rf'"{re.escape(name)}"', code)))
    sys.exit()


def variable(name: str) -> str:
    head, *rest = name.split("-")
    word = head + "".join(part.capitalize() for part in rest)
    return f"{word}Icon"


lines = ["// Written by tools/icons.py from assets/icons/. Do not edit.", ""]
lines += [f'import {variable(name)} from "../../assets/icons/{name}.svg";' for name in names]
lines += ["", "export const icons = {"]
lines += [f'  "{name}": {variable(name)},' for name in names]
lines += ["};", "", "export type IconName = keyof typeof icons;", ""]
(APP / "src" / "ui" / "icons.ts").write_text("\n".join(lines))
