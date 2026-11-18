#!/usr/bin/env python3
"""Hardware free test of the OpenDesk protocol v2 firmware (firmware/pico) over its USB serial port.

Nothing needs to be wired to the board: it only talks to it. By default the test is read only apart from
one scratch action slot (restored afterwards) and the page number. With --reconfigure it also writes a test
device descriptor, lets the board reboot into it, checks it, and then puts the original descriptor back.

    pip install pyserial
    python test_protocol.py COM7            # name the port of the Pico (it is never guessed)
    python test_protocol.py COM7 --reconfigure
    python test_protocol.py --selftest      # no board: checks the descriptor encoder against Rust's bytes
    python test_protocol.py --mock          # no board: runs this script against a software model

Read docs/PROTOCOL-v2.md for what is being checked. Exit status is 0 only if every check passed.
Close the OpenDesk app (or anything else holding the port) before running.
"""

import argparse
import re
import sys
import time

sys.path.insert(0, __import__("os").path.dirname(__import__("os").path.abspath(__file__)))
import descriptor as D  # noqa: E402

VID, PID = 0x2E8A, 0xDE5C   # OpenDesk Pico build (README.md); the Pro Micro build is 1B4F:9206
EVENT = re.compile(r"^(K \d+ [01]|R \d+ -?\d+|A \d+ \d+)$")  # `P n` is both an event and the PG/PS reply

passed = 0
failed = []
MOCK = None   # the software model when run with --mock (it exposes what was drawn on each screen)


def check(cond, what, detail=""):
    global passed
    if cond:
        passed += 1
        print(f"  ok    {what}")
    else:
        failed.append(what)
        print(f"  FAIL  {what}" + (f"   [{detail}]" if detail else ""))
    return cond


class Link:
    """Line oriented access to the board. Events (K/R/A lines) that arrive between a command and its reply
    are collected in .events, as the protocol says a host must tolerate."""

    def __init__(self, opener):
        self.opener = opener
        self.events = []
        self.s = None

    def open(self):
        self.s = self.opener()
        self.s.timeout = 0.3
        time.sleep(0.2)
        self.drain()

    def close(self):
        if self.s:
            self.s.close()
        self.s = None

    def drain(self, secs=0.25):
        end = time.time() + secs
        while time.time() < end:
            line = self.s.readline().decode(errors="replace").strip()
            if line:
                self.note(line)

    def note(self, line):
        if EVENT.match(line) or re.match(r"^P \d+$", line):
            self.events.append(line)

    def send(self, line):
        self.s.write(line.encode() + b"\n")
        self.s.flush()

    def ask(self, line, prefix="", timeout=3.0):
        """Sends a command; returns the first non event line that starts with `prefix` (or an ERR line)."""
        self.send(line)
        end = time.time() + timeout
        while time.time() < end:
            raw = self.s.readline().decode(errors="replace").strip()
            if not raw:
                continue
            if raw.startswith("ERR"):
                return raw
            if raw.startswith(prefix) and not (prefix == "" and EVENT.match(raw)):
                return raw
            self.note(raw)
        return None


def hello_fields(line):
    parts = line.split()
    out = {"_protocol": parts[2] if len(parts) > 2 else None}
    for tok in parts[3:]:
        if "=" in tok:
            k, v = tok.split("=", 1)
            out[k] = v
    return out


def read_descriptor(link):
    blob = b""
    while True:
        r = link.ask(f"CR {len(blob)} 32", f"C {len(blob)}")
        if r is None or r.startswith("ERR"):
            return None
        chunk = bytes.fromhex(r.split(" ")[2]) if len(r.split(" ")) > 2 else b""
        blob += chunk
        if len(blob) >= 4 and len(blob) >= 4 + blob[3]:
            return blob[:4 + blob[3]]  # exact length known from the header: no need to read past the end
        if len(chunk) < 32:
            return blob


def write_descriptor(link, blob):
    for off in range(0, len(blob), 32):
        r = link.ask(f"CW {off} {blob[off:off + 32].hex().upper()}", "OK")
        if r != "OK":
            return r
    return link.ask(f"CC {len(blob)} {D.crc8(blob)}", "OK", timeout=5.0)


