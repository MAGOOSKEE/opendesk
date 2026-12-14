"""A software model of the v2.1 firmware's serial protocol, used to test the test script itself
(`python test_protocol.py --mock`) when no board is attached. It is NOT the firmware: it only mirrors what
docs/PROTOCOL-v2.md and firmware/promicro say, so a green run against it proves the script, not the board."""

import threading
import time
from collections import deque

from descriptor import FACTORY, MAX_LEN, crc8, known_screens, parse, screen_size

SLOT = 24
SLOTS = 34
LEGAL = set(range(0, 11)) | {14, 15, 16, 18, 19, 20, 21}
STRIP_MAX = 16
FW = "promicro-2.1.0"


def tags_seen(blob):
    out, i, body = set(), 0, blob[4:]
    while i + 2 <= len(body):
        out.add(str(body[i]))
        i += 2 + body[i + 1]
    return out


class FakeSerial:
    """Quacks like the parts of serial.Serial that the tests use."""

    def __init__(self):
        self.desc = None  # None = built in default
        self.slots = [bytes(SLOT) for _ in range(SLOTS)]
        self.id = "9F3A22C1"
        self.stage = bytearray(MAX_LEN)
        self.page = 0
        self._rx = deque()
        self._buf = b""
        self.is_open = True
        self._reboot_at = 0.0
        self._lock = threading.Lock()
        self.grids = None         # one grid (rows of characters) per screen, for tests that look at what was drawn
        self.sel = 0              # screen chosen with TS
        self.played = []          # sound ids / tones the buzzer was asked for
        self._factory_slots()

    # ---- device model ----
    def _blob(self):
        return self.desc if self.desc is not None else FACTORY

    def _cfg(self):
        return parse(self._blob())

    def _factory_slots(self):
        cfg = self._cfg()
        self.slots = [bytes(SLOT) for _ in range(SLOTS)]
        for i in range(min(12, cfg["keys"])):
            self.slots[i] = bytes([1, 0, 0x68 + i, 0, 0]) + bytes(SLOT - 5)

    def _reply(self, line):
        self._rx.append((line + "\n").encode())

    def _validate(self, blob):
        if not 4 <= len(blob) <= MAX_LEN:
            return "length"
        if blob[:2] != b"OD":
            return "magic"
        if blob[2] != 1:
            return "version"
        if blob[3] != len(blob) - 4:
            return "length"
        body, i, used = blob[4:], 0, []
        pages, sliders, ngrid, nenc, nbtn, role = 1, [], 0, 0, 0, 1
        grid, indicator, screens, i2c_addr = None, 0, [], []
        while i + 2 <= len(body):
            tag, n = body[i], body[i + 1]
            if i + 2 + n > len(body):
                return "truncated"
            v = body[i + 2:i + 2 + n]
            i += 2 + n
            if tag == 2 and n >= 1:
                role = v[0]
            elif tag == 3 and n >= 2:
                grid = (v[0], v[1])
            elif tag == 4:
                used += list(v)
                ngrid = len(v)
            elif tag == 5:
                used += list(v[3:])
                ngrid = v[1] * v[2]
            elif tag == 6:
                used += [p for p in v[:3] if p != 0xFF]
                nenc += 1
                nbtn += 1 if v[2] != 0xFF else 0
            elif tag == 7:
                used += [v[0]]
                sliders.append(v[0])
            elif tag == 8:
                pages = v[0]
                indicator = v[1] if n > 1 else 0
                if not 1 <= pages <= 8:
                    return "pages"
                if indicator == 1:
                    leds = list(v[2:-1])
                    used += leds
                    if len(leds) != pages:
                        return "leds"
                elif indicator == 2:
                    count = v[3] if n >= 4 else 0
                    if n < 4 or count < pages or count > STRIP_MAX:
                        return "strip"
                    used.append(v[2])
            elif tag == 9:
                sc = tuple(v)
                if sc and 1 <= sc[0] <= 5 and len(screens) < 2:
                    if sc[0] <= 4:
                        if sc[1] in i2c_addr:
                            return "dup addr"
                        i2c_addr.append(sc[1])
                    else:
                        used += list(sc[3:9])
                    screens.append(sc)
            elif tag == 10 and n >= 2:
                used.append(v[0])
        if ngrid == 0 and not sliders and not (role == 2 and nenc >= 1):
            return "keys"
        if ngrid == 0 and grid not in (None, (0, 0)):
            return "grid"
        if i2c_addr:
            used += [2, 3]
        if indicator == 3 and "9" not in tags_seen(blob):
            return "no screen"
        for p in used:
            if p == 0xFF:
                continue
            if p not in LEGAL:
                return "pin"
        if len(set(p for p in used if p != 0xFF)) != len([p for p in used if p != 0xFF]):
            return "dup pin"
        if any(p not in (18, 19, 20, 21) for p in sliders):
            return "slider pin"
        if pages * (ngrid + nbtn + 2 * nenc) > SLOTS:
            return "slots"
        return None

    def _draw(self, row, col, text):
        grid = self.grids[self.sel]
        for i, ch in enumerate(text):
            if col + i < len(grid[row]):
                grid[row][col + i] = ch

    def _handle(self, line):
        t = line.split(" ")
        c = t[0]
        cfg = self._cfg()
        screens = known_screens(cfg["screens"])
        sizes = [screen_size(sc) for sc in screens]
        cols, rows = sizes[0] if sizes else (0, 0)
        if self.grids is None:
            self.grids = [[[" "] * c for _ in range(r)] for c, r in sizes]
        if c == "H":
            name = cfg["name"].replace(" ", "_")
            extra = ""
            if cfg["buzzer"]:
                extra += " sounds=1"
            if rows:
                extra += " boot=1"
            extra += f" nscr={len(sizes)}"
            if sizes:
                extra += " scr=" + ",".join(f"{c}x{r}" for c, r in sizes)
            self._reply(
                f"OK OPENDESK 2 id={self.id} name={name} fw={FW} keys={cfg['keys']} pages={cfg['pages']} "
                f"enc={len(cfg['encoders'])} sliders={cfg['sliders']} slot={SLOT} slots={SLOTS} role={cfg['role']} "
                f"cols={cols} rows={rows} screens=1,2,3,4,5 chip=atmega32u4{extra}")
        elif c == "R" and len(t) == 2:
            if not t[1].isdigit() or int(t[1]) >= SLOTS:
                return self._reply("ERR index")
            self._reply(f"S {int(t[1])} {self.slots[int(t[1])].hex().upper()}")
        elif c == "W" and len(t) == 3:
            if not t[1].isdigit() or int(t[1]) >= SLOTS:
                return self._reply("ERR index")
            if len(t[2]) != 2 * SLOT:
                return self._reply("ERR format")
            try:
                self.slots[int(t[1])] = bytes.fromhex(t[2])
            except ValueError:
                return self._reply("ERR hex")
            self._reply(f"OK {int(t[1])}")
        elif c == "Z":
            self._factory_slots()
            self._reply("OK")
        elif c == "PG":
            self._reply(f"P {self.page}")
        elif c == "PS" and len(t) == 2:
            if not t[1].isdigit() or int(t[1]) >= cfg["pages"]:
                return self._reply("ERR range")
            self.page = int(t[1])
            self._reply(f"P {self.page}")
        elif c == "CR" and len(t) == 3:
            off, n = int(t[1]), min(int(t[2]), 32)
            self._reply(f"C {off} {self._blob()[off:off + n].hex().upper()}")
        elif c == "CW" and len(t) == 3:
            try:
                data = bytes.fromhex(t[2])
            except ValueError:
                return self._reply("ERR hex")
            if int(t[1]) + len(data) > MAX_LEN:
                return self._reply("ERR range")
            self.stage[int(t[1]):int(t[1]) + len(data)] = data
            self._reply("OK")
        elif c == "CC" and len(t) == 3:
            n, crc = int(t[1]), int(t[2])
            if not 4 <= n <= MAX_LEN:
                return self._reply("ERR length")
            blob = bytes(self.stage[:n])
            if crc8(blob) != crc:
                return self._reply("ERR crc")
            why = self._validate(blob)
            if why:
                return self._reply("ERR " + why)
            self.desc = blob
            self.page = 0
            self.grids = None
            self.sel = 0
            self._reply("OK")
            self._reboot_at = time.time() + 0.3
        elif c == "CZ":
            self.desc = None
            self.page = 0
            self.grids = None
            self.sel = 0
            self._reply("OK")
            self._reboot_at = time.time() + 0.3
        elif c == "TS":
            if len(t) != 2 or not t[1].isdigit() or int(t[1]) >= len(sizes):
                return self._reply("ERR range")
            self.sel = int(t[1])
            self._reply("OK")
        elif c in ("TC", "TW", "TB", "TL"):
            if not sizes:
                return self._reply("ERR noscreen")
            cols, rows = sizes[self.sel]
            try:
                if c == "TC":
                    self.grids[self.sel] = [[" "] * cols for _ in range(rows)]
                elif c == "TW":
                    r, k = int(t[1]), int(t[2])
                    if r >= rows or k >= cols:
                        return self._reply("ERR range")
                    self._draw(r, k, " ".join(t[3:])[:40])
                elif c == "TB":
                    r, k, w, pct = int(t[1]), int(t[2]), int(t[3]), int(t[4])
                    if r >= rows or k >= cols:
                        return self._reply("ERR range")
                    w = min(w, cols - k)
                    filled = (w * min(pct, 100) + 50) // 100
                    self._draw(r, k, "#" * filled + "-" * (w - filled))
                else:
                    if not 0 <= int(t[1]) <= 255:
                        return self._reply("ERR format")
            except (ValueError, IndexError):
                return self._reply("ERR format")
            self._reply("OK")
        elif c == "TN":
            self._reply("OK" if len(t) >= 2 and t[1].isdigit() and int(t[1]) < cfg["pages"] else "ERR range")
        elif c == "BZ":
            if not cfg["buzzer"]:
                return self._reply("ERR nobuzzer")
            try:
                self.played.append(("tone", int(t[1]), int(t[2])))
            except (ValueError, IndexError):
                return self._reply("ERR format")
            self._reply("OK")
        elif c == "BS":
            if not cfg["buzzer"]:
                return self._reply("ERR nobuzzer")
            try:
                sid = int(t[1])
            except (ValueError, IndexError):
                return self._reply("ERR range")
            if not 0 <= sid <= 6:
                return self._reply("ERR range")
            if sid and not cfg["buzzer"][1] & 2:
                return self._reply("ERR sounds")
            self.played.append(("sound", sid))
            self._reply("OK")
        else:
            self._reply("ERR unknown")

    # ---- serial.Serial surface ----
    def write(self, data):
        if not self.is_open or time.time() < self._reboot_at:
            return len(data)
        self._buf += data
        while b"\n" in self._buf:
            raw, self._buf = self._buf.split(b"\n", 1)
            line = raw.decode(errors="replace").strip("\r")
            if len(line) >= 100:
                self._reply("ERR long")
            elif line:
                self._handle(line)
        return len(data)

    def flush(self):
        pass

    def readline(self):
        deadline = time.time() + self.timeout
        while time.time() < deadline:
            if self._reboot_at and time.time() < self._reboot_at + 0.4:
                time.sleep(0.01)
                continue
            if self._rx:
                return self._rx.popleft()
            time.sleep(0.005)
        return b""

    @property
    def in_waiting(self):
        return sum(len(x) for x in self._rx)

    def reset_input_buffer(self):
        self._rx.clear()

    timeout = 0.3

    def close(self):
        self.is_open = False
