"""A software model of the v2 firmware's serial protocol, used to test the test script itself
(`python test_protocol.py --mock`) when no board is attached. It is NOT the firmware: it only mirrors what
docs/PROTOCOL-v2.md and firmware/pico say, so a green run against it proves the script, not the board."""

import threading
import time
from collections import deque

from descriptor import FACTORY, MAX_LEN, crc8, parse

SLOT = 32
SLOTS = 256
LEGAL = set(range(0, 23)) | {26, 27, 28}
ANALOG = (26, 27, 28)
SCREENS = "1,2,3,4,5,6,7,8"
FW = "pico-2.2.0"
MAX_SCREENS = 4


def i2c_bus(sda, scl):
    if sda == 0xFF and scl == 0xFF:
        sda, scl = 4, 5
    if scl != sda + 1 or sda not in LEGAL or scl not in LEGAL:
        return None
    return {0: 0, 2: 1}.get(sda & 3)


class FakeSerial:
    """Quacks like the parts of serial.Serial that the tests use."""

    def __init__(self):
        self.desc = None  # None = built in default
        self.slots = [bytes(SLOT) for _ in range(SLOTS)]
        self.id = "5E1F00A7"
        self.stage = bytearray(MAX_LEN)
        self.page = 0
        self.sel = 0          # TS
        self.cells = {}       # (screen, row, col) -> character: what the model has drawn (tests inspect it)
        self._rx = deque()
        self._buf = b""
        self.is_open = True
        self._reboot_at = 0.0
        self._lock = threading.Lock()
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

    @staticmethod
    def _grid(screen):
        """(cols, rows) of the character grid for a descriptor screen tuple, (0, 0) for none."""
        if not screen:
            return 0, 0
        k, p = screen[0], screen[1:]
        if k in (1, 3):
            return 16, 8
        if k == 2:
            return 16, 4
        if k == 4:
            return p[1], p[2]
        if k == 5:
            return p[0], p[1]
        if k in (6, 7, 8):
            w, h, rot = p[0] | p[1] << 8, p[2] | p[3] << 8, p[8] & 3
            if rot & 1:
                w, h = h, w
            return min(w // 8, 60), min(h // 8, 60)
        return 0, 0

    def _screens(self, cfg):
        """The screens the firmware drives: tags 9 of kinds it knows (1-8), at most MAX_SCREENS, in order."""
        return [sc for sc in cfg["screens"] if sc and 1 <= sc[0] <= 8][:MAX_SCREENS]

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
        pages, leds, sliders, nkeys, nenc, role, ngrid = 1, None, [], 0, 0, 1, 0
        screens_raw = []
        while i + 2 <= len(body):
            tag, n = body[i], body[i + 1]
            if i + 2 + n > len(body):
                return "truncated"
            v = body[i + 2:i + 2 + n]
            i += 2 + n
            if tag == 2 and n >= 1:
                role = v[0]
            elif tag == 4:
                used += list(v)
                nkeys += len(v)
                ngrid += len(v)
            elif tag == 5:
                used += list(v[3:])
                nkeys += v[1] * v[2]
                ngrid += v[1] * v[2]
            elif tag == 6:
                used += [p for p in v[:3] if p != 0xFF]
                nenc += 1
                nkeys += 1 if v[2] != 0xFF else 0
            elif tag == 7:
                used += [v[0]]
                sliders.append(v[0])
            elif tag == 10 and len(v) >= 2:
                used.append(v[0])
            elif tag == 9 and len(v) >= 1:
                screens_raw.append(tuple(v))
            elif tag == 8:
                pages = v[0]
                if not 1 <= pages <= 8:
                    return "pages"
                if v[1] == 1:
                    leds = list(v[2:-1])
                    used += leds
                    if len(leds) != pages:
                        return "leds"
                elif v[1] == 2:
                    if len(v) < 4 or not pages <= v[3] <= 64:
                        return "strip"
                    used.append(v[2])
        # v2.2: screens. Kinds the firmware does not know are not counted; a fifth screen is ignored.
        buses, spi = {}, False
        for v in [x for x in screens_raw if 1 <= x[0] <= 8][:MAX_SCREENS]:
            if v[0] in (1, 2, 3):
                sda, scl, addr = v[2], v[3], v[1]
            elif v[0] == 4:
                sda, scl, addr = v[4], v[5], v[1]
            else:
                sda = None
            if sda is not None:
                if sda == 0xFF and scl == 0xFF:
                    sda, scl = 4, 5
                bus = i2c_bus(sda, scl)
                if bus is None:
                    return "i2c pins"
                if bus in buses:
                    if buses[bus][0] != (sda, scl):
                        return "i2c bus"
                    if addr in buses[bus][1]:
                        return "i2c addr"
                    buses[bus][1].append(addr)
                else:
                    buses[bus] = ((sda, scl), [addr])
                    used += [sda, scl]
            elif v[0] == 5:
                used += list(v[3:9])
            elif v[0] in (6, 7, 8) and len(v) >= 10:
                if not spi:
                    used += [18, 19]
                    spi = True
                used += list(v[5:9])
        # v2.1: no grid keys is for a media display (role exactly 2) with an encoder, nothing else
        if ngrid == 0 and not sliders and (role != 2 or nenc < 1):
            return "keys"
        if nkeys > 64:
            return "keys"
        for p in used:
            if p == 0xFF:
                continue
            if p not in LEGAL:
                return "pin"
        if len(set(p for p in used if p != 0xFF)) != len([p for p in used if p != 0xFF]):
            return "dup pin"
        if any(p not in ANALOG for p in sliders):
            return "slider pin"
        if pages * (nkeys + 2 * nenc) > SLOTS:
            return "slots"
        return None

    def _handle(self, line):
        t = line.split(" ")
        c = t[0]
        cfg = self._cfg()
        ipp = cfg["keys"] + 2 * len(cfg["encoders"])
        if c == "H":
            name = cfg["name"].replace(" ", "_")
            scr = [self._grid(sc) for sc in self._screens(cfg)]
            cols, rows = scr[0] if scr else (0, 0)
            self._reply(
                f"OK OPENDESK 2 id={self.id} name={name} fw={FW} keys={cfg['keys']} pages={cfg['pages']} "
                f"enc={len(cfg['encoders'])} sliders={cfg['sliders']} slot={SLOT} slots={SLOTS} role={cfg['role']} "
                f"cols={cols} rows={rows} screens={SCREENS} chip=rp2040"
                + (" sounds=1" if cfg["buzzer"] else "") + (" boot=1" if scr else "")
                + f" nscr={len(scr)}" + (" scr=" + ",".join(f"{c_}x{r_}" for c_, r_ in scr) if scr else ""))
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
            self.sel = 0
            self.cells = {}
            self._reply("OK")
            self._reboot_at = time.time() + 0.3
        elif c == "CZ":
            self.desc = None
            self.page = 0
            self.sel = 0
            self.cells = {}
            self._reply("OK")
            self._reboot_at = time.time() + 0.3
        elif c == "TS":
            scr = self._screens(cfg)
            if not scr:
                return self._reply("ERR noscreen")
            if len(t) != 2 or not t[1].isdigit():
                return self._reply("ERR format")
            if int(t[1]) >= len(scr):
                return self._reply("ERR range")
            self.sel = int(t[1])
            self._reply("OK")
        elif c in ("TC", "TW", "TB", "TL"):
            scr = self._screens(cfg)
            if not scr:
                return self._reply("ERR noscreen")
            cols, rows = self._grid(scr[self.sel])
            if c == "TC":
                self.cells = {k: v for k, v in self.cells.items() if k[0] != self.sel}
                return self._reply("OK")
            nums = [x for x in t[1:3 if c == "TW" else 5 if c == "TB" else 2]]
            need = {"TW": 2, "TB": 4, "TL": 1}[c]
            if len(nums) < need or not all(x.isdigit() for x in nums):
                return self._reply("ERR format")
            if c in ("TW", "TB") and (int(nums[0]) >= rows or int(nums[1]) >= cols):
                return self._reply("ERR range")
            if c == "TW":
                for i, ch in enumerate(" ".join(t[3:])[:40]):
                    if int(nums[1]) + i < cols:
                        self.cells[(self.sel, int(nums[0]), int(nums[1]) + i)] = ch
            self._reply("OK")
        elif c == "TN":
            self._reply("OK" if len(t) >= 2 and t[1].isdigit() and int(t[1]) < cfg["pages"] else "ERR range")
        elif c == "BZ":
            if not cfg["buzzer"]:
                return self._reply("ERR nobuzzer")
            ok = len(t) == 3 and t[1].isdigit() and t[2].isdigit()
            self._reply("OK" if ok else "ERR format")
        elif c == "BS":
            if not cfg["buzzer"]:
                return self._reply("ERR nobuzzer")
            if not cfg["buzzer"][1] & 2:
                return self._reply("ERR sounds")
            if len(t) != 2 or not t[1].isdigit():
                return self._reply("ERR format")
            self._reply("OK" if int(t[1]) <= 6 else "ERR range")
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
            if len(line) >= 640:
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
