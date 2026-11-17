# OpenDesk device protocol (v1)

OpenDesk devices are ordinary USB HID keyboards. The computer needs no driver, and the keys work with
no software running. A USB CDC serial port (115200 baud, DTR high) is used only to read and write the
key map and to report key presses. One command per line, newline terminated.

| Command | Reply | Meaning |
|---|---|---|
| `H` | `OK DECK <protocol> <keys>` | Hello. The app refuses a protocol it does not know. |
| `R <i>` | `S <i> <64 hex>` | Read slot `i` (0-based). |
| `W <i> <64 hex>` | `OK <i>` | Write slot `i` to EEPROM. |
| `Z` | `OK` | Restore the factory map. |
| (unsolicited) | `K <i> 1` / `K <i> 0` | Key `i` pressed / released, only while the port is open. |

Errors reply `ERR <reason>`.

## Slot (32 bytes)

| Byte | Meaning |
|---|---|
| 0 | type: 0 none, 1 key combo, 2 media key, 3 type text, 4 PC action |
| 1 | modifiers: bit0 Ctrl, bit1 Shift, bit2 Alt, bit3 Win |
| 2-3 | code, little endian: HID keyboard usage (type 1) or consumer usage (type 2) |
| 4 | text length (type 3) |
| 5-31 | text, ASCII (type 3) |

Type 4 makes the deck send nothing over HID. The desktop app sees the `K` event and runs the action
(open a program, control OBS, ...). What a PC action does is stored on the computer, not on the deck.

## Adding a device

Implement the commands above and any board works: Pro Micro today, Pico next. Planned extensions for
mixers and screens (rotary encoders, a buzzer, LCD content) will be new commands behind a higher
protocol number, so a v1 app keeps working with v1 devices.
