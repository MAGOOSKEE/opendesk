"""Descriptor encoding for the firmware tests. Byte compatible with crates/opendesk-device/src/descriptor.rs
(`GOLDEN` below is the output of the Rust `Descriptor::to_bytes`, checked by `python test_protocol.py --selftest`)."""

NONE = 0xFF
MAX_LEN = 192


def crc8(data: bytes) -> int:
    """CRC-8, polynomial 0x07, initial value 0 (descriptor::crc8 in Rust)."""
    crc = 0
    for b in data:
        crc ^= b
        for _ in range(8):
            crc = ((crc << 1) ^ 0x07) & 0xFF if crc & 0x80 else (crc << 1) & 0xFF
    return crc


def tlv(tag: int, value: bytes) -> bytes:
    return bytes([tag, len(value)]) + bytes(value)


def build(name="Test", role=1, grid=(1, 2), keys=("direct", [4, 5]), encoders=(), sliders=(),
          pages=1, indicator=("none",), screen=None, buzzer=None, extra=b"", screens=None) -> bytes:
    """keys: ("direct", [pins]) or ("matrix", diode, [row pins], [col pins]);
    encoders: (a, b, button, flags); sliders: (pin, flags);
    indicator: ("none",) / ("leds", [pins], active_low) / ("strip", pin, count) / ("screen",);
    screen: (kind, *params) raw bytes after the tag; screens: a list of such tuples, one tag 9 each (v2.2, instead
    of `screen`); buzzer: (pin, flags)."""
    body = tlv(1, name.encode()) + tlv(2, bytes([role])) + (tlv(3, bytes(grid)) if grid is not None else b"")
    if keys is None:
        pass
    elif keys[0] == "direct":
        body += tlv(4, bytes(keys[1]))
    else:
        _, diode, rows, cols = keys
        body += tlv(5, bytes([diode, len(rows), len(cols)] + list(rows) + list(cols)))
    for e in encoders:
        body += tlv(6, bytes(e))
    for s in sliders:
        body += tlv(7, bytes(s))
    if indicator[0] == "none":
        p = bytes([pages, 0])
    elif indicator[0] == "leds":
        fill = indicator[3] if len(indicator) > 3 else False
        p = bytes([pages, 1] + list(indicator[1]) + [(1 if indicator[2] else 0) | (2 if fill else 0)])
    elif indicator[0] == "strip":
        p = bytes([pages, 2, indicator[1], indicator[2]] + ([indicator[3]] if len(indicator) > 3 else []))
    else:
        p = bytes([pages, 3])
    body += tlv(8, p)
    for sc in ([screen] if screen is not None else []) + list(screens or []):
        body += tlv(9, bytes(sc))
    if buzzer is not None:
        body += tlv(10, bytes(buzzer))
    body += extra
    return b"OD" + bytes([1, len(body)]) + body


def parse(blob: bytes) -> dict:
    """Minimal decoder: counts the things the hello line reports."""
    assert blob[:2] == b"OD" and blob[2] == 1, "not a descriptor"
    body = blob[4:4 + blob[3]]
    out = {"name": "", "role": 1, "grid_keys": 0, "encoders": [], "sliders": 0, "pages": 1, "screen": None, "screens": [],
           "buzzer": None, "indicator": 0, "slider_pins": [], "led_pins": [], "strip": None, "grid": None,
           "key_pins": [], "has_keys": False}
    i = 0
    while i + 2 <= len(body):
        tag, n = body[i], body[i + 1]
        v = body[i + 2:i + 2 + n]
        i += 2 + n
        if tag == 1:
            out["name"] = v.decode()
        elif tag == 2:
            out["role"] = v[0]
        elif tag == 3:
            out["grid"] = (v[0], v[1])
        elif tag == 4:
            out["grid_keys"] = len(v)
            out["key_pins"] = list(v)
            out["has_keys"] = True
        elif tag == 5:
            out["grid_keys"] = v[1] * v[2]
            out["key_pins"] = list(v[3:])
            out["has_keys"] = True
        elif tag == 6:
            out["encoders"].append(tuple(v))
        elif tag == 7:
            out["sliders"] += 1
            out["slider_pins"].append(v[0])
        elif tag == 8:
            out["pages"] = v[0]
            out["indicator"] = v[1] if len(v) > 1 else 0
            if out["indicator"] == 1:
                out["led_pins"] = list(v[2:-1])
                out["fill"] = bool(v[-1] & 2)
            elif out["indicator"] == 2:
                out["strip"] = (v[2], v[3], v[4] if len(v) > 4 else 0)
                out["fill"] = bool(len(v) > 4 and v[4] & 2)
        elif tag == 9:
            out["screen"] = out["screen"] or tuple(v)
            out["screens"].append(tuple(v))
        elif tag == 10:
            out["buzzer"] = (v[0], v[1])
    out["keys"] = out["grid_keys"] + sum(1 for e in out["encoders"] if e[2] != NONE)
    return out