# ---------------------------------------------------------------------------------------------------------
def test_hello(link):
    print("hello")
    r = link.ask("H", "OK OPENDESK")
    check(r is not None and r.startswith("OK OPENDESK 2 "), "H answers 'OK OPENDESK 2 ...'", r)
    if r is None:
        return None
    h = hello_fields(r)
    check(re.fullmatch(r"[0-9A-F]{8}", h.get("id", "")) is not None, "id is 8 upper case hex digits", h.get("id"))
    check(h.get("fw", "").startswith("pico-"), "fw is pico-<version>", h.get("fw"))
    check(h.get("fw", "") >= "pico-2.1", "fw is 2.1 or newer (sounds, boot logo, fill modes)", h.get("fw"))
    check(h.get("chip") == "rp2040", "chip=rp2040", h.get("chip"))
    check(h.get("slot") == "32", "slot=32", h.get("slot"))
    check(h.get("slots") == "256", "slots=256 (8 KB of flash)", h.get("slots"))
    for k in ("keys", "pages", "enc", "sliders", "role", "cols", "rows"):
        check(h.get(k, "").isdigit(), f"{k} is a number", h.get(k))
    check(h.get("screens") in ("1,2,3,4,5", "1,2,3,4,5,6,7,8"), "screens lists the kinds this build drives (6-8 only with the TFT libraries)", h.get("screens"))
    keys, pages, enc = int(h["keys"]), int(h["pages"]), int(h["enc"])
    check(1 <= pages <= 8, "pages in 1..8")
    check(pages * (keys + 2 * enc) <= int(h["slots"]), "pages * (keys + 2*enc) fits in slots")
    check(len(r) < 250, "hello line is short enough", str(len(r)))
    r2 = link.ask("H", "OK OPENDESK")
    check(r2 == r, "a second H gives the identical line (id is stable)")
    return h


def test_descriptor_read(link, h):
    print("descriptor read")
    blob = read_descriptor(link)
    if not check(blob is not None, "CR reads the descriptor"):
        return None
    check(blob[:2] == b"OD" and blob[2] == 1, "starts with 'OD' version 1", blob[:4].hex())
    check(len(blob) == 4 + blob[3] <= D.MAX_LEN, "header length matches", str(len(blob)))
    d = D.parse(blob)
    check(d["keys"] == int(h["keys"]), "descriptor key count equals hello keys", f"{d['keys']} vs {h['keys']}")
    check(len(d["encoders"]) == int(h["enc"]), "descriptor encoders equal hello enc")
    check(d["sliders"] == int(h["sliders"]), "descriptor sliders equal hello sliders")
    check(d["pages"] == int(h["pages"]), "descriptor pages equal hello pages")
    check(d["name"].replace(" ", "_") == h["name"], "descriptor name equals hello name", f"{d['name']!r} {h['name']}")
    check(h.get("sounds") == ("1" if d["buzzer"] else None), "hello says sounds=1 exactly when a buzzer is configured",
          f"{h.get('sounds')} {d['buzzer']}")
    n_known = len([x for x in d["screens"] if x and str(x[0]) in h.get("screens", "").split(",")][:4])
    check(h.get("nscr") == str(n_known), "hello nscr equals the number of screens in the descriptor (known kinds, at most 4)",
          f"{h.get('nscr')} vs {n_known}")
    check(("scr" in h) == (n_known > 0) and (n_known == 0 or h["scr"].split(",")[0] == f"{h['cols']}x{h['rows']}"),
          "hello scr lists the screens and its first entry equals cols x rows", f"{h.get('scr')} {h.get('cols')}x{h.get('rows')}")
    check(n_known == 0 or len(h["scr"].split(",")) == n_known, "hello scr has one entry per screen", h.get("scr"))
    shown = d["screen"] is not None and d["screen"][0] in (1, 2, 3, 4, 5, 6, 7, 8) and str(d["screen"][0]) in h.get("screens", "").split(",")
    check(h.get("boot") == ("1" if shown else None), "hello says boot=1 exactly when a screen is configured",
          f"{h.get('boot')} {d['screen']}")
    r = link.ask("CR 0 64", "C 0 ")
    check(r is not None and len(r.split(" ")[2]) <= 64, "CR returns at most 32 bytes", r)
    r = link.ask("CR 191 32", "C 191")
    check(r is not None and not r.startswith("ERR"), "CR past the end is a short reply, not an error", r)
    if blob == D.FACTORY:
        print("        (the board is running the built in 15 key default descriptor)")
    return blob


