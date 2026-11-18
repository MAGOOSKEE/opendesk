#!/usr/bin/env python3
"""Hardware free test of the OpenDesk protocol v2 firmware (firmware/promicro) over its USB serial port.

Nothing needs to be wired to the board: it only talks to it. By default the test is read only apart from
one scratch action slot (restored afterwards) and the page number. With --reconfigure it also writes a test
device descriptor, lets the board reboot into it, checks it, and then puts the original descriptor back.

    pip install pyserial
    python test_protocol.py                 # finds the board by its USB id (1B4F:9206)
    python test_protocol.py COM5            # or name the port
    python test_protocol.py COM5 --reconfigure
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

VID, PID = 0x1B4F, 0x9206
EVENT = re.compile(r"^(K \d+ [01]|R \d+ -?\d+|A \d+ \d+)$")  # `P n` is both an event and the PG/PS reply

passed = 0
failed = []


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
    check(h.get("fw", "").startswith("promicro-"), "fw is promicro-<version>", h.get("fw"))
    check(h.get("chip") == "atmega32u4", "chip=atmega32u4", h.get("chip"))
    check(h.get("slot") == "24", "slot=24", h.get("slot"))
    check(h.get("slots") == "34", "slots=34 (1 KB EEPROM minus header and descriptor space)", h.get("slots"))
    for k in ("keys", "pages", "enc", "sliders", "role", "cols", "rows"):
        check(h.get(k, "").isdigit(), f"{k} is a number", h.get(k))
    check(h.get("screens") == "1,2,3,4,5", "screens lists the kinds this firmware drives", h.get("screens"))
    keys, pages, enc = int(h["keys"]), int(h["pages"]), int(h["enc"])
    check(1 <= pages <= 8, "pages in 1..8")
    check(pages * (keys + 2 * enc) <= int(h["slots"]), "pages * (keys + 2*enc) fits in slots")
    check(len(r) < 200, "hello line is short enough", str(len(r)))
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
    check(("boot" in h) == (int(h["rows"]) > 0), "boot=1 is advertised exactly when a screen is configured",
          f"boot={h.get('boot')} rows={h['rows']}")
    check(("sounds" in h) == (d["buzzer"] is not None), "sounds=1 is advertised exactly when a buzzer is configured",
          f"sounds={h.get('sounds')} buzzer={d['buzzer']}")
    shown = D.known_screens(d["screens"])
    check(h.get("nscr") == str(len(shown)), "nscr equals the number of screens the descriptor drives",
          f"nscr={h.get('nscr')} screens={len(shown)}")
    if shown:
        want = ",".join(f"{c}x{r}" for c, r in map(D.screen_size, shown))
        check(h.get("scr") == want, "scr lists the text cells of every screen, screen 0 first", f"{h.get('scr')} vs {want}")
        check(h.get("scr", "").split("x")[0] == h["cols"] and h["scr"].split(",")[0] == f"{h['cols']}x{h['rows']}",
              "the first scr entry equals cols and rows")
    else:
        check("scr" not in h, "no screen: no scr token")
    if d["grid_keys"] == 0:
        check(d["role"] == 2 and len(d["encoders"]) >= 1, "no grid keys only on a role 2 device with an encoder")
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
    text = (b"OpenDesk text 0123456789"[:size - 5]).ljust(size - 5, b"x")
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
    r = link.ask("H" + "x" * 150, "")
    check(r is not None and r.startswith("ERR"), "an overlong line gives ERR", r)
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
    illegal = D.build(name="Illegal", keys=("direct", [4, 11]))
    badpage = D.build(name="Pages", keys=("direct", [4, 5]), pages=9, indicator=("none",))
    toomany = D.build(name="Slots", grid=(1, 8), keys=("direct", [2, 3, 4, 5, 6, 7, 8, 9]), pages=8)
    adc = D.build(name="Adc", keys=("direct", [4, 5]), sliders=[(9, 0)])
    leds = D.build(name="Leds", keys=("direct", [4, 5]), pages=2, indicator=("leds", [6], False))
    nokeys1 = D.build(name="NoKeys", role=1, grid=(0, 0), keys=None, encoders=[(4, 5, 6, 0)])
    nokeys3 = D.build(name="NoKeys3", role=3, grid=(0, 0), keys=None, encoders=[(4, 5, 6, 0)])
    nokeys_noenc = D.build(name="NoEnc", role=2, grid=(0, 0), keys=None)
    longstrip = D.build(name="Strip", pages=2, indicator=("strip", 6, 17))
    dupaddr = D.build(name="Dup", screens=[(1, 0x3C, 2, 3), (2, 0x3C, 2, 3)])
    i2cdup = D.build(name="I2cdup", screens=[(1, 0x3C, 2, 3), (4, 0x3C, 20, 4, 2, 3)])
    pin2 = D.build(name="Pin2", keys=("direct", [2, 5]), screens=[(1, 0x3C, 2, 3), (2, 0x3D, 2, 3)])
    parclash = D.build(name="Par", keys=("direct", [4, 5]), screens=[(5, 20, 4, 8, 9, 10, 14, 15, 16), (5, 16, 2, 4, 9, 10, 14, 15, 16)])
    for name, blob in [("two screens on one I2C address", dupaddr), ("an OLED and an LCD on one I2C address", i2cdup),
                       ("two I2C screens and a key on pin 2", pin2), ("two parallel LCDs that share pins", parclash),
                       ("no keys on a deck (role 1)", nokeys1), ("no keys on role 3 (exactly 2 only)", nokeys3),
                       ("no keys and no encoder", nokeys_noenc), ("a 17 pixel strip", longstrip),("duplicate pin", dup), ("a pin that does not exist", illegal), ("9 pages", badpage),
                       ("more actions than slots", toomany), ("a slider on a digital pin", adc),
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
    r = link.ask("TN 0 Main", "")
    check(r == "OK", "TN names page 0", r)
    r = link.ask(f"TN {h['pages']} Nope", "")
    check(r is not None and r.startswith("ERR"), "TN for a page that does not exist gives ERR", r)
    r = link.ask("BZ 0 0", "")
    check(r is not None and (r == "OK" or r.startswith("ERR")), "BZ answers OK or ERR (no buzzer configured)", r)
    if (cols, rows) == (20, 4):
        for cmd in ("TW 3 19 x", "TW 2 0 row two", "TB 3 0 20 100", "TB 2 10 10 50"):
            r = link.ask(cmd, "")
            check(r == "OK", f"20x4 grid: '{cmd}' is acknowledged", r)
        for cmd in ("TW 4 0 x", "TW 0 20 x", "TB 4 0 5 5", "TB 0 20 5 5"):
            r = link.ask(cmd, "")
            check(r is not None and r.startswith("ERR"), f"20x4 grid: '{cmd}' is outside the grid and gives ERR", r)
    test_sounds(link, h)
    test_screen_select(link, h)


def test_screen_select(link, h):
    print("screen selection (TS)")
    n = int(h.get("nscr", "0"))
    sizes = [tuple(map(int, x.split("x"))) for x in h["scr"].split(",")] if n else []
    for k in range(n):
        r = link.ask(f"TS {k}", "")
        check(r == "OK", f"TS {k} is acknowledged", r)
        cols, rows = sizes[k]
        for cmd in (f"TW {rows - 1} {cols - 1} x", f"TB {rows - 1} 0 {cols} 50", "TC", "TL 100"):
            r = link.ask(cmd, "")
            check(r == "OK", f"screen {k}: '{cmd}' is acknowledged", r)
        for cmd in (f"TW {rows} 0 x", f"TW 0 {cols} x"):
            r = link.ask(cmd, "")
            check(r is not None and r.startswith("ERR"), f"screen {k}: '{cmd}' is outside its {cols}x{rows} grid", r)
    for cmd in (f"TS {n}", "TS 9", "TS -1", "TS x", "TS", "TS 0 1"):
        r = link.ask(cmd, "")
        check(r is not None and r.startswith("ERR"), f"'{cmd}' gives ERR ({n} screen(s))", r)
    if n:
        r = link.ask("TS 0", "")
        check(r == "OK", "back to screen 0", r)
    r = link.ask("TN 0 Main", "")
    check(r == "OK", "TN does not depend on the selected screen", r)


def test_sounds(link, h):
    print("UI sounds (BS)")
    blob = read_descriptor(link)
    buzzer = D.parse(blob)["buzzer"] if blob else None
    if buzzer is None:
        check("sounds" not in h, "no buzzer configured: no sounds token in the hello")
        for cmd in ("BS 1", "BS 0"):
            r = link.ask(cmd, "")
            check(r is not None and r.startswith("ERR"), f"'{cmd}' without a buzzer gives ERR", r)
        return
    check(h.get("sounds") == "1", "a buzzer is configured: sounds=1 in the hello", h.get("sounds"))
    if buzzer[1] & 2:
        for sid in range(7):
            r = link.ask(f"BS {sid}", "")
            check(r == "OK", f"BS {sid} is acknowledged", r)
            time.sleep(0.2 if sid else 0)  # let a sound finish; the firmware never blocks on it
        link.ask("BS 0", "")
    else:
        r = link.ask("BS 1", "")
        check(r is not None and r.startswith("ERR"), "UI sounds are off in the buzzer flags: BS 1 gives ERR", r)
        r = link.ask("BS 0", "")
        check(r == "OK", "BS 0 (stop) is still accepted", r)
    for cmd in ("BS 7", "BS 99", "BS x", "BS", "BS -1"):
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
    # Inputs only, plus three outputs on pins the factory deck does not use (0, 1, 21), active low LEDs.
    test = D.build(
        name="Test Rig", role=1, grid=(2, 3), keys=("matrix", 1, [4, 5], [6, 7, 8]),
        encoders=[(9, 10, 14, 0), (15, 16, D.NONE, 3)], sliders=[(18, 1), (19, 0)],
        pages=3, indicator=("leds", [0, 1, 21], True, True), buzzer=None)   # active low, fill mode (v2.1)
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
    check(h.get("slots") == "34" and h.get("slot") == "24", "slot=24 slots=34")
    check(read_descriptor(link) == test, "CR reads back exactly what was written")
    # 3 pages * (7 keys + 4 encoder slots) = 33 slots, the last one is index 32
    last = "00" * 24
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
    check("boot" not in h and "sounds" not in h, "no screen and no buzzer: no boot= or sounds= token")

    # v2.1: a media display without grid keys, a 20x4 screen and a buzzer with UI sounds. Encoder pins are inputs with
    # pull ups (4..9 are key pins on the factory deck), the buzzer is on 21, which the factory deck does not use.
    media = D.build(name="Media Rig", role=2, grid=(0, 0), keys=None,
                    encoders=[(4, 5, 6, 0), (7, 8, 9, 0)], pages=1, indicator=("none",),
                    screen=(4, 0x27, 20, 4, 2, 3), buzzer=(21, 3))
    r = write_descriptor(link, media)
    check(r == "OK", "v2.1: a zero key media display descriptor is accepted", r)
    r = reconnect(link)
    if check(r is not None, "v2.1: the board comes back"):
        h = hello_fields(r)
        check(h.get("name") == "Media_Rig", "v2.1: name from the descriptor", h.get("name"))
        check((h.get("keys"), h.get("enc"), h.get("role"), h.get("cols"), h.get("rows")) == ("2", "2", "2", "20", "4"),
              "v2.1: keys=2 (encoder buttons only) enc=2 role=2 cols=20 rows=4",
              f"{h.get('keys')} {h.get('enc')} {h.get('role')} {h.get('cols')} {h.get('rows')}")
        check(h.get("sounds") == "1" and h.get("boot") == "1", "v2.1: sounds=1 and boot=1 in the hello",
              f"{h.get('sounds')} {h.get('boot')}")
        check(read_descriptor(link) == media, "v2.1: CR reads back the media display descriptor")
        # 1 page * (2 buttons + 4 turn slots) = 6 slots
        r = link.ask("R 5", "S 5 ")
        check(r is not None and not r.startswith("ERR"), "v2.1: slot 5 (last of 6 in use) can be read", r)
        test_screen_commands(link, h)
        # Rename: the same descriptor with another name, written with CC, shows in the hello and in CR after the reboot.
        renamed = D.build(name="Renamed Pad 2", role=2, grid=(0, 0), keys=None,
                          encoders=[(4, 5, 6, 0), (7, 8, 9, 0)], pages=1, indicator=("none",),
                          screen=(4, 0x27, 20, 4, 2, 3), buzzer=(21, 3))
        r = write_descriptor(link, renamed)
        check(r == "OK", "v2.1: a descriptor with a new name is accepted", r)
        r = reconnect(link)
        if check(r is not None, "v2.1: the board comes back after the rename"):
            h = hello_fields(r)
            check(h.get("name") == "Renamed_Pad_2", "v2.1: the hello shows the new name (spaces as underscores)", h.get("name"))
            blob = read_descriptor(link)
            check(blob == renamed and D.parse(blob)["name"] == "Renamed Pad 2", "v2.1: CR returns the new name")
            check(h.get("id") == h0.get("id"), "v2.1: the id is unchanged by a rename")

    # v2.2: two screens (an OLED 128x64 at 0x3C and an OLED 128x32 at 0x3D, both on pins 2 and 3).
    dual = D.build(name="Dual Rig", role=2, grid=(0, 0), keys=None, encoders=[(4, 5, 6, 0)],
                   screens=[(1, 0x3C, 2, 3), (2, 0x3D, 2, 3)], buzzer=(21, 3))
    r = write_descriptor(link, dual)
    check(r == "OK", "v2.2: a descriptor with two screens is accepted", r)
    r = reconnect(link)
    if check(r is not None, "v2.2: the board comes back"):
        h = hello_fields(r)
        check((h.get("nscr"), h.get("scr"), h.get("cols"), h.get("rows")) == ("2", "16x8,16x4", "16", "8"),
              "v2.2: nscr=2 scr=16x8,16x4 and cols/rows of screen 0", f"{h.get('nscr')} {h.get('scr')} {h.get('cols')}x{h.get('rows')}")
        check(h.get("boot") == "1", "v2.2: boot=1", h.get("boot"))
        check(read_descriptor(link) == dual, "v2.2: CR reads back both screen tags")
        test_screen_select(link, h)
        r = link.ask("TS 1", "")
        check(r == "OK", "v2.2: TS 1 selects the second screen", r)
        r = link.ask("TW 4 0 x", "")
        check(r is not None and r.startswith("ERR"), "v2.2: row 4 does not exist on the 128x32 screen (screen 1)", r)
        r = link.ask("TW 7 0 x", "")
        check(r is not None and r.startswith("ERR"), "v2.2: ... and row 7 neither", r)
        r = link.ask("TS 0", "")
        r = link.ask("TW 7 0 x", "")
        check(r == "OK", "v2.2: row 7 exists on screen 0", r)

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
    check(D.crc8(D.FACTORY) == 112, "CRC-8 of the factory descriptor matches Rust (112)")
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
        from fake_device import FakeSerial
        dev = FakeSerial()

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
            # 115200 baud; opening at 1200 baud would reboot a Pro Micro into its bootloader, never do that.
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