def screen_size(screen):
    """(cols, rows) of the screen tuple of a descriptor (kind, params...), (0, 0) for none or unknown kinds."""
    if not screen:
        return 0, 0
    kind = screen[0]
    if kind in (1, 3):
        return 16, 8
    if kind == 2:
        return 16, 4
    if kind == 4:
        return screen[2], screen[3]
    if kind == 5:
        return screen[1], screen[2]
    return 0, 0


def known_screens(screens):
    """The screens the firmware drives (v2.2): kinds 1-5 in descriptor order, at most 2; others are not counted."""
    out = [sc for sc in screens if sc and 1 <= sc[0] <= 5]
    return out[:2]



FACTORY = build(name="OpenDesk", grid=(3, 5), keys=("direct", [2, 3, 4, 5, 6, 7, 8, 9, 10, 16, 14, 15, 18, 19, 20]))

# Output of Descriptor::to_bytes in Rust for the same descriptors (see crates/opendesk-device).
GOLDEN = {
    "factory": ("4F44012601084F70656E4465736B02010103020305040F02030405060708090A100E0F12131408020100", FACTORY),
    "matrix": (
        "4F44012001064D6174726978020101030202030508020203040506070808050201090A00",
        build(name="Matrix", grid=(2, 3), keys=("matrix", 2, [4, 5], [6, 7, 8]), pages=2,
              indicator=("leds", [9, 10], False)),
    ),
    "oled": (
        "4F4401320109576865656C2050616402010103020102040204050604060708000702120007021301080203030904023C02030A020901",
        build(name="Wheel Pad", grid=(1, 2), keys=("direct", [4, 5]), encoders=[(6, 7, 8, 0)],
              sliders=[(18, 0), (19, 1)], pages=3, indicator=("screen",), screen=(2, 0x3C, 2, 3), buzzer=(9, 1)),
    ),
    "lcdpar_strip": (
        "4F4401260108 4C6364204465636B020101030201020402040508040202060409090510020708090A0E0F".replace(" ", ""),
        build(name="Lcd Deck", grid=(1, 2), keys=("direct", [4, 5]), pages=2, indicator=("strip", 6, 4),
              screen=(5, 16, 2, 7, 8, 9, 10, 14, 15)),
    ),
    # v2.1 (flags: LED fill is bit 1 of the LED flags byte, strip fill is an optional trailing flags byte, buzzer bit 1 = UI sounds).
    "fill_leds": (
        "4F440122010946696C6C204C656473020101030201020402040508060301060708030A020902",
        build(name="Fill Leds", grid=(1, 2), keys=("direct", [4, 5]), pages=3,
              indicator=("leds", [6, 7, 8], True, True), buzzer=(9, 2)),
    ),
    "fill_strip": (
        "4F44011E010A46696C6C205374726970020101030201020402040508050402060802",
        build(name="Fill Strip", grid=(1, 2), keys=("direct", [4, 5]), pages=4, indicator=("strip", 6, 8, 2)),
    ),
    "strip_plain": (
        "4F44011D010A46696C6C2053747269700201010302010204020405080404020608",
        build(name="Fill Strip", grid=(1, 2), keys=("direct", [4, 5]), pages=4, indicator=("strip", 6, 8)),
    ),
    "media": (
        "4F44013001094D65646961205269670201020302000004000604040506000604070809000802010009060427140402030A021503",
        build(name="Media Rig", role=2, grid=(0, 0), keys=("direct", []), encoders=[(4, 5, 6, 0), (7, 8, 9, 0)],
              pages=1, indicator=("none",), screen=(4, 0x27, 20, 4, 2, 3), buzzer=(21, 3)),
    ),
}