def scratch_slot(h):
    used = int(h["pages"]) * (int(h["keys"]) + 2 * int(h["enc"]))
    slots = int(h["slots"])
    return (slots - 1, False) if slots - 1 >= used else (0, True)


def test_slots(link, h):
    print("slots")
    size = int(h["slot"])
    i, must_restore = scratch_slot(h)
    r = link.ask(f"R {i}", f"S {i} ")
    ok = r is not None and not r.startswith("ERR") and len(r.split(" ")[2]) == 2 * size
    check(ok, f"R {i} returns {size} bytes of hex", r)
    if not ok:
        return
    original = r.split(" ")[2]
    # a key combo, a media key, page action, text at the full length
    text = (b"OpenDesk text 0123456789abcdefghij"[:size - 5]).ljust(size - 5, b"x")
    patterns = {
        "key combo": bytes([1, 3, 0x04, 0, 0]) + bytes(size - 5),
        "media key": bytes([2, 0, 0xCD, 0x00, 0]) + bytes(size - 5),
        "page next": bytes([5, 0, 0, 0, 0]) + bytes(size - 5),
        "text (full length)": bytes([3, 0, 0, 0, size - 5]) + text,
    }
    for name, p in patterns.items():
        r = link.ask(f"W {i} {p.hex().upper()}", "OK")
        check(r == f"OK {i}", f"W {i} ({name}) is acknowledged", r)
        r = link.ask(f"R {i}", f"S {i} ")
        check(r is not None and r.split(" ")[2] == p.hex().upper(), f"R {i} reads back the same bytes ({name})", r)
    r = link.ask(f"W {i} {original}", f"OK")
    check(r == f"OK {i}", "original slot restored")
    r = link.ask(f"R {i}", f"S {i} ")
    check(r is not None and r.split(" ")[2] == original, "original slot verified after restore", r)
    top = int(h["slots"])
    for cmd, why in [
        (f"R {top}", "R past the last slot"),
        ("R 999", "R far out of range"),
        ("R x", "R with a non number"),
        ("R", "R without an index"),
        (f"W {top} {'00' * size}", "W past the last slot"),
        (f"W {i} 00", "W with a short payload"),
        (f"W {i} {'00' * (size + 1)}", "W with a long payload"),
        (f"W {i} {'ZZ' * size}", "W with non hex"),
        (f"W {i}", "W without payload"),
    ]:
        r = link.ask(cmd, "")
        check(r is not None and r.startswith("ERR"), f"{why} gives ERR", r)
    r = link.ask(f"R {i}", f"S {i} ")
    check(r is not None and r.split(" ")[2] == original, "bad commands left the slot untouched", r)


def test_pages(link, h):
    print("pages")
    pages = int(h["pages"])
    r = link.ask("PG", "P ")
    check(r is not None and re.fullmatch(r"P \d+", r), "PG answers 'P <n>'", r)
    before = int(r.split()[1]) if r else 0
    for n in range(pages):
        r = link.ask(f"PS {n}", "P ")
        check(r == f"P {n}", f"PS {n} answers 'P {n}'", r)
        r = link.ask("PG", "P ")
        check(r == f"P {n}", f"PG reports page {n}", r)
    for cmd in (f"PS {pages}", "PS 99", "PS -1", "PS x", "PS"):
        r = link.ask(cmd, "")
        check(r is not None and r.startswith("ERR"), f"'{cmd}' gives ERR", r)
    r = link.ask("PG", "P ")
    check(r == f"P {pages - 1}", "a refused PS leaves the page alone", r)
    link.ask(f"PS {before}", "P ")
    link.ask("PS 0", "P ")


