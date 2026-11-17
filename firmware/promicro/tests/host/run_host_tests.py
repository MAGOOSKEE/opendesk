#!/usr/bin/env python3
"""Compiles firmware/promicro/config.h for the PC (g++, clang++ or MSVC) and checks its descriptor parser:
the descriptors Rust produces must be accepted, bad ones refused with the right reason.

    python run_host_tests.py
"""
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import descriptor as D  # noqa: E402


def compile_driver(out):
    src = os.path.join(HERE, "parse_driver.cpp")
    shim = os.path.join(HERE, "shim")
    for cxx in ("g++", "clang++", "c++"):
        if shutil.which(cxx):
            return subprocess.run([cxx, "-std=c++17", "-I", shim, "-o", out, src]).returncode == 0
    vs = r"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
    if os.path.exists(vs):
        cmd = f'"{vs}" >nul 2>&1 && cl /nologo /EHsc /std:c++17 /I "{shim}" /Fe:"{out}" /Fo:"{out}.obj" "{src}"'
        return subprocess.run(cmd, shell=True, cwd=tempfile.gettempdir(), stdout=subprocess.DEVNULL).returncode == 0
    print("no C++ compiler found (g++, clang++ or MSVC)")
    return False


def parse(exe, blob):
    p = subprocess.run([exe], input=blob.hex() + "\n", capture_output=True, text=True)
    return p.stdout.strip().splitlines()[0]


