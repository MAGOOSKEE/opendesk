#!/usr/bin/env python3
"""Writes THIRD-PARTY-NOTICES.md: what OpenDesk ships that other people wrote, and under which licences.

Run from the repository root after changing dependencies or bundled assets:

    python3 scripts/gen_notices.py [target-triple ...]

The Rust list is what `cargo tree` says is linked into the app for those targets (the current machine by default), so
each release package lists its own libraries. The copy in the repository is the Windows one.
"""
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

HEAD = """# Third-party notices

OpenDesk itself is under the [PolyForm Noncommercial License 1.0.0](LICENSE). It includes the work below, each under
its own licence.

## User interface toolkit: Slint

The window is built with [Slint](https://slint.dev), used under the Slint Royalty-free Desktop, Mobile, and Web
Applications License, version 2.0. The attribution it asks for is in the app under **Options > About**.

## Icons: Material Symbols

Key icons are Google's [Material Symbols](https://github.com/google/material-design-icons), under the Apache License
2.0. The full licence text is in `licenses/LICENSE-APACHE-2.0.txt`.

## Typeface: Lexend

Copyright 2019 The Lexend Project Authors (https://github.com/googlefonts/lexend). Licensed under the SIL Open Font
License, version 1.1; the full text is in `licenses/OFL-1.1.txt`.

## Board firmware

The bundled firmware is built with, and includes parts of:

| Project | Used for | Licence |
| --- | --- | --- |
| [Arduino AVR core](https://github.com/arduino/ArduinoCore-avr) | Pro Micro | LGPL-2.1-or-later |
| [HID-Project](https://github.com/NicoHood/HID) by NicoHood | Pro Micro keyboard and media keys | MIT |
| [arduino-pico](https://github.com/earlephilhower/arduino-pico) | Pico | LGPL-2.1-or-later |
| [Adafruit TinyUSB](https://github.com/adafruit/Adafruit_TinyUSB_Arduino) | Pico USB | MIT |
| [Adafruit GFX](https://github.com/adafruit/Adafruit-GFX-Library) | Pico colour screens | BSD-2-Clause |
| [Adafruit ST7735 and ST7789](https://github.com/adafruit/Adafruit-ST7735-Library) | Pico colour screens | MIT |
| [Adafruit ILI9341](https://github.com/adafruit/Adafruit_ILI9341) | Pico colour screens | BSD |

The firmware sources are in `firmware/`, so it can be rebuilt with changed versions of those libraries.

## Rust libraries

Each library keeps its own copyright and licence; the source of every version listed is on https://crates.io.

| Library | Version | Licence |
| --- | --- | --- |
"""


def libraries(targets):
    rows = set()
    for target in targets or [None]:
        cmd = ["cargo", "tree", "--offline", "-p", "opendesk", "-e", "normal", "--prefix", "none", "--format", "{p}|{l}"]
        if target:
            cmd += ["--target", target]
        for line in subprocess.check_output(cmd, cwd=ROOT, text=True, encoding="utf-8").splitlines():
            package, _, licence = line.partition("|")
            parts = package.split()
            # "name vX.Y.Z (path)"; our own crates are the ones with a local path.
            if len(parts) < 2 or parts[0] in ("opendesk", "opendesk-device"):
                continue
            rows.add((parts[0], parts[1].lstrip("v"), licence.replace(" (*)", "").strip() or "see its repository"))
    return sorted(rows)


def main():
    targets = sys.argv[1:]
    rows = libraries(targets)
    body = "".join(f"| {n} | {v} | {lic.replace('|', '/')} |\n" for n, v, lic in rows)
    where = ", ".join(targets) if targets else "this machine's platform"
    text = HEAD.replace("on https://crates.io.\n", f"on https://crates.io. This list is for {where}.\n") + body
    (ROOT / "THIRD-PARTY-NOTICES.md").write_text(text, encoding="utf-8", newline="\n")
    print(f"THIRD-PARTY-NOTICES.md: {len(rows)} libraries for {where}")


if __name__ == "__main__":
    main()