def test_errors(link, h):
    print("errors and robustness")
    for cmd in ("", "?", "hello", "h", "X 1 2", "R  ", "CW", "CW 0", "CC", "CC 5", "CR", "BZ"):
        if cmd == "":
            continue
        r = link.ask(cmd, "")
        check(r is not None and r.startswith("ERR"), f"'{cmd}' gives ERR", r)
    r = link.ask("CW 0 4F4", "")
    check(r is not None and r.startswith("ERR"), "CW with an odd number of hex digits gives ERR", r)
    r = link.ask("CW 0 4G", "")
    check(r is not None and r.startswith("ERR"), "CW with non hex gives ERR", r)
    r = link.ask(f"CW 180 {'00' * 32}", "")
    check(r is not None and r.startswith("ERR"), "CW past the 192 byte staging area gives ERR", r)
    r = link.ask("H" + "x" * 700, "")
    check(r == "ERR long", "a line over 639 bytes gives ERR long", r)
    r = link.ask("ZZ " + "a" * 590, "")
    check(r == "ERR unknown", "a 593 byte line is accepted (the spec allows 600) and judged as a command", r)
    r = link.ask("H", "OK OPENDESK")
    check(r is not None, "the board still answers after an overlong line")
    r = link.ask("H\r", "OK OPENDESK")
    check(r is not None, "a CRLF line ending is accepted")
    # A staged descriptor that is refused must change nothing.
    orig = link.ask("H", "OK OPENDESK")
    good = D.build(name="Refused", keys=("direct", [4, 5]))
    bad = {
        "wrong CRC": (good, (D.crc8(good) + 1) & 0xFF, len(good)),
        "length below the header": (good, D.crc8(good), 3),
        "length above the limit": (good, D.crc8(good), 250),
    }
    dup = D.build(name="Dup", keys=("direct", [4, 4]))
    illegal = D.build(name="Illegal", keys=("direct", [4, 23]))
    badpage = D.build(name="Pages", keys=("direct", [4, 5]), pages=9, indicator=("none",))
    toomany = D.build(name="Slots", grid=(8, 8), keys=("matrix", 1, list(range(8)), list(range(8, 16))), pages=5)
    adc = D.build(name="Adc", keys=("direct", [4, 5]), sliders=[(9, 0)])
    i2c = D.build(name="I2c", keys=("direct", [6, 7]), screen=(1, 0x3C, 4, 6))
    leds = D.build(name="Leds", keys=("direct", [4, 5]), pages=2, indicator=("leds", [6], False))
    # v2.1: no grid keys is only for a media display (role exactly 2) with at least one encoder
    nokeys1 = D.build(name="NoKeys1", role=1, grid=(0, 0), keys=None, encoders=[(9, 10, 14, 0)])
    nokeys3 = D.build(name="NoKeys3", role=3, grid=(0, 0), keys=None, encoders=[(9, 10, 14, 0)])
    nokeysE = D.build(name="NoKeysE", role=2, grid=(0, 0), keys=None)
    # v2.2: two screens
    oled_a, oled_b = (1, 0x3C, 4, 5), (1, 0x3D, 4, 5)
    same_addr = D.build(name="SameAddr", keys=("direct", [14, 15]), screens=[oled_a, (2, 0x3C, 4, 5)])
    two_pairs = D.build(name="TwoPairs", keys=("direct", [14, 15]), screens=[oled_a, (1, 0x3D, 8, 9)])
    par = (5, 16, 2, 6, 7, 8, 9, 10, 11)
    par_clash = D.build(name="ParClash", keys=("direct", [14, 15]), screens=[par, (5, 20, 4, 6, 7, 8, 9, 10, 12)])
    i2c_key = D.build(name="I2cKey", keys=("direct", [14, 5]), screens=[oled_a, (1, 0x3D, 2, 3)])
    for name, blob in [("two screens at the same I2C address on one bus", same_addr),
                       ("two screens on one I2C block but different pin pairs", two_pairs),
                       ("two parallel LCDs sharing a pin", par_clash),
                       ("a second screen on a pin a key uses", i2c_key),
                       ("duplicate pin", dup), ("no keys on a deck (role 1)", nokeys1),
                       ("no keys on a deck + media display (role 3)", nokeys3),
                       ("no keys and no encoder on a media display", nokeysE), ("a pin that does not exist", illegal), ("9 pages", badpage),
                       ("more actions than slots", toomany), ("a slider on a digital pin", adc),
                       ("I2C pins that are not a bus pair", i2c),
                       ("one LED for two pages", leds)]:
        bad[name] = (blob, D.crc8(blob), len(blob))
    for name, (blob, crc, n) in bad.items():
        for off in range(0, len(blob), 32):
            link.ask(f"CW {off} {blob[off:off + 32].hex().upper()}", "OK")
        r = link.ask(f"CC {n} {crc}", "")
        check(r is not None and r.startswith("ERR"), f"CC refuses {name}", r)
    time.sleep(0.5)
    r = link.ask("H", "OK OPENDESK")
    check(r == orig, "the board did not reboot or change after refused descriptors", r)