def main():
    d = tempfile.mkdtemp()
    exe = os.path.join(d, "parse_driver.exe" if os.name == "nt" else "parse_driver")
    if not compile_driver(exe):
        return 2
    fails = []

    def expect(name, blob, want):
        got = parse(exe, blob)
        ok = got.startswith(want)
        print(("  ok    " if ok else "  FAIL  ") + f"{name}: {got}")
        if not ok:
            fails.append(name)
            print(f"        wanted: {want}")

    b = D.build
    tail0 = "enc=0 sl=0 pages=1 ind=0 scr=0:"
    expect("factory", D.FACTORY, "OK name=OpenDesk role=1 keys=15 grid=3x5 matrix=0 diode=0 nGrid=15 nX=0 " + tail0)
    expect("matrix", D.GOLDEN["matrix"][1],
           "OK name=Matrix role=1 keys=6 grid=2x3 matrix=1 diode=2 nGrid=6 nX=0 enc=0 sl=0 pages=2 ind=1")
    expect("oled", D.GOLDEN["oled"][1],
           "OK name=Wheel Pad role=1 keys=3 grid=1x2 matrix=0 diode=0 nGrid=2 nX=1 enc=1 sl=2 pages=3 ind=3 scr=2:60:16x4 buz=9")
    expect("lcd par + strip", D.GOLDEN["lcdpar_strip"][1],
           "OK name=Lcd Deck role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=2 ind=2 scr=5:0:16x2")
    rich = b(name="Desk", role=3, grid=(2, 3), keys=("matrix", 1, [4, 5], [6, 7, 8]),
             encoders=[(9, 10, 14, 0), (15, 16, D.NONE, 3)], sliders=[(18, 1)], pages=3,
             indicator=("leds", [19, 20, 21], True), screen=(1, 0x3C, 2, 3), buzzer=(0, 1))
    expect("rich: matrix, 2 encoders, slider, leds, oled, buzzer", rich,
           "OK name=Desk role=3 keys=7 grid=2x3 matrix=1 diode=1 nGrid=6 nX=1 enc=2 sl=1 pages=3 ind=1 scr=1:60:16x8 buz=0")
    expect("unknown tag is skipped", b(extra=bytes([200, 3, 1, 2, 3])), "OK")
    tft = (6, 240, 0, 64, 1, 17, 16, 20, 21, 1)
    expect("TFT screen is ignored, not an error", b(screen=tft),
           "OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 " + tail0)
    expect("screen indicator on a TFT falls back to none", b(indicator=("screen",), screen=tft),
           "OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 " + tail0)
    expect("lcd i2c 20x4", b(screen=(4, 0x27, 20, 4, 2, 3)),
           "OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=1 ind=0 scr=4:39:20x4")
    pins = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 14, 15, 16, 18, 19, 20, 21]
    expect("30 keys (5x6 matrix)", b(grid=(5, 6), keys=("matrix", 1, pins[:5], pins[5:11])), "OK")
    expect("64 keys (8x8 matrix) cannot be stored in 34 slots", b(grid=(8, 8), keys=("matrix", 1, pins[:8], pins[8:16])), "ERR slots")
    expect("keys with a NONE pin are allowed", b(grid=(1, 3), keys=("direct", [4, D.NONE, 6])), "OK")
    # 8 pages x (2 keys + 1 encoder button... ) = 8 x 5 = 40 > 34 is refused, 6 pages x 5 = 30 fits
    expect("30 of 34 slots", b(keys=("direct", [4, 5]), encoders=[(6, 7, 8, 0)], pages=6), "OK")
    expect("40 of 34 slots", b(keys=("direct", [4, 5]), encoders=[(6, 7, 8, 0)], pages=8), "ERR slots")

    expect("bad magic", b"XD" + D.FACTORY[2:], "ERR magic")
    expect("bad version", D.FACTORY[:2] + bytes([2]) + D.FACTORY[3:], "ERR version")
    expect("length field wrong", D.FACTORY[:3] + bytes([D.FACTORY[3] + 1]) + D.FACTORY[4:], "ERR length")
    expect("too short", b"OD\x01", "ERR length")
    expect("truncated tlv", b"OD" + bytes([1, 3, 1, 9, 65]), "ERR truncated")
    expect("duplicate pin", b(keys=("direct", [4, 4])), "ERR dup pin")
    expect("pin 11 does not exist", b(keys=("direct", [4, 11])), "ERR pin")
    expect("pin 17 does not exist", b(keys=("direct", [4, 17])), "ERR pin")
    expect("pin 22 does not exist", b(keys=("direct", [4, 22])), "ERR pin")
    expect("no keys at all", b(grid=(0, 0), keys=("direct", [])), "ERR keys")
    expect("grid does not match direct keys", b(grid=(2, 2), keys=("direct", [4, 5, 6])), "ERR grid")
    expect("grid does not match matrix", b(grid=(3, 2), keys=("matrix", 1, [4, 5], [6, 7, 8])), "ERR grid")
    expect("matrix diode 3", b(grid=(2, 3), keys=("matrix", 3, [4, 5], [6, 7, 8])), "ERR matrix")
    expect("matrix pin none", b(grid=(2, 3), keys=("matrix", 1, [4, D.NONE], [6, 7, 8])), "ERR matrix")
    expect("pages 0", b(pages=0), "ERR pages")
    expect("pages 9", b(pages=9), "ERR pages")
    expect("leds do not match pages", b(pages=2, indicator=("leds", [6], False)), "ERR leds")
    expect("strip shorter than pages", b(pages=3, indicator=("strip", 6, 2)), "ERR strip")
    expect("strip too long for this firmware", b(pages=2, indicator=("strip", 6, 17)), "ERR strip")
    expect("screen indicator without a screen", b(pages=2, indicator=("screen",)), "ERR no screen")
    expect("slider on a digital pin", b(sliders=[(9, 0)]), "ERR slider pin")
    expect("five sliders", b(sliders=[(18, 0)] * 5), "ERR sliders")
    expect("five encoders", b(encoders=[(0, 1, D.NONE, 0)] * 5), "ERR encoders")
    expect("encoder without pin B", b(encoders=[(6, D.NONE, D.NONE, 0)]), "ERR encoder")
    expect("encoder pins collide with keys", b(encoders=[(4, 6, D.NONE, 0)]), "ERR dup pin")
    expect("I2C OLED needs pins 2 and 3", b(keys=("direct", [2, 5]), screen=(1, 0x3C, 2, 3)), "ERR dup pin")
    expect("OLED address out of range", b(screen=(1, 0x00, 2, 3)), "ERR addr")
    expect("lcd with 5 rows", b(screen=(4, 0x27, 20, 5, 2, 3)), "ERR lcd size")
    expect("parallel lcd pin clash", b(screen=(5, 16, 2, 4, 8, 9, 10, 14, 15)), "ERR dup pin")
    expect("buzzer pin clash", b(buzzer=(4, 0)), "ERR dup pin")
    expect("name with a control character", b(name="a\x01b"), "ERR name")
    expect("name too long", b(name="x" * 21), "ERR name")
    print(f"\n{len(fails)} failed")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
