#!/usr/bin/env python3
"""Compiles firmware/pico/config.h for the PC (g++, clang++ or MSVC) and checks its descriptor parser:
the descriptors Rust produces must be accepted, bad ones refused with the right reason. Pico specifics covered:
GPIO legality (0-22, 26-28), I2C pin pairs, SPI TFT pins, the 256 action limit and the 64 pixel strip.

    python run_host_tests.py
"""
import os
import re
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


def ask(exe, cmd):
    """One text command of parse_driver.cpp (ROW, CLIP, BAR, NOAPP, COLS64 ...)."""
    p = subprocess.run([exe], input=cmd + "\n", capture_output=True, text=True)
    return p.stdout.strip().splitlines()[0]


def logo_arrays(path):
    """The byte arrays of opendesk_logo.h, parsed in Python (an independent reading of the bitmap)."""
    src = open(path, encoding="utf-8").read()
    out = {}
    for name, body in re.findall(r"static const uint8_t (\w+)\[\d+\] PROGMEM = \{(.*?)\};", src, re.S):
        out[name] = bytes(int(x, 16) for x in re.findall(r"0x[0-9A-Fa-f]{2}", body))
    return out


def page_bytes(bmp, w, h):
    """SSD1306 page bytes of a row-major 1 bit bitmap: bit k of page p, column x is the pixel at (x, 8p + k)."""
    out = bytearray()
    for p in range(h // 8):
        for x in range(w):
            v = 0
            for k in range(8):
                y = p * 8 + k
                if bmp[y * (w // 8) + x // 8] >> (7 - x % 8) & 1:
                    v |= 1 << k
            out.append(v)
    return bytes(out)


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
    expect("nine encoders", b(encoders=[(0, 1, D.NONE, 0)] * 9), "ERR encoders")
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

    # ---- v2.1: LED fill modes ----
    leds_head = "OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=2 ind=1 scr=0:0:0x0 buz=255 i2c=0/0/0 tft=0x0/0 "
    expect("plain LEDs, single (flags 0)", b(pages=2, indicator=("leds", [6, 7], False)), leds_head + "ledlow=0 ledfill=0")
    expect("plain LEDs, fill", b(pages=2, indicator=("leds", [6, 7], False, True)), leds_head + "ledlow=0 ledfill=1")
    expect("plain LEDs, active low and fill", b(pages=2, indicator=("leds", [6, 7], True, True)), leds_head + "ledlow=1 ledfill=1")
    strip_head = "OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=3 ind=2 scr=0:0:0x0 buz=255 i2c=0/0/0 tft=0x0/0 ledlow=0 ledfill=0 "
    expect("strip without a flags byte (v2.0): single", b(pages=3, indicator=("strip", 6, 5)), strip_head + "stripfill=0")
    expect("strip with a flags byte, no fill", b(pages=3, indicator=("strip", 6, 5, False)), strip_head + "stripfill=0")
    expect("strip, fill", b(pages=3, indicator=("strip", 6, 5, True)), strip_head + "stripfill=1")
    expect("strip still needs count >= pages with a flags byte", b(pages=3, indicator=("strip", 6, 2, True)), "ERR strip")
    expect("buzzer flags are kept (click + UI sounds)", b(buzzer=(15, 3)),
           "OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=1 ind=0 scr=0:0:0x0 buz=15 i2c=0/0/0 tft=0x0/0 ledlow=0 ledfill=0 stripfill=0 buzf=3")

    # ---- v2.1: media display without grid keys ----
    k0 = dict(name="Panel", role=2, grid=(0, 0), keys=None)
    expect("zero keys: role 2, one encoder with a push button", b(encoders=[(9, 10, 14, 0)], **k0),
           "OK name=Panel role=2 keys=1 grid=0x0 matrix=0 diode=0 nGrid=0 nX=1 enc=1")
    expect("zero keys: an empty direct keys tag is the same", b(encoders=[(9, 10, 14, 0)], **{**k0, "keys": ("direct", [])}),
           "OK name=Panel role=2 keys=1 grid=0x0 matrix=0 diode=0 nGrid=0 nX=1 enc=1")
    expect("zero keys: two encoders, one button", b(encoders=[(9, 10, 14, 0), (15, 16, D.NONE, 3)], **k0),
           "OK name=Panel role=2 keys=1 grid=0x0 matrix=0 diode=0 nGrid=0 nX=1 enc=2")
    expect("zero keys: two encoders with buttons", b(encoders=[(9, 10, 14, 0), (15, 16, 17, 0)], **k0),
           "OK name=Panel role=2 keys=2 grid=0x0 matrix=0 diode=0 nGrid=0 nX=2 enc=2")
    expect("zero keys: encoders without any button (keys=0)", b(encoders=[(9, 10, D.NONE, 0)], **k0),
           "OK name=Panel role=2 keys=0 grid=0x0 matrix=0 diode=0 nGrid=0 nX=0 enc=1")
    expect("zero keys: 4 encoders with buttons, 8 pages = 8 * (4 + 8) = 96 actions",
           b(encoders=[(0, 1, 2, 0), (3, 4, 5, 0), (6, 7, 8, 0), (9, 10, 11, 0)], pages=8, indicator=("none",), **k0),
           "OK name=Panel role=2 keys=4")
    expect("zero keys: with a 20x4 LCD and a strip", b(encoders=[(9, 10, 14, 0)], pages=2, indicator=("strip", 6, 4, True),
                                                       screen=(4, 0x27, 20, 4, 4, 5), **k0),
           "OK name=Panel role=2 keys=1 grid=0x0 matrix=0 diode=0 nGrid=0 nX=1 enc=1 sl=0 pages=2 ind=2 scr=4:39:20x4")
    expect("zero keys on a deck (role 1) is refused", b(encoders=[(9, 10, 14, 0)], **{**k0, "role": 1}), "ERR keys")
    expect("zero keys on a deck + media display (role 3) is refused", b(encoders=[(9, 10, 14, 0)], **{**k0, "role": 3}), "ERR keys")
    expect("zero keys on role 0 is refused", b(encoders=[(9, 10, 14, 0)], **{**k0, "role": 0}), "ERR keys")
    expect("zero keys without an encoder is refused", b(**k0), "ERR keys")
    expect("zero keys, grid says 2x3", b(encoders=[(9, 10, 14, 0)], **{**k0, "grid": (2, 3)}), "ERR grid")
    expect("grid 0x0 but one direct key", b(encoders=[(9, 10, 14, 0)], **{**k0, "keys": ("direct", [4])}), "ERR grid")
    expect("role 2 with keys works as before", b(role=2), "OK name=Test role=2 keys=2")

    # ---- v2.1: 20x4 HD44780 (WH2004A) ----
    expect("parallel lcd 20x4", b(screen=(5, 20, 4, 6, 7, 8, 9, 10, 11)), base2 + "enc=0 sl=0 pages=1 ind=0 scr=5:0:20x4")
    expect("parallel lcd 16x4", b(screen=(5, 16, 4, 6, 7, 8, 9, 10, 11)), base2 + "enc=0 sl=0 pages=1 ind=0 scr=5:0:16x4")
    expect("lcd i2c 16x2 on 0x3F", b(keys=("direct", [6, 7]), screen=(4, 0x3F, 16, 2, 4, 5)), base2 + "enc=0 sl=0 pages=1 ind=0 scr=4:63:16x2")

    def check_ask(label, cmd, want):
        got = ask(exe, cmd)
        ok = got == want
        print(("  ok    " if ok else "  FAIL  ") + f"{label}: {cmd} -> {got}")
        if not ok:
            fails.append(f"{label}: {cmd}")
            print(f"        wanted: {want}")

    for cols_, row, want in [(16, 0, 0x00), (16, 1, 0x40), (20, 0, 0x00), (20, 1, 0x40), (20, 2, 0x14), (20, 3, 0x54),
                             (16, 2, 0x10), (16, 3, 0x50), (8, 3, 0x48)]:
        check_ask(f"HD44780 row {row} of a {cols_} column LCD", f"ROW {cols_} {row}", f"ROW 0x{want:02X}")
    # text and bars on a 20x4 grid
    for cmd, want in [("CLIP 20 4 0 0 20", 20), ("CLIP 20 4 3 0 40", 20), ("CLIP 20 4 3 19 5", 1), ("CLIP 20 4 3 5 10", 10),
                      ("CLIP 20 4 0 15 10", 5), ("CLIP 20 4 4 0 5", 0), ("CLIP 20 4 0 20 5", 0), ("CLIP 20 4 2 19 1", 1),
                      ("CLIP 16 2 1 0 40", 16), ("CLIP 16 2 2 0 1", 0), ("CLIP 20 4 1 10 0", 0)]:
        check_ask("characters that fit", cmd, f"CLIP {want}")
    for cmd, want in [("BAR 20 0", 0), ("BAR 20 50", 10), ("BAR 20 100", 20), ("BAR 20 250", 20), ("BAR 10 33", 3), ("BAR 10 35", 4),
                      ("BAR 16 25", 4), ("BAR 5 10", 1), ("BAR 5 9", 0)]:
        check_ask("filled cells of a bar", cmd, f"BAR {want}")

    # ---- v2.1: "App not found" layouts ----
    for cmd, want in [
        ("NOAPP 20 4 0", "NOAPP n=4 sign=-1 text=0|OpenDesk|App not found|Start OpenDesk on|your computer"),
        ("NOAPP 16 2 0", "NOAPP n=2 sign=-1 text=0|OpenDesk|App not found"),
        ("NOAPP 16 4 0", "NOAPP n=4 sign=-1 text=0|OpenDesk|App not found|Start OpenDesk|on your computer"),
        ("NOAPP 16 1 0", "NOAPP n=1 sign=-1 text=0|App not found"),
        ("NOAPP 16 8 1", "NOAPP n=4 sign=0 text=3|OpenDesk|App not found|Start OpenDesk|on your computer"),   # 128x64 OLED
        ("NOAPP 16 4 1", "NOAPP n=4 sign=-1 text=0|OpenDesk|App not found|Start OpenDesk|on your computer"),   # 128x32 OLED: no room for the sign
        ("NOAPP 40 30 1", "NOAPP n=4 sign=11 text=14|OpenDesk|App not found|Start OpenDesk on|your computer"),  # 320x240 TFT
        ("NOAPP 16 20 1", "NOAPP n=4 sign=6 text=9|OpenDesk|App not found|Start OpenDesk|on your computer"),    # 128x160 TFT
    ]:
        check_ask("App not found", cmd, want)

    # ---- v2.1: the logo bitmaps and the OLED page bytes ----
    here_logo = os.path.join(os.path.dirname(HERE), "..", "opendesk_logo.h")
    common_logo = os.path.join(os.path.dirname(HERE), "..", "..", "common", "opendesk_logo.h")
    same = open(here_logo, "rb").read() == open(common_logo, "rb").read()
    print(("  ok    " if same else "  FAIL  ") + "firmware/pico/opendesk_logo.h is identical to firmware/common/opendesk_logo.h")
    if not same:
        print("        refresh it:  cp firmware/common/opendesk_logo.h firmware/pico/opendesk_logo.h")
        fails.append("logo copy differs")
    arrays = logo_arrays(common_logo)
    arrays["OD_WARN_16"] = bytes([0x01, 0x80, 0x01, 0x80, 0x03, 0xC0, 0x03, 0xC0, 0x06, 0x60, 0x06, 0x60, 0x0D, 0xB0, 0x0D, 0xB0,
                                  0x19, 0x98, 0x19, 0x98, 0x31, 0x8C, 0x30, 0x0C, 0x61, 0x86, 0x61, 0x86, 0xC0, 0x03, 0xFF, 0xFF])
    for cmd, arr, w, h in [("COLS64", "OD_LOGO_64", 64, 64), ("COLS32", "OD_LOGO_32", 32, 32), ("COLSWARN", "OD_WARN_16", 16, 16)]:
        bmp = arrays[arr]
        got = ask(exe, cmd)
        lit = sum(bin(x).count("1") for x in bmp)
        want = f"{cmd} lit={lit} " + page_bytes(bmp, w, h).hex().upper()
        ok = len(bmp) == w * h // 8 and got == want and lit > 0
        print(("  ok    " if ok else "  FAIL  ") + f"{arr}: {w}x{h}, {lit} lit pixels, OLED page bytes equal an independent transposition")
        if not ok:
            fails.append(arr)

    # ---- v2.2: more than one screen (tag 9 repeated) ----
    def has(name, blob, want, exe=exe):
        got = parse(exe, blob)
        ok = want in got
        print(("  ok    " if ok else "  FAIL  ") + f"{name}: {got[-70:]}")
        if not ok:
            fails.append(name)
            print(f"        wanted to contain: {want}")

    kk = ("direct", [14, 15])      # keys on pins that no screen below uses
    o3c, o3d = (1, 0x3C, 4, 5), (1, 0x3D, 4, 5)
    has("two OLEDs on one bus at 0x3C and 0x3D", b(keys=kk, screens=[o3c, o3d]), "nscr=2 scrs=1:60:16x8:0/4/5;1:61:16x8:0/4/5")
    has("screen 0 is the first tag (scr= fields describe it)", b(keys=kk, screens=[(2, 0x3C, 4, 5), o3d]), "scr=2:60:16x4 ")
    expect("two OLEDs at the same address on one bus", b(keys=kk, screens=[o3c, (2, 0x3C, 4, 5)]), "ERR i2c addr")
    has("the same address on two buses (GP4/GP5 = I2C0, GP2/GP3 = I2C1)", b(keys=("direct", [14, 15][:0] + [20, 21]), screens=[o3c, (1, 0x3C, 2, 3)]),
        "nscr=2 scrs=1:60:16x8:0/4/5;1:60:16x8:1/2/3")
    expect("one bus with two different pin pairs (GP4/GP5 and GP8/GP9 are both I2C0)", b(keys=kk, screens=[o3c, (1, 0x3D, 8, 9)]), "ERR i2c bus")
    expect("one bus, same address even on different pin pairs is still a bus error", b(keys=kk, screens=[o3c, (1, 0x3C, 8, 9)]), "ERR i2c bus")
    has("default pins twice (both GP4/GP5), different addresses", b(keys=kk, screens=[(1, 0x3C, D.NONE, D.NONE), (1, 0x3D, D.NONE, D.NONE)]),
        "nscr=2 scrs=1:60:16x8:0/4/5;1:61:16x8:0/4/5")
    expect("default pins twice, same address", b(keys=kk, screens=[(1, 0x3C, D.NONE, D.NONE), (1, 0x3C, 4, 5)]), "ERR i2c addr")
    has("OLED and a 20x4 PCF8574 LCD on one bus", b(keys=kk, screens=[o3c, (4, 0x27, 20, 4, 4, 5)]), "nscr=2 scrs=1:60:16x8:0/4/5;4:39:20x4:0/4/5")
    has("LCD address may equal an OLED's on another bus", b(keys=("direct", [20, 21]), screens=[(4, 0x3C, 20, 4, 4, 5), (1, 0x3C, 2, 3)]),
        "nscr=2 scrs=4:60:20x4:0/4/5;1:60:16x8:1/2/3")
    expect("second screen with a bad I2C pair", b(keys=kk, screens=[o3c, (1, 0x3D, 6, 8)]), "ERR i2c pins")
    expect("second screen with a bad address", b(keys=kk, screens=[o3c, (1, 0x00, 4, 5)]), "ERR addr")
    expect("second screen on a pin a key uses", b(keys=("direct", [14, 3]), screens=[o3c, (1, 0x3D, 2, 3)]), "ERR dup pin")
    expect("bus pins of the second bus clash with an encoder", b(keys=kk, encoders=[(2, 6, D.NONE, 0)], screens=[o3c, (1, 0x3D, 2, 3)]), "ERR dup pin")
    p1 = (5, 16, 2, 6, 7, 8, 9, 10, 11)
    p2 = (5, 20, 4, 12, 13, 16, 17, 20, 21)
    has("two parallel LCDs on their own pins, 16x2 and 20x4", b(keys=kk, screens=[p1, p2]), "nscr=2 scrs=5:0:16x2:0/0/0;5:0:20x4:0/0/0")
    expect("two parallel LCDs sharing one pin", b(keys=kk, screens=[p1, (5, 20, 4, 12, 13, 16, 17, 20, 6)]), "ERR dup pin")
    expect("a parallel LCD on a pin of the I2C screen", b(keys=kk, screens=[o3c, (5, 16, 2, 4, 7, 8, 9, 10, 11)]), "ERR dup pin")
    t1 = (6, 240, 0, 240, 0, 17, 16, 20, 21, 0)
    t2 = (7, 240, 0, 64, 1, 12, 13, 22, D.NONE, 0)
    has("two TFTs share SCK/MOSI, each has its own CS/DC/RESET/backlight", b(keys=("direct", [2, 3]), screens=[t1, t2]), "nscr=2 scrs=6:0:30x30:0/0/0;7:0:30x40:0/0/0")
    expect("two TFTs with the same CS", b(keys=("direct", [2, 3]), screens=[t1, (7, 240, 0, 64, 1, 17, 13, 22, D.NONE, 0)]), "ERR dup pin")
    expect("two TFTs with the same DC", b(keys=("direct", [2, 3]), screens=[t1, (7, 240, 0, 64, 1, 12, 16, 22, D.NONE, 0)]), "ERR dup pin")
    expect("a TFT after another screen needs CS", b(keys=("direct", [2, 3]), screens=[t1, (7, 240, 0, 64, 1, D.NONE, 13, 22, D.NONE, 0)]), "ERR tft pin")
    expect("a key on GP18 clashes with the TFT pair", b(keys=("direct", [18, 3]), screens=[o3c, t1]), "ERR dup pin")
    has("OLED, parallel LCD and a TFT: three screens", b(keys=("direct", [2, 3]), screens=[o3c, (5, 16, 2, 6, 7, 8, 9, 10, 11), t1][:2] + [(8, 128, 0, 160, 0, 12, 13, 14, 15, 0)]),
        "nscr=3 scrs=1:60:16x8:0/4/5;5:0:16x2:0/0/0;8:0:16x20:0/0/0")
    four = [(1, 0x3C, 4, 5), (1, 0x3D, 4, 5), (2, 0x3E, 4, 5), (3, 0x3F, 4, 5)]
    has("four screens (the Pico's limit)", b(keys=kk, screens=four), "nscr=4 scrs=1:60:16x8:0/4/5;1:61:16x8:0/4/5;2:62:16x4:0/4/5;3:63:16x8:0/4/5")
    has("a fifth screen is ignored, not an error", b(keys=kk, screens=four + [(1, 0x3A, 4, 5)]), "nscr=4 scrs=1:60:16x8:0/4/5;1:61:16x8:0/4/5;2:62:16x4:0/4/5;3:63:16x8:0/4/5")
    has("a fifth screen is ignored even when it would clash", b(keys=kk, screens=four + [(1, 0x3C, 4, 5)]), "nscr=4 ")
    has("a fifth screen's pins are not claimed", b(keys=("direct", [14, 20]), screens=four + [(1, 0x3A, 20, 21)]), "nscr=4 ")
    has("an unknown kind between screens is not counted", b(keys=kk, screens=[o3c, (9, 1, 2, 3), o3d]), "nscr=2 scrs=1:60:16x8:0/4/5;1:61:16x8:0/4/5")
    has("an unknown first screen leaves the OLED as screen 0", b(keys=kk, screens=[(42, 1, 2), o3c]), "scr=1:60:16x8 buz=255 i2c=0/4/5 tft=0x0/0 ledlow=0 ledfill=0 stripfill=0 buzf=0 nscr=1 scrs=1:60:16x8:0/4/5")
    has("one screen tag: nscr=1", b(keys=kk, screen=o3c), "nscr=1 scrs=1:60:16x8:0/4/5")
    has("no screen: nscr=0", b(keys=kk), "nscr=0 scrs=")
    has("page indicator 'screen' with two screens", b(keys=kk, pages=2, indicator=("screen",), screens=[o3c, o3d]), "ind=3 ")
    has("screen indicator with only unknown screens falls back to none", b(keys=kk, pages=2, indicator=("screen",), screens=[(9, 1)]), "ind=0 ")
    expect("page indicator 'screen' with no screen tag at all", b(keys=kk, pages=2, indicator=("screen",)), "ERR no screen")
    expect("a malformed second screen (too few params)", b(keys=kk, screens=[o3c, (1, 0x3D)]), "ERR screen")
    expect("a malformed fifth screen is still an error", b(keys=kk, screens=four + [(1, 0x3A)]), "ERR screen")

    # The same parser compiled without the TFT libraries must leave kinds 6-8 out, like any unknown kind.
    exe2 = os.path.join(d, "parse_driver_notft.exe" if os.name == "nt" else "parse_driver_notft")
    if compile_driver(exe2, ["OD_NO_TFT"]):
        expect("no-TFT build ignores an ST7789", b(screen=tft), base2 + tail0, exe=exe2)
        expect("no-TFT build ignores a screen indicator on a TFT", b(indicator=("screen",), screen=tft), base2 + "enc=0 sl=0 pages=1 ind=0 scr=0:", exe=exe2)
        has("no-TFT build: a TFT among the screens is not counted", b(keys=("direct", [2, 3]), screens=[o3c, t1]), "nscr=1 scrs=1:60:16x8:0/4/5", exe=exe2)
        expect("no-TFT build still drives an OLED", b(keys=("direct", [6, 7]), screen=(1, 0x3C, 4, 5)), base2 + "enc=0 sl=0 pages=1 ind=0 scr=1:", exe=exe2)
    else:
        fails.append("compile without TFT")
    print(f"\n{len(fails)} failed")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