def test_screen_commands(link, h):
    print("screen and buzzer commands")
    rows, cols = int(h["rows"]), int(h["cols"])
    if rows == 0:
        for cmd in ("TC", "TW 0 0 hi", "TB 0 0 4 50", "TL 100"):
            r = link.ask(cmd, "")
            check(r is not None and r.startswith("ERR"), f"{cmd.split()[0]} without a screen gives ERR", r)
    else:
        for cmd in ("TC", "TW 0 0 hello world", f"TW {rows - 1} {cols - 1} clipped at the edge", "TB 0 0 8 50",
                    "TB 0 0 99 100", "TL 128"):
            r = link.ask(cmd, "")
            check(r == "OK", f"'{cmd}' is acknowledged", r)
        for cmd in (f"TW {rows} 0 x", f"TW 0 {cols} x", "TW 0 x y", "TB 0 0 4", "TL x"):
            r = link.ask(cmd, "")
            check(r is not None and r.startswith("ERR"), f"'{cmd}' gives ERR", r)
    nscr = int(h.get("nscr", "1" if rows else "0"))
    if nscr == 0:
        r = link.ask("TS 0", "")
        check(r is not None and r.startswith("ERR"), "TS 0 without a screen gives ERR", r)
    else:
        for n in range(nscr):
            r = link.ask(f"TS {n}", "")
            check(r == "OK", f"TS {n} selects screen {n}", r)
        for cmd in (f"TS {nscr}", "TS 9", "TS x", "TS", "TS -1"):
            r = link.ask(cmd, "")
            check(r is not None and r.startswith("ERR"), f"'{cmd}' gives ERR", r)
        link.ask("TS 0", "")
    r = link.ask("TN 0 Main", "")
    check(r == "OK", "TN names page 0", r)
    r = link.ask(f"TN {h['pages']} Nope", "")
    check(r is not None and r.startswith("ERR"), "TN for a page that does not exist gives ERR", r)
    r = link.ask("BZ 0 0", "")
    check(r is not None and (r == "OK" or r.startswith("ERR")), "BZ answers OK or ERR (no buzzer configured)", r)
    if h.get("sounds") == "1":
        for cmd in ("BS 0", "BS 1", "BS 6"):
            r = link.ask(cmd, "")
            check(r == "OK" or r == "ERR sounds", f"'{cmd}' answers OK (or 'ERR sounds' when UI sounds are off in the flags)", r)
        link.ask("BS 0", "")
    else:
        r = link.ask("BS 1", "")
        check(r is not None and r.startswith("ERR"), "BS without a buzzer gives ERR", r)
    for cmd in ("BS 7", "BS x", "BS"):
        r = link.ask(cmd, "")
        check(r is not None and r.startswith("ERR"), f"'{cmd}' gives ERR", r)


def test_events_while_idle(link):
    print("events")
    link.events.clear()
    link.drain(0.6)
    bad = [e for e in link.events if not (EVENT.match(e) or re.match(r"^P \d+$", e))]
    check(not bad, "only well formed event lines appear on the port while idle", str(bad))
    sliders = [e for e in link.events if e.startswith("A ")]
    if sliders:
        print(f"        (slider events seen: {len(sliders)} in 0.6 s)")
        check(len(sliders) <= 0.6 * 50 + 2, "slider events stay under 50 per second")


def reconnect(link, wait=15.0):
    """The board drops off USB and comes back after a descriptor change."""
    link.close()
    time.sleep(1.0)
    end = time.time() + wait
    err = None
    while time.time() < end:
        try:
            link.open()
            r = link.ask("H", "OK OPENDESK", timeout=1.0)
            if r:
                return r
            link.close()
        except Exception as e:  # port not back yet
            err = e
            time.sleep(0.5)
    print("   could not reconnect:", err)
    return None


