#!/usr/bin/env python3
"""Compiles parts of the Pro Micro firmware for the PC (g++, clang++ or MSVC) and tests them:

* parse_driver.cpp   config.h: the descriptor parser (accepts what Rust writes, refuses bad ones with the right
                     reason, v2.1 fill flags, zero key media displays), the UI sound table, the LCD row addresses.
* display_driver.cpp display.h + splash.h against a simulated HD44780 LCD (parallel and I2C backpack) and a
                     simulated SSD1306 / SH1106 OLED: text and bar commands on 16x2, 20x4 and 16x4, the boot logo and
                     the "App not found" screens, pixel by pixel.

    python run_host_tests.py
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
FW = os.path.dirname(os.path.dirname(HERE))  # firmware/promicro
sys.path.insert(0, os.path.dirname(HERE))
import descriptor as D  # noqa: E402


def compile_driver(src_name, out):
    src = os.path.join(HERE, src_name)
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


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def c_array(text, name):
    """The numbers of `name[...] PROGMEM = { ... };` in C source text."""
    m = re.search(re.escape(name) + r"\[[^\]]*\]\s*(?:PROGMEM)?\s*=\s*\{(.*?)\};", text, re.S)
    body = re.sub(r"//[^\n]*", "", m.group(1))
    return [int(x, 16) for x in re.findall(r"0x[0-9A-Fa-f]+", body)]


# ---- expected pictures, built independently of the firmware code ----

class Frame:
    """An OLED picture, h rows of 128 pixels."""

    def __init__(self, h):
        self.h = h
        self.px = [[0] * 128 for _ in range(h)]

    def bitmap(self, data, w, h, x0, y0):
        stride = w // 8
        for y in range(h):
            for x in range(w):
                if (data[y * stride + x // 8] >> (7 - x % 8)) & 1:
                    self.px[y0 + y][x0 + x] = 1

    def text(self, row, col, s, font):
        for i, ch in enumerate(s):
            glyph = font[(ord(ch) - 0x20) * 5:(ord(ch) - 0x20) * 5 + 5]
            cols = [0] + glyph + [0, 0]
            for k, bits in enumerate(cols):
                for b in range(8):
                    if (bits >> b) & 1:
                        self.px[row * 8 + b][(col + i) * 8 + k] = 1

    def lines(self):
        return ["".join("#" if p else "." for p in r) for r in self.px]


def centered(s, cols, frm=0, width=None):
    width = (cols - frm) if width is None else min(width, cols - frm)
    s = s[:width]
    return frm + (width - len(s)) // 2, s


def main():
    d = tempfile.mkdtemp()
    ext = ".exe" if os.name == "nt" else ""
    exe = os.path.join(d, "parse_driver" + ext)
    dexe = os.path.join(d, "display_driver" + ext)
    sexe = os.path.join(d, "sound_driver" + ext)
    if not (compile_driver("parse_driver.cpp", exe) and compile_driver("display_driver.cpp", dexe)
            and compile_driver("sound_driver.cpp", sexe)):
        return 2
    fails = []

    def expect(name, blob, want):
        got = parse(exe, blob)
        ok = got.startswith(want)
        print(("  ok    " if ok else "  FAIL  ") + f"{name}: {got}")
        if not ok:
            fails.append(name)
            print(f"        wanted: {want}")

    def verdict(name, ok, detail=""):
        print(("  ok    " if ok else "  FAIL  ") + name + ("" if ok else f"   [{detail}]"))
        if not ok:
            fails.append(name)

    print("descriptor parser")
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
    expect("lcd parallel 20x4 (WH2004A)", b(screen=(5, 20, 4, 8, 9, 10, 14, 15, 16)),
           "OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=1 ind=0 scr=5:0:20x4")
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

    print("v2.1: descriptors as the Rust crate writes them")
    expect("rust fill_leds", D.GOLDEN["fill_leds"][1],
           "OK name=Fill Leds role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=3 ind=1 scr=0:0:0x0 buz=9 fill=1 buzf=2")
    expect("rust fill_strip", D.GOLDEN["fill_strip"][1],
           "OK name=Fill Strip role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=4 ind=2 scr=0:0:0x0 buz=255 fill=1 buzf=0 strip=8")
    expect("rust strip_plain (no flags byte)", D.GOLDEN["strip_plain"][1],
           "OK name=Fill Strip role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=4 ind=2 scr=0:0:0x0 buz=255 fill=0 buzf=0 strip=8")
    expect("rust media display without keys", D.GOLDEN["media"][1],
           "OK name=Media Rig role=2 keys=2 grid=0x0 matrix=0 diode=0 nGrid=0 nX=2 enc=2 sl=0 pages=1 ind=0 scr=4:39:20x4 buz=21 fill=0 buzf=3")

    print("v2.1: LED and strip fill modes")
    for fill, low, flags in [(False, False, 0), (True, False, 2), (False, True, 1), (True, True, 3)]:
        expect(f"leds flags={flags}", b(pages=3, indicator=("leds", [6, 7, 8], low, fill)), f"OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=3 ind=1 scr=0:0:0x0 buz=255 fill={int(fill)}")
    expect("strip without a flags byte is single mode", b(pages=3, indicator=("strip", 6, 5)), "OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=3 ind=2 scr=0:0:0x0 buz=255 fill=0 buzf=0 strip=5")
    expect("strip flags byte 0", b(pages=3, indicator=("strip", 6, 5, 0)), "OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=3 ind=2 scr=0:0:0x0 buz=255 fill=0")
    expect("strip flags byte 2 is fill", b(pages=3, indicator=("strip", 6, 5, 2)), "OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=3 ind=2 scr=0:0:0x0 buz=255 fill=1")
    expect("strip flags byte 1 (not fill)", b(pages=3, indicator=("strip", 6, 5, 1)), "OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=3 ind=2 scr=0:0:0x0 buz=255 fill=0")
    expect("strip with extra trailing bytes is still fine", b(pages=3, indicator=("strip", 6, 5, 2)) + b"", "OK")
    expect("a second pages tag resets fill", b(pages=2, indicator=("leds", [6, 7], False, True), extra=bytes([8, 2, 2, 0])), "OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=2 ind=0 scr=0:0:0x0 buz=255 fill=0")

    print("v2.1: buzzer flags")
    for flags in range(4):
        expect(f"buzzer flags {flags}", b(buzzer=(9, flags)), f"OK name=Test role=1 keys=2 grid=1x2 matrix=0 diode=0 nGrid=2 nX=0 enc=0 sl=0 pages=1 ind=0 scr=0:0:0x0 buz=9 fill=0 buzf={flags}")

    print("v2.1: zero key media display (grid 0,0, no keys, role exactly 2, at least one encoder)")
    enc1 = [(4, 5, 6, 0)]
    enc2 = [(4, 5, 6, 0), (7, 8, 9, 0)]
    expect("role 2, one encoder, no keys tag", b(role=2, grid=(0, 0), keys=None, encoders=enc1),
           "OK name=Test role=2 keys=1 grid=0x0 matrix=0 diode=0 nGrid=0 nX=1 enc=1 ")
    expect("role 2, one encoder, empty keys tag", b(role=2, grid=(0, 0), keys=("direct", []), encoders=enc1),
           "OK name=Test role=2 keys=1 grid=0x0 matrix=0 diode=0 nGrid=0 nX=1 enc=1 ")
    expect("role 2, two encoders: keys counts only their buttons", b(role=2, grid=(0, 0), keys=None, encoders=enc2),
           "OK name=Test role=2 keys=2 grid=0x0 matrix=0 diode=0 nGrid=0 nX=2 enc=2 ")
    expect("role 2, encoder without a button: zero keys", b(role=2, grid=(0, 0), keys=None, encoders=[(4, 5, D.NONE, 0)]),
           "OK name=Test role=2 keys=0 grid=0x0 matrix=0 diode=0 nGrid=0 nX=0 enc=1 ")
    expect("role 2 without the grid tag at all", b(role=2, grid=None, keys=None, encoders=enc1),
           "OK name=Test role=2 keys=1 grid=0x0 ")
    expect("role 2, zero keys, media display with screen and sliders",
           b(role=2, grid=(0, 0), keys=None, encoders=enc2, sliders=[(18, 0)], screen=(4, 0x27, 20, 4, 2, 3), buzzer=(10, 3)),
           "OK name=Test role=2 keys=2 grid=0x0 matrix=0 diode=0 nGrid=0 nX=2 enc=2 sl=1 pages=1 ind=0 scr=4:39:20x4 buz=10 fill=0 buzf=3")
    expect("role 1, no keys: refused", b(role=1, grid=(0, 0), keys=None, encoders=enc1), "ERR keys")
    expect("role 3, no keys: refused (exactly 2 only)", b(role=3, grid=(0, 0), keys=None, encoders=enc1), "ERR keys")
    expect("role 2, no keys, no encoder: refused", b(role=2, grid=(0, 0), keys=None), "ERR keys")
    expect("role 2, empty keys tag, no encoder: refused", b(role=2, grid=(0, 0), keys=("direct", [])), "ERR keys")
    expect("role 1, empty keys tag with an encoder: refused", b(role=1, grid=(0, 0), keys=("direct", []), encoders=enc1), "ERR keys")
    expect("zero keys but a non empty grid", b(role=2, grid=(1, 2), keys=None, encoders=enc1), "ERR grid")
    expect("zero keys but grid 0x3", b(role=2, grid=(0, 3), keys=None, encoders=enc1), "ERR grid")
    expect("grid 0x0 with keys", b(role=2, grid=(0, 0), keys=("direct", [4, 5]), encoders=enc1), "ERR grid")
    expect("zero keys: 8 pages x 4 encoder slots fits", b(role=2, grid=(0, 0), keys=None, encoders=[(4, 5, D.NONE, 0), (7, 8, D.NONE, 0)], pages=8), "OK")
    expect("zero keys: a matrix with no rows is still refused", b(role=2, grid=(0, 0), keys=("matrix", 1, [], [4]), encoders=enc1), "ERR matrix")
    expect("role 2 with keys still works", b(role=2, grid=(1, 2), keys=("direct", [10, 14]), encoders=enc1),
           "OK name=Test role=2 keys=3 grid=1x2 ")

    print("v2.1: names")
    for nm in ["A", "Desk", "Wheel Pad", "Under_score", "x" * 20, "With  two  spaces", "Sym!@#$%^&*()"]:
        expect(f"name {nm!r}", b(name=nm), f"OK name={nm} role=1")

    print("v2.1: UI sounds table")
    sounds = subprocess.run([exe, "sounds"], capture_output=True, text=True).stdout.strip().splitlines()
    want = ["1 2000:6:0",                                   # click
            "2 1500:4:0",                                   # tick
            "3 2200:35:1",                                  # confirm, quiet
            "4 1600:25:0 1100:35:0",                        # back
            "5 300:80:0 0:50:0 300:80:0",                   # error
            "6 1200:50:0 1800:50:0 2400:50:0"]              # boot
    verdict("sound table equals the spec table", sounds == want, f"{sounds}")

    print("display code on the PC")
    c = read(os.path.join(FW, "config.h"))
    fw = re.search(r'#define FW_NAME "([^"]+)"', c).group(1)
    font = c_array(read(os.path.join(FW, "font.h")), "FONT5X7")
    splash = read(os.path.join(FW, "splash.h"))
    warn = c_array(splash, "WARN_SIGN")
    logo_text = read(os.path.join(FW, "opendesk_logo.h"))
    logo64 = c_array(logo_text, "OD_LOGO_64")
    logo32 = c_array(logo_text, "OD_LOGO_32")
    verdict("the logo bitmap copy equals firmware/common/opendesk_logo.h",
            read(os.path.join(os.path.dirname(FW), "common", "opendesk_logo.h")) == logo_text)
    verdict("logo bitmaps have the right sizes", (len(logo64), len(logo32), len(warn), len(font)) == (512, 128, 32, 475),
            f"{len(logo64)} {len(logo32)} {len(warn)} {len(font)}")

    def run_display(script):
        p = subprocess.run([dexe], input="\n".join(script) + "\n", capture_output=True, text=True)
        out, blocks, cur, status = p.stdout.splitlines(), [], [], []
        for line in out:
            if line == "end":
                blocks.append(cur)
                cur = []
            elif line.startswith(("begun", "NOT begun")):
                status.append(line)
            else:
                cur.append(line)
        return blocks, status + cur

    # Row addresses.
    for cols, rows_, want_addr in [(16, 2, [0x00, 0x40]), (20, 4, [0x00, 0x40, 0x14, 0x54]), (16, 4, [0x00, 0x40, 0x10, 0x50]),
                                   (40, 2, [0x00, 0x40])]:
        _, got = run_display([f"rowaddr {cols} {r}" for r in range(rows_)])
        verdict(f"HD44780 row addresses for {cols}x{rows_}: " + " ".join(f"0x{a:02X}" for a in want_addr),
                [int(x) for x in got] == want_addr, f"{got}")

    def blank(cols, rows_):
        return [[" "] * cols for _ in range(rows_)]

    def put(grid, row, col, s):
        for i, ch in enumerate(s):
            if col + i < len(grid[0]):
                grid[row][col + i] = ch

    def lines_of(grid):
        return ["|" + "".join(r) + "|" for r in grid]

    for name, kind, cols, rows_ in [("20x4 parallel", 5, 20, 4), ("20x4 I2C backpack", 4, 20, 4),
                                    ("16x2 parallel", 5, 16, 2), ("16x2 I2C backpack", 4, 16, 2),
                                    ("16x4 parallel", 5, 16, 4)]:
        print(f"  [{name}]")
        # text and bar commands
        script = [f"lcd {kind} {cols} {rows_}", "text 0 0 Hello", f"text {rows_ - 1} 3 Last row",
                  f"text 1 {cols - 2} ABCDE", f"text 0 {cols} off the edge", f"text {rows_} 0 below",
                  f"bar {rows_ - 1} 0 10 50", f"bar 1 2 6 100", f"bar 0 {cols - 3} 8 25", "dump"]
        blocks, head = run_display(script)
        g = blank(cols, rows_)
        put(g, 0, 0, "Hello")
        put(g, rows_ - 1, 3, "Last row")
        put(g, 1, cols - 2, "AB")
        put(g, rows_ - 1, 0, "#####-----")    # bar of width 10 at 50 percent, over "Last row"
        put(g, 1, 2, "######")
        put(g, 0, cols - 3, "-")               # width clipped to the 3 remaining cells: 25 % of 3 = 1 block (round 0.75 -> 1)
        g[0][cols - 3] = "#"
        put(g, 0, cols - 2, "--")
        verdict(f"text and bar commands, clipping at the edges ({name})",
                head[0].startswith("begun display-on") and blocks[0] == lines_of(g), f"{head} {blocks}")
        # rows 2 and 3 specifically (the 20x4 and 16x4 address math)
        if rows_ == 4:
            blocks, _ = run_display([f"lcd {kind} {cols} {rows_}", "text 2 0 row two", "text 3 1 row three", "text 2 4 X", "dump"])
            g = blank(cols, rows_)
            put(g, 2, 0, "row two")
            put(g, 3, 1, "row three")
            put(g, 2, 4, "X")
            verdict(f"rows 2 and 3 land in the right place ({name})", blocks[0] == lines_of(g), f"{blocks}")
            blocks, _ = run_display([f"lcd {kind} {cols} {rows_}", "text 0 0 " + "x" * cols, "text 2 0 " + "y" * cols, "dump"])
            g = blank(cols, rows_)
            put(g, 0, 0, "x" * cols)
            put(g, 2, 0, "y" * cols)
            verdict(f"a full row on row 0 and row 2 does not spill into rows 1 and 3 ({name})", blocks[0] == lines_of(g), f"{blocks}")
        # clear
        blocks, _ = run_display([f"lcd {kind} {cols} {rows_}", "text 0 0 junk", "clear", "dump"])
        verdict(f"clear empties the screen ({name})", blocks[0] == lines_of(blank(cols, rows_)), f"{blocks}")

        # boot logo and "App not found"
        wide = cols >= 17
        start = "Start OpenDesk on" if wide else "Start OpenDesk"
        your = "your computer" if wide else "on your computer"
        blocks, _ = run_display([f"lcd {kind} {cols} {rows_}", "logo", "dump", "notfound", "dump"])
        g = blank(cols, rows_)
        col, s = centered("OpenDesk", cols)
        put(g, 0, col, s)
        col, s = centered(fw, cols)
        put(g, 1, col, s)
        verdict(f"boot logo: OpenDesk on row 0, the version on row 1 ({name})", blocks[0] == lines_of(g), f"{blocks[0]}")
        g = blank(cols, rows_)
        texts = ["OpenDesk", "App not found"] + ([start, your] if rows_ >= 4 else [])
        for r, t in enumerate(texts):
            col, s = centered(t, cols)
            put(g, r, col, s)
        verdict(f"App not found message ({name}): " + " / ".join(texts), blocks[1] == lines_of(g), f"{blocks[1]}")

    print("  [OLED]")
    for name, kind, h in [("SSD1306 128x64", 1, 64), ("SSD1306 128x32", 2, 32), ("SH1106 128x64", 3, 64)]:
        blocks, head = run_display([f"oled {kind}", "logo", "dump", "clear", "notfound", "dump"])
        f = Frame(h)
        if h == 64:
            f.bitmap(logo64, 64, 64, 32, 0)
        else:
            f.bitmap(logo32, 32, 32, 48, 0)
        verdict(f"boot logo, pixel for pixel, centred ({name})", head[0] == "begun" and blocks[0] == f.lines(), "pictures differ")
        f = Frame(h)
        cols = 16
        if h == 64:
            f.bitmap(warn, 16, 16, 56, 0)
            for r, t in zip((3, 4, 5, 6), ["OpenDesk", "App not found", "Start OpenDesk", "on your computer"]):
                col, s = centered(t, cols)
                f.text(r, col, s, font)
        else:
            f.bitmap(warn, 16, 16, 0, 0)
            for r, (t, frm, wd) in enumerate([("OpenDesk", 3, 13), ("App not found", 3, 13), ("Start OpenDesk", 0, 16), ("on your computer", 0, 16)]):
                col, s = centered(t, cols, frm, wd)
                f.text(r, col, s, font)
        verdict(f"App not found: warning sign plus centred text ({name})", blocks[1] == f.lines(), "pictures differ")
        blocks, _ = run_display([f"oled {kind}", "text 1 2 Hi", "bar 0 0 4 50", "dump"])
        f = Frame(h)
        f.text(1, 2, "Hi", font)
        for x in range(32):
            on = x == 0 or x == 31 or x < 16
            for y in range(8):
                pass
            col_bits = 0x7E if on else 0x42
            for b in range(8):
                if (col_bits >> b) & 1:
                    f.px[b][x] = 1
        verdict(f"text and bar at 8x8 cells ({name})", blocks[0] == f.lines(), "pictures differ")

    print("buzzer sequencer on a fake clock (non blocking: one poll per millisecond, nothing waits)")

    def run_sound(script):
        out = subprocess.run([sexe], input="\n".join(script) + "\n", capture_output=True, text=True).stdout.splitlines()
        return [(int(l.split(" ", 1)[0]), l.split(" ", 1)[1]) for l in out]

    def sound(name, script, want):
        got = run_sound(script)
        verdict(name, got == want, f"{got} != {want}")

    on = ["pin 4 2"]
    sound("click: 2000 Hz for 6 ms", on + ["play 1", "run 50"], [(0, "tone 2000"), (6, "off")])
    sound("tick: 1500 Hz for 4 ms", on + ["play 2", "run 50"], [(0, "tone 1500"), (4, "off")])
    sound("confirm without hardware PWM (pin 4): the note is cut to 20 ms", on + ["play 3", "run 80"], [(0, "tone 2200"), (20, "off")])
    sound("confirm on pin 9: Timer1 PWM at about 10 % duty for the full 35 ms", ["pin 9 2", "play 3", "run 80"],
          [(0, "pwm ch1 2200 10"), (35, "off")])
    sound("confirm on pin 10: Timer1 channel B", ["pin 10 2", "play 3", "run 80"], [(0, "pwm ch2 2200 10"), (35, "off")])
    sound("confirm on pin 5: Timer3 PWM", ["pin 5 2", "play 3", "run 80"], [(0, "pwm ch3 2200 10"), (35, "off")])
    sound("confirm on pin 6 (no supported PWM): 20 ms", ["pin 6 2", "play 3", "run 80"], [(0, "tone 2200"), (20, "off")])
    sound("back: 1600 Hz 25 ms then 1100 Hz 35 ms", on + ["play 4", "run 100"],
          [(0, "tone 1600"), (25, "tone 1100"), (60, "off")])
    sound("error: 300 Hz 80 ms, 50 ms silence, 300 Hz 80 ms", on + ["play 5", "run 300"],
          [(0, "tone 300"), (80, "off"), (130, "tone 300"), (210, "off")])
    sound("boot: 1200, 1800, 2400 Hz, 50 ms each", on + ["play 6", "run 300"],
          [(0, "tone 1200"), (50, "tone 1800"), (100, "tone 2400"), (150, "off")])
    sound("BZ plays one custom tone", on + ["tone 1000 100", "run 200"], [(0, "tone 1000"), (100, "off")])
    sound("BZ clamps to 31..8000 Hz and 2000 ms", on + ["tone 20 50", "run 60", "tone 9000 30", "run 40", "tone 440 5000", "run 2100"],
          [(0, "tone 31"), (50, "off"), (60, "tone 8000"), (90, "off"), (100, "tone 440"), (2100, "off")])
    sound("BZ with 0 Hz is silence", on + ["tone 1000 500", "run 10", "tone 0 0"], [(0, "tone 1000"), (10, "off")])
    sound("BS 0 stops a sound in progress", on + ["play 6", "run 60", "stop", "run 200"],
          [(0, "tone 1200"), (50, "tone 1800"), (60, "off")])
    sound("a new sound replaces one that is playing", on + ["play 1", "run 3", "play 2", "run 20"],
          [(0, "tone 2000"), (3, "tone 1500"), (7, "off")])
    sound("a quiet PWM note is stopped cleanly by BS 0", ["pin 9 2", "play 3", "run 5", "stop"],
          [(0, "pwm ch1 2200 10"), (5, "off")])
    sound("no buzzer: nothing plays", ["play 1", "tone 1000 50", "run 100"], [])
    sound("an out of range id is ignored", on + ["play 7", "run 20"], [])

    print(f"\n{len(fails)} failed")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
