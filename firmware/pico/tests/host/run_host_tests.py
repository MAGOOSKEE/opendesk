#!/usr/bin/env python3
"""Compiles firmware/pico/config.h for the PC (g++, clang++ or MSVC) and checks its descriptor parser:
the descriptors Rust produces must be accepted, bad ones refused with the right reason. Pico specifics covered:
GPIO legality (0-22, 26-28), I2C pin pairs, SPI TFT pins, the 256 action limit and the 64 pixel strip.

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


def compile_driver(out, defs=()):
    src = os.path.join(HERE, "parse_driver.cpp")
    shim = os.path.join(HERE, "shim")
    for cxx in ("g++", "clang++", "c++"):
        if shutil.which(cxx):
            return subprocess.run([cxx, "-std=c++17", *[f"-D{d}" for d in defs], "-I", shim, "-o", out, src]).returncode == 0
    vs = r"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
    if os.path.exists(vs):
        dflags = " ".join(f"/D{d}" for d in defs)
        cmd = f'"{vs}" >nul 2>&1 && cl /nologo /EHsc /std:c++17 /D_CRT_SECURE_NO_WARNINGS {dflags} /I "{shim}" /Fe:"{out}" /Fo:"{out}.obj" "{src}"'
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

    def expect(name, blob, want, exe=exe):
        got = parse(exe, blob)
        ok = got.startswith(want)
        print(("  ok    " if ok else "  FAIL  ") + f"{name}: {got}")
        if not ok:
            fails.append(name)
            print(f"        wanted: {want}")

    b = D.build
    tail0 = "enc=0 sl=0 pages=1 ind=0 scr=0:"
    base2 = "OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 "
    expect("factory", D.FACTORY, "OK name=OpenDesk role=1 keys=15 grid=3x5 matrix=0 diode=0 nGrid=15 nX=0 " + tail0)
    expect("matrix", D.GOLDEN["matrix"][1],
           "OK name=Matrix role=1 keys=6 grid=2x3 matrix=1 diode=2 nGrid=6 nX=0 enc=0 sl=0 pages=2 ind=1")
    # The golden OLED descriptor says sda=2 scl=3: GP2/GP3 are I2C1. (Its sliders are on pins 18 and 19: not analog
    # on a Pico, so the Pro Micro golden bytes are refused here; the Rust crate rejects them for Chip::Pico too.)
    expect("oled golden: sliders on 18/19 are not ADC pins here", D.GOLDEN["oled"][1], "ERR slider pin")
    oled = b(name="Wheel Pad", grid=(1, 2), keys=("direct", [4, 5]), encoders=[(6, 7, 8, 0)],
             sliders=[(26, 0), (27, 1)], pages=3, indicator=("screen",), screen=(2, 0x3C, 2, 3), buzzer=(9, 1))
    expect("oled, 128x32, slider GP26/27, I2C1 on GP2/GP3", oled,
           "OK name=Wheel Pad role=1 keys=3 grid=1x2 matrix=0 diode=0 nGrid=2 nX=1 enc=1 sl=2 pages=3 ind=3 scr=2:60:16x4 buz=9 i2c=1/2/3")
    expect("lcd par + strip", D.GOLDEN["lcdpar_strip"][1],
           "OK name=Lcd Deck role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=2 ind=2 scr=5:0:16x2")
    rich = b(name="Desk", role=3, grid=(2, 3), keys=("matrix", 1, [4, 5], [6, 7, 8]),
             encoders=[(9, 10, 14, 0), (15, 16, D.NONE, 3)], sliders=[(26, 1)], pages=3,
             indicator=("leds", [19, 20, 21], True), screen=(1, 0x3C, 0, 1), buzzer=(2, 1))
    expect("rich: matrix, 2 encoders, slider, leds, oled on I2C0 GP0/GP1, buzzer", rich,
           "OK name=Desk role=3 keys=7 grid=2x3 matrix=1 diode=1 nGrid=6 nX=1 enc=2 sl=1 pages=3 ind=1 scr=1:60:16x8 buz=2 i2c=0/0/1")
    expect("unknown tag is skipped", b(extra=bytes([200, 3, 1, 2, 3])), "OK")

    # TFTs: width16, height16, cs, dc, rst, backlight, rotation
    tft = (6, 240, 0, 64, 1, 17, 16, 20, 21, 1)   # ST7789 240x320, rotation 1 -> 320x240 -> 40x30 cells
    expect("ST7789 TFT, rotated: 40 columns, 30 rows", b(screen=tft), base2 + "enc=0 sl=0 pages=1 ind=0 scr=6:0:40x30 buz=255 i2c=0/0/0 tft=240x320/1")
    expect("screen indicator on a TFT", b(indicator=("screen",), screen=tft), base2 + "enc=0 sl=0 pages=1 ind=3 scr=6:")
    expect("ILI9341 240x320, no rotation: 30x40", b(screen=(7, 240, 0, 64, 1, 17, 16, 20, 21, 0)), base2 + "enc=0 sl=0 pages=1 ind=0 scr=7:0:30x40")
    expect("ST7735 128x160: 16x20", b(screen=(8, 128, 0, 160, 0, 17, 16, 20, 21, 0)), base2 + "enc=0 sl=0 pages=1 ind=0 scr=8:0:16x20")
    expect("TFT pins claim SPI0 SCK/MOSI (GP18, GP19)", b(keys=("direct", [18, 5]), screen=tft), "ERR dup pin")
    expect("TFT with a clashing CS pin", b(keys=("direct", [17, 5]), screen=tft), "ERR dup pin")
    expect("TFT without reset and backlight (0xFF)", b(screen=(6, 240, 0, 240, 0, 17, 16, D.NONE, D.NONE, 0)), base2 + "enc=0 sl=0 pages=1 ind=0 scr=6:0:30x30")
    expect("TFT without CS", b(screen=(6, 240, 0, 240, 0, D.NONE, 16, 20, 21, 0)), "ERR tft pin")
    expect("TFT params too short", b(screen=(6, 240, 0, 64, 1, 17, 16)), "ERR screen")
    expect("TFT size nonsense", b(screen=(6, 4, 0, 64, 1, 17, 16, 20, 21, 1)), "ERR tft size")
    expect("custom screen kind 9 is ignored", b(screen=(9, 1, 2, 3)), base2 + tail0)
    expect("unknown screen kind 42 is ignored", b(screen=(42, 1, 2, 3)), base2 + tail0)

    expect("lcd i2c 20x4 on GP4/GP5 (I2C0)", b(keys=("direct", [6, 7]), screen=(4, 0x27, 20, 4, 4, 5)),
           base2 + "enc=0 sl=0 pages=1 ind=0 scr=4:39:20x4 buz=255 i2c=0/4/5")
    expect("i2c pins left at 0xFF use GP4/GP5", b(keys=("direct", [6, 7]), screen=(1, 0x3C, D.NONE, D.NONE)),
           base2 + "enc=0 sl=0 pages=1 ind=0 scr=1:60:16x8 buz=255 i2c=0/4/5")
    expect("i2c pins on GP26/GP27 (I2C1)", b(screen=(2, 0x3C, 26, 27)), base2 + "enc=0 sl=0 pages=1 ind=0 scr=2:60:16x4 buz=255 i2c=1/26/27")
    expect("i2c: SDA and SCL not a pair", b(screen=(1, 0x3C, 4, 6)), "ERR i2c pins")
    expect("i2c: SCL below SDA", b(screen=(1, 0x3C, 5, 4)), "ERR i2c pins")
    expect("i2c: GP22/GP23 cannot pair (GP23 does not exist)", b(screen=(1, 0x3C, 22, 23)), "ERR i2c pins")
    expect("i2c: SDA on an odd pin", b(screen=(1, 0x3C, 7, 8)), "ERR i2c pins")
    expect("i2c: only one pin given", b(screen=(1, 0x3C, 4, D.NONE)), "ERR i2c pins")
    expect("i2c pins clash with a key", b(keys=("direct", [4, 5]), screen=(1, 0x3C, 4, 5)), "ERR dup pin")

    # 23 usable GPIOs + 3 ADC pins
    pins = list(range(0, 23)) + [26, 27, 28]
    m8 = b(grid=(8, 8), keys=("matrix", 1, pins[:8], pins[8:16]))
    expect("24 keys (4x6 matrix)", b(grid=(4, 6), keys=("matrix", 1, pins[:4], pins[4:10])), "OK")
    expect("64 keys (8x8 matrix), one page", m8, "OK name=Test role=1 keys=64")
    expect("64 keys on 4 pages fits exactly (256 actions)", b(grid=(8, 8), keys=("matrix", 1, pins[:8], pins[8:16]), pages=4), "OK name=Test role=1 keys=64")
    expect("64 keys on 5 pages is too many actions (320 > 256)", b(grid=(8, 8), keys=("matrix", 1, pins[:8], pins[8:16]), pages=5), "ERR slots")
    expect("65 keys", b(grid=(5, 13), keys=("matrix", 1, pins[:5], pins[5:18])), "ERR keys")
    expect("direct keys on all 26 usable pins", b(grid=(2, 13), keys=("direct", pins)), "OK name=Test role=1 keys=26")
    expect("keys with a NONE pin are allowed", b(grid=(1, 3), keys=("direct", [4, D.NONE, 6])), "OK")
    expect("matrix without diodes (0) and diodes on the row (2)", b(grid=(2, 3), keys=("matrix", 0, [4, 5], [6, 7, 8])), "OK")
    expect("8 pages x 32 inputs = 256 actions (the limit)", b(grid=(4, 8), keys=("matrix", 1, pins[:4], pins[4:12]), pages=8), "OK name=Test role=1 keys=32")
    expect("8 pages x 33 inputs = 264 actions", b(grid=(3, 11), keys=("matrix", 1, pins[:3], pins[3:14]), pages=8), "ERR slots")

    expect("bad magic", b"XD" + D.FACTORY[2:], "ERR magic")
    expect("bad version", D.FACTORY[:2] + bytes([2]) + D.FACTORY[3:], "ERR version")
    expect("length field wrong", D.FACTORY[:3] + bytes([D.FACTORY[3] + 1]) + D.FACTORY[4:], "ERR length")
    expect("too short", b"OD\x01", "ERR length")
    expect("truncated tlv", b"OD" + bytes([1, 3, 1, 9, 65]), "ERR truncated")
    expect("duplicate pin", b(keys=("direct", [4, 4])), "ERR dup pin")
    expect("pin 11 exists on the Pico", b(keys=("direct", [4, 11])), "OK")
    expect("pin 22 exists on the Pico", b(keys=("direct", [4, 22])), "OK")
    expect("pin 23 does not exist (SMPS mode)", b(keys=("direct", [4, 23])), "ERR pin")
    expect("pin 25 does not exist (on board LED)", b(keys=("direct", [4, 25])), "ERR pin")
    expect("pin 29 does not exist", b(keys=("direct", [4, 29])), "ERR pin")
    expect("pin 99 does not exist", b(keys=("direct", [4, 99])), "ERR pin")
    expect("no keys at all", b(grid=(0, 0), keys=("direct", [])), "ERR keys")
    expect("grid does not match direct keys", b(grid=(2, 2), keys=("direct", [4, 5, 6])), "ERR grid")
    expect("grid does not match matrix", b(grid=(3, 2), keys=("matrix", 1, [4, 5], [6, 7, 8])), "ERR grid")
    expect("matrix diode 3", b(grid=(2, 3), keys=("matrix", 3, [4, 5], [6, 7, 8])), "ERR matrix")
    expect("matrix pin none", b(grid=(2, 3), keys=("matrix", 1, [4, D.NONE], [6, 7, 8])), "ERR matrix")
    expect("pages 0", b(pages=0), "ERR pages")
    expect("pages 9", b(pages=9), "ERR pages")
    expect("leds do not match pages", b(pages=2, indicator=("leds", [6], False)), "ERR leds")
    expect("strip shorter than pages", b(pages=3, indicator=("strip", 6, 2)), "ERR strip")
    expect("strip of 64 pixels", b(pages=2, indicator=("strip", 6, 64)), "OK")
    expect("strip too long for this firmware", b(pages=2, indicator=("strip", 6, 65)), "ERR strip")
    expect("screen indicator without a screen", b(pages=2, indicator=("screen",)), "ERR no screen")
    expect("slider on a digital pin", b(sliders=[(9, 0)]), "ERR slider pin")
    expect("slider on the Pro Micro's A0 (pin 18)", b(sliders=[(18, 0)]), "ERR slider pin")
    expect("slider on GP29 (VSYS sense)", b(sliders=[(29, 0)]), "ERR slider pin")
    expect("three sliders on GP26-28", b(sliders=[(26, 0), (27, 1), (28, 0)]), base2 + "enc=0 sl=3")
    expect("five sliders", b(sliders=[(26, 0)] * 5), "ERR sliders")
    expect("two sliders on the same pin", b(sliders=[(26, 0), (26, 0)]), "ERR dup pin")
    expect("five encoders", b(encoders=[(0, 1, D.NONE, 0)] * 5), "ERR encoders")
    expect("four encoders with buttons", b(encoders=[(6, 7, 8, 0), (9, 10, 11, 1), (12, 13, 14, 2), (15, 16, 17, 3)]),
           "OK name=Test role=1 keys=6 grid=1x2 matrix=0 diode=0 nGrid=2 nX=4 enc=4")
    expect("encoder without pin B", b(encoders=[(6, D.NONE, D.NONE, 0)]), "ERR encoder")
    expect("encoder pins collide with keys", b(encoders=[(4, 6, D.NONE, 0)]), "ERR dup pin")
    expect("OLED address out of range", b(screen=(1, 0x00, 4, 5)), "ERR addr")
    expect("lcd with 5 rows", b(screen=(4, 0x27, 20, 5, 4, 5)), "ERR lcd size")
    expect("parallel lcd pin clash", b(screen=(5, 16, 2, 4, 8, 9, 10, 14, 15)), "ERR dup pin")
    expect("parallel lcd on free pins", b(screen=(5, 16, 2, 6, 7, 8, 9, 10, 11)), base2 + "enc=0 sl=0 pages=1 ind=0 scr=5:0:16x2")
    expect("buzzer pin clash", b(buzzer=(4, 0)), "ERR dup pin")
    expect("buzzer on a free pin", b(buzzer=(15, 1)), "OK")
    expect("name with a control character", b(name="a\x01b"), "ERR name")
    expect("name too long", b(name="x" * 21), "ERR name")
    big = b(name="Big", extra=bytes([200, 100]) + bytes(100))
    expect("a descriptor close to the 192 byte limit", big, "OK name=Big")

    # The same parser compiled without the TFT libraries must leave kinds 6-8 out, like any unknown kind.
    exe2 = os.path.join(d, "parse_driver_notft.exe" if os.name == "nt" else "parse_driver_notft")
    if compile_driver(exe2, ["OD_NO_TFT"]):
        expect("no-TFT build ignores an ST7789", b(screen=tft), base2 + tail0, exe=exe2)
        expect("no-TFT build ignores a screen indicator on a TFT", b(indicator=("screen",), screen=tft), base2 + "enc=0 sl=0 pages=1 ind=0 scr=0:", exe=exe2)
        expect("no-TFT build still drives an OLED", b(keys=("direct", [6, 7]), screen=(1, 0x3C, 4, 5)), base2 + "enc=0 sl=0 pages=1 ind=0 scr=1:", exe=exe2)
    else:
        fails.append("compile without TFT")
    print(f"\n{len(fails)} failed")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