def test_reconfigure(link, h0):
    print("reconfigure round trip (writes a test descriptor, then restores yours)")
    original = read_descriptor(link)
    was_factory = original == D.FACTORY
    # Inputs only, plus three outputs on GP0, GP1 and GP21 (the factory deck does not use them), active low LEDs.
    test = D.build(
        name="Test Rig", role=1, grid=(2, 3), keys=("matrix", 1, [4, 5], [6, 7, 8]),
        encoders=[(9, 10, 14, 0), (15, 16, D.NONE, 3)], sliders=[(26, 1), (27, 0)],
        pages=3, indicator=("leds", [0, 1, 21], True, True), buzzer=None)
    r = write_descriptor(link, test)
    check(r == "OK", "CW x N + CC with a valid CRC is accepted", r)
    r = reconnect(link)
    if not check(r is not None, "the board comes back on USB"):
        return
    h = hello_fields(r)
    check(h.get("id") == h0.get("id"), "the id survives the reboot", f"{h.get('id')} vs {h0.get('id')}")
    check(h.get("name") == "Test_Rig", "name from the descriptor", h.get("name"))
    check((h.get("keys"), h.get("enc"), h.get("sliders"), h.get("pages")) == ("7", "2", "2", "3"),
          "keys=7 (6 grid + 1 encoder button) enc=2 sliders=2 pages=3",
          f"{h.get('keys')} {h.get('enc')} {h.get('sliders')} {h.get('pages')}")
    check(h.get("slots") == "256" and h.get("slot") == "32", "slot=32 slots=256")
    check(read_descriptor(link) == test, "CR reads back exactly what was written")
    # 3 pages * (7 keys + 4 encoder slots) = 33 slots, the last one is index 32
    last = "00" * 32
    r = link.ask(f"R 32", "S 32 ")
    check(r is not None and not r.startswith("ERR"), "slot 32 (last one in use) can be read", r)
    for n in range(3):
        r = link.ask(f"PS {n}", "P ")
        check(r == f"P {n}", f"PS {n} works with 3 pages", r)
    r = link.ask("PS 3", "")
    check(r is not None and r.startswith("ERR"), "PS 3 is refused with 3 pages", r)
    link.ask("PS 0", "P ")
    time.sleep(0.3)
    link.events.clear()
    link.drain(0.5)
    check(not [e for e in link.events if e.startswith(("K ", "R "))], "no key or encoder events from unconnected pins")

    # Second stage: an OLED on GP4/GP5 as page indicator, plus a buzzer. Nothing needs to be wired: with no screen
    # attached the firmware still answers every text command (core 1 just finds nobody on the bus).
    scr = D.build(name="Scr Deck", role=1, grid=(1, 2), keys=("direct", [6, 7]), pages=2, indicator=("screen",),
                  screen=(1, 0x3C, 4, 5), buzzer=(15, 0))
    r = write_descriptor(link, scr)
    check(r == "OK", "a descriptor with an OLED, screen indicator and buzzer is accepted", r)
    r = reconnect(link)
    if check(r is not None, "the board comes back with the screen descriptor"):
        h = hello_fields(r)
        check((h.get("cols"), h.get("rows"), h.get("pages")) == ("16", "8", "2"), "cols=16 rows=8 pages=2",
              f"{h.get('cols')} {h.get('rows')} {h.get('pages')}")
        for cmd in ("TC", "TW 0 0 hello", "TW 7 15 x", "TB 3 0 16 50", "TL 100", "TN 0 Main", "TN 1 Second", "BZ 880 20", "BZ 0 0"):
            r = link.ask(cmd, "")
            check(r == "OK", f"'{cmd}' is acknowledged", r)
        for cmd in ("TW 8 0 x", "TW 0 16 x", "TB 8 0 4 50"):
            r = link.ask(cmd, "")
            check(r is not None and r.startswith("ERR"), f"'{cmd}' gives ERR", r)
        check(read_descriptor(link) == scr, "CR reads back the screen descriptor")
        check(h.get("sounds") == "1" and h.get("boot") == "1", "hello says sounds=1 boot=1", f"{h.get('sounds')} {h.get('boot')}")
        r = link.ask("BS 1", "")
        check(r is not None and r.startswith("ERR"), "BS is refused when the buzzer flags leave UI sounds off", r)

    # Third stage (v2.1): a media display without grid keys: two encoders (one push button), a 20x4 character LCD on
    # GP4/GP5, a buzzer with UI sounds, a filled WS2812 progress strip on GP22.
    pan = D.build(name="Info Panel", role=2, grid=(0, 0), keys=None, encoders=[(9, 10, 14, 0), (15, 16, D.NONE, 3)],
                  pages=3, indicator=("strip", 22, 3, True), screen=(4, 0x27, 20, 4, 4, 5), buzzer=(17, 3))
    r = write_descriptor(link, pan)
    check(r == "OK", "a keyless media display (role 2, grid 0x0, 2 encoders) with a 20x4 LCD is accepted", r)
    r = reconnect(link)
    if check(r is not None, "the board comes back as the keyless media display"):
        h = hello_fields(r)
        check((h.get("keys"), h.get("enc"), h.get("role"), h.get("pages")) == ("1", "2", "2", "3"),
              "keys=1 (the one encoder button) enc=2 role=2 pages=3", f"{h.get('keys')} {h.get('enc')} {h.get('role')} {h.get('pages')}")
        check((h.get("cols"), h.get("rows")) == ("20", "4"), "cols=20 rows=4", f"{h.get('cols')} {h.get('rows')}")
        check(h.get("sounds") == "1" and h.get("boot") == "1", "hello says sounds=1 boot=1", f"{h.get('sounds')} {h.get('boot')}")
        check(read_descriptor(link) == pan, "CR reads back the keyless descriptor")
        for cmd in ("TC", "TW 0 0 hello", "TW 3 19 x", "TW 3 0 " + "x" * 40, "TB 3 0 20 100", "TB 2 5 15 50", "TL 100", "BS 0",
                    "BS 1", "BS 2", "BS 3", "BS 4", "BS 5", "BS 6", "BS 0"):
            r = link.ask(cmd, "")
            check(r == "OK", f"'{cmd}' is acknowledged", r)
        for cmd in ("TW 4 0 x", "TW 0 20 x", "TB 4 0 4 50", "BS 7", "BS x"):
            r = link.ask(cmd, "")
            check(r is not None and r.startswith("ERR"), f"'{cmd}' gives ERR", r)
        r = link.ask("R 14", "S 14 ")
        check(r is not None and not r.startswith("ERR"), "slot 14 (last of 3 pages x (1 + 4)) can be read", r)
        for n in range(3):
            r = link.ask(f"PS {n}", "P ")
            check(r == f"P {n}", f"PS {n} works with 3 pages", r)
        link.ask("PS 0", "P ")

    # Fourth stage (v2.2): two screens, an SSD1306 on I2C0 (GP4/GP5) and a 20x4 PCF8574 LCD at the same address 0x3C on I2C1
    # (GP2/GP3), on a keyless media display. Nothing needs to be attached.
    two = D.build(name="Two Screens", role=2, grid=(0, 0), keys=None, encoders=[(9, 10, 14, 0)],
                  screens=[(1, 0x3C, 4, 5), (4, 0x3C, 20, 4, 2, 3)])
    r = write_descriptor(link, two)
    check(r == "OK", "a descriptor with two screens (same address on different I2C buses) is accepted", r)
    r = reconnect(link)
    if check(r is not None, "the board comes back with two screens"):
        h = hello_fields(r)
        check((h.get("nscr"), h.get("scr"), h.get("cols"), h.get("rows"), h.get("boot")) == ("2", "16x8,20x4", "16", "8", "1"),
              "nscr=2 scr=16x8,20x4 cols=16 rows=8 boot=1", f"{h.get('nscr')} {h.get('scr')} {h.get('cols')} {h.get('rows')} {h.get('boot')}")
        check(read_descriptor(link) == two, "CR reads back the two screen descriptor")
        # screen 0 is selected after a reboot: 16x8 accepts column 15 and row 7, refuses column 19
        for cmd, want in [("TW 7 15 a", "OK"), ("TW 3 19 b", "ERR"), ("TS 1", "OK"), ("TW 3 19 c", "OK"), ("TW 7 0 d", "ERR"),
                          ("TB 3 0 20 100", "OK"), ("TL 100", "OK"), ("TC", "OK"), ("TS 2", "ERR"), ("TS 0", "OK"), ("TW 7 0 e", "OK")]:
            r = link.ask(cmd, "")
            check(r is not None and r.startswith(want), f"'{cmd}' answers {want}", r)
        link.ask("TS 1", "")
        link.ask("TW 3 19 c", "")
        link.ask("TS 0", "")
        link.ask("TW 0 0 zero", "")
        link.ask("TS 1", "")
        link.ask("TW 1 0 one", "")
        if MOCK is not None:   # the model keeps what was drawn on each screen
            c = MOCK.cells
            check(c.get((0, 0, 0)) == "z" and c.get((1, 1, 0)) == "o" and (1, 0, 0) not in c and (0, 1, 0) not in c,
                  "text drawn after TS lands on the selected screen only (model)", str(sorted(c)[:6]))
            check(c.get((1, 3, 19)) == "c" and (0, 3, 19) not in c, "TW 3 19 reached screen 1 and not screen 0 (model)", str(c))
            link.ask("TS 0", "")
            link.ask("TC", "")
            check((0, 0, 0) not in MOCK.cells and (1, 1, 0) in MOCK.cells, "TC clears the selected screen only (model)")
        link.ask("TS 0", "")

    # Restore.
    if was_factory:
        r = link.ask("CZ", "OK", timeout=5.0)
        check(r == "OK", "CZ is acknowledged (restores the built in default)", r)
    else:
        r = write_descriptor(link, original)
        check(r == "OK", "your original descriptor is written back", r)
    r = reconnect(link)
    if check(r is not None, "the board comes back again"):
        h2 = hello_fields(r)
        check((h2.get("keys"), h2.get("name")) == (h0.get("keys"), h0.get("name")),
              "original configuration is back", f"{h2.get('keys')} {h2.get('name')}")
        check(read_descriptor(link) == original, "descriptor is byte for byte the original")
        check(h2.get("id") == h0.get("id"), "id unchanged")


# ---------------------------------------------------------------------------------------------------------
def selftest():
    print("descriptor encoder against the bytes Rust produces")
    for name, (hexstr, blob) in D.GOLDEN.items():
        check(blob.hex().upper() == hexstr, f"{name} descriptor matches Rust byte for byte")
    check(D.crc8(b"123456789") == 0xF4, "CRC-8 check value")
    check(D.crc8(D.FACTORY) == 242, "CRC-8 of the factory descriptor matches Rust (242)")
    return finish()


def find_port():
    from serial.tools import list_ports
    for p in list_ports.comports():
        if p.vid == VID and p.pid == PID:
            return p.device
    for p in list_ports.comports():
        if "OpenDesk" in (p.product or ""):
            return p.device
    return None


def finish():
    print()
    print(f"{passed} checks passed, {len(failed)} failed")
    for f in failed:
        print("  FAILED:", f)
    return 0 if not failed else 1


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("port", nargs="?", help="serial port of the board to test (required unless --mock; never guessed)")
    ap.add_argument("--reconfigure", action="store_true", help="also write a test descriptor and restore yours")
    ap.add_argument("--selftest", action="store_true", help="no board: check the test's own descriptor encoder")
    ap.add_argument("--mock", action="store_true", help="no board: run against a software model of the firmware")
    a = ap.parse_args()

    if a.selftest:
        return selftest()

    if a.mock:
        global MOCK
        from fake_device import FakeSerial
        dev = FakeSerial()
        MOCK = dev

        def opener():
            dev._rx.clear()
            dev._reboot_at = 0.0 if dev._reboot_at < time.time() else dev._reboot_at
            dev.is_open = True
            dev.page = 0
            return dev
    else:
        try:
            import serial
        except ImportError:
            print("pyserial is missing: pip install pyserial")
            return 2
        # Never guess: this test writes to the board's memory, so a real board must be named on purpose.
        port = a.port
        if not port:
            print("Name the serial port of a board you want to test on (for example COM5), or use --mock.")
            print("It will not pick one for you: it writes to the board's memory.")
            return 2
        print("using", port)

        def opener():
            # 115200 baud; opening at 1200 baud would reboot the Pico into its bootloader (BOOTSEL), never do that.
            return serial.Serial(port, 115200, timeout=0.3, dsrdtr=False, rtscts=False)

    link = Link(opener)
    link.open()
    h = test_hello(link)
    if h is None:
        print("The board did not answer the hello; is it running the v2 firmware (and is the app closed)?")
        link.close()
        return 1
    test_descriptor_read(link, h)
    test_slots(link, h)
    test_pages(link, h)
    test_errors(link, h)
    test_screen_commands(link, h)
    test_events_while_idle(link)
    if a.reconfigure:
        test_reconfigure(link, h)
    else:
        print("(skipped the reconfigure round trip: run with --reconfigure)")
    link.close()
    return finish()


if __name__ == "__main__":
    sys.exit(main())
