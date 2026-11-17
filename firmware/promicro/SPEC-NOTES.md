# Notes on `docs/PROTOCOL-v2.md` from the Pro Micro firmware

Deviations, interpretations and open questions found while implementing the spec for the ATmega32U4
(28 KB flash, 2.5 KB RAM, 1 KB EEPROM). Nothing in the spec file was changed. Items 1-3 deserve a decision.

## Needs a decision

**1. Rust `Deck::read_descriptor` fails when the descriptor is 32, 64, 96, 128 or 160 bytes long.**
The spec says "read from 0 until a short reply". When the length is an exact multiple of 32, the last request
(`CR 96 32`) is answered with an empty chunk, `C 96 ` with nothing after it. `take_line` trims the line to `C 96`,
which no longer starts with the expected prefix `C 96 `, so the request times out with "no answer to 'CR'".
Roughly one descriptor in six would be unreadable. Proposed fix in `crates/opendesk-device/src/lib.rs`: stop as soon as
`blob.len() >= 4 + blob[3]` (the header says how long the blob is), and/or match the prefix without the trailing
space. The firmware sends `C <off> ` (spec literal) for an empty read. The test script already stops at `4 + blob[3]`.

**2. 64 keys cannot be stored on this chip.** The spec allows up to 64 keys, but `pages * (keys + 2*enc)` must
fit in `slots`, and the 1 KB EEPROM holds 34 actions of 24 bytes (the spec's own example: `slot=24 slots=34`). A
single page of more than 34 inputs is refused with `ERR slots`. The practical limit is therefore 34 inputs per
board (e.g. a 5x6 matrix on one page, or 17 inputs on two pages). If more is needed: slot size 16 (the spec
minimum) gives 51 slots, at the cost of text actions shrinking from 19 to 11 characters. The app's wizard should
count `keys + 2*enc` times pages against `slots` (it does: `Descriptor::check`) and the 8x8 matrix preset should
not be offered for this chip.

**3. `slots` is a constant 34, not "computed from the space left after the descriptor".** The firmware reserves the
full 192 bytes of descriptor space (EEPROM 16..207) and puts the actions at 208.., so a shorter or longer descriptor
never moves the action map. Reading the spec literally (slots start right after the stored descriptor) would make
every descriptor change, even a rename, scramble the stored actions. Hello therefore always reports `slots=34`.

## Interpretations (implemented, please confirm)

4. **Matrix scanning, diode 2.** "Drives rows, reads columns with pull ups (diode 1) or the reverse (diode 2)" is
   implemented as: diode 0 and 1 drive rows low one at a time and read columns with pull ups; diode 2 drives
   columns and reads rows with pull ups (current flows row to column through the diode). Key index is always
   `row * ncols + col`. The AVR has no pull downs, so "the reverse" cannot mean driving high.
5. **Encoder direction.** No `reverse` flag means: clockwise = A leads B (11 -> 01 -> 00 -> 10 -> 11 with pins
   read as A,B). Pins use the internal pull up (common switch to GND encoders). Detents: 4 counts, or 2 counts with
   the half step flag (rest positions 11 and 00).
6. **Encoder sampling** is a 1 kHz Timer0 compare interrupt (`OCR0A`/`TIMER0_COMPA_vect`), so slow screen writes and
   typed text cannot lose steps. Timer0 PWM on OC0A (pin 11, not on the board) must therefore stay unused; `tone()`
   uses Timer3, no conflict.
7. **`A` events: "at most 50 per second"** is applied to all sliders together (one event per 20 ms), not per slider.
   Dead band is 3 counts of 1023, with a light low pass filter; 0 and 1023 snap at the ends. After DTR rises
   every slider is sent once, plus `P <page>`.
8. **Roles and the screen.** The firmware draws `PAGE n/N` and the page name itself only when role bit 1 is set and
   the page indicator is 3 (screen). Role 2 never draws; role 3 (deck + display) draws like role 1. While the
   firmware owns the screen, `TW` and `TB` are acknowledged with `OK` and ignored until `TC`; a page change
   gives the screen back to the firmware. If the indicator is not 3, the host may always draw.
9. **`TL`** sets OLED contrast, the backlight of an I2C LCD (0 off, anything else on), and the brightness of a
   WS2812 indicator. A parallel LCD has no brightness control: `TL` returns `OK` and does nothing.
10. **`TB`** on an OLED draws an outlined pixel bar; on an LCD, filled cells use custom character 0 (a solid block)
    and empty cells are `-`.
11. **`TN`** names are kept in RAM only (8 x 12 bytes) and are empty after a reboot, as the spec says ("not
    stored"); the app should resend them after connecting. `TN` works with or without a screen.
12. **Unknown screen kinds** (6-9 and beyond, i.e. all TFTs and "custom"): the descriptor is accepted, the screen is
    ignored, and its pins are not claimed. A page indicator of 3 on such a screen is treated as 0 (none).
13. **I2C screens** always use pins 2 (SDA) and 3 (SCL), the fixed hardware I2C pins; the `sda`/`scl` params are
    ignored, and both pins are claimed, so a key on pin 2 or 3 together with an I2C screen is `ERR dup pin`.
14. **`CC` rules** beyond the spec's: at most 4 encoders and 4 sliders; at least 1 key; at most 18 direct keys or
    `rows + cols <= 18` for a matrix; encoders need pins A and B; sliders only on A0-A3; LCD 8-40 columns, 1-4
    rows; I2C address 0x08-0x77; LED indicator needs exactly one pin per page; a WS2812 strip is at most 16 pixels
    (interrupts are off while a frame is sent, about 30 us per pixel) and at least `pages`. Reasons are short:
    `length`, `crc`, `magic`, `version`, `truncated`, `pin`, `dup pin`, `keys`, `grid`, `matrix`, `encoder(s)`,
    `slider pin`, `sliders`, `pages`, `leds`, `strip`, `slots`, `addr`, `lcd size`, `no screen`, `name`. The app's
    `Descriptor::check` could mirror the strip limit (16) and the matrix pin limit.
15. **A `NONE` (0xFF) pin in a direct key list** is accepted and gives a key that never fires (Rust does not reject
    it either). In a matrix it is refused.
16. **A refused `CC` changes nothing**, and so does a power cut during a store: the descriptor length byte is set to
    0 while the blob is written and set again last, so a half written descriptor falls back to the built in
    default.
17. **`Z`** zeroes only the first 5 bytes (type, modifiers, code, text length) of every slot, not all 24, because
    clearing 816 bytes of EEPROM would take about 3 seconds and the host waits 1.5 s. Bytes 5..23 of a "none" slot
    can therefore hold stale text; `R` returns them as they are. Hosts must ignore them when the type is 0.
18. **Page change releases everything held.** Before the page switches, every key whose action is still pressed
    (key combo, media key) is released on the old page; its later physical release sends only `K <i> 0`. A page key
    changes the page on press.
19. **Event ordering:** for a key press the device sends `K <i> 1`, then runs the action; a page action then sends
    `P <n>`. The `P <n>` reply to `PG`/`PS` has the same form as the event, so a host must treat any `P` line as the
    current page.
20. **Lines:** the device accepts command lines up to 99 bytes (`ERR long` beyond that), not 600. The longest line the
    protocol needs is `CW 160 <64 hex>` (71 bytes) and `TW` with 40 characters (52). The device never sends a line
    longer than the hello (about 150 bytes).
21. **Output never blocks for long:** replies and events are written in chunks that fit the USB FIFO; if the host
    does not drain it for 20 ms the rest of the line is dropped and the firmware stops sending until the host
    reads again. Events are sent only while DTR is high; replies are always attempted. A host that stalls may
    therefore miss `K <i> 0`; the app should resynchronise its key state when it reconnects.
22. **`id`**: 8 hex digits made at first boot from analog input noise and timer jitter (the ATmega32U4 has no
    unique chip id). Two boards flashed and first started identically could in theory collide; the app may want
    to warn when it sees the same id twice.
23. **v1 upgrade:** EEPROM magic `0xD3` (v1 firmware) triggers a one time conversion of its 15 slots, so an upgraded
    deck keeps its map. Anything else unrecognised gets the factory map (keys 0-11 send F13..F24, the rest none).
24. **Hello name:** spaces in the name are sent as `_`; a real underscore therefore reads back as a space.
25. **`CR` offsets** beyond the end give an empty chunk (see item 1); `CR` with a length above 32 is clamped to 32.

## Not verified without hardware

Compiled and unit tested on a PC only (see below); never run on a board. Specifically unverified:

- USB: HID keyboard and consumer output, CDC replies and events, `Serial.dtr()` behaviour on Windows, macOS and
  Linux, the 20 ms output guard with a stalled host.
- Rebooting after `CC`/`CZ` through the watchdog plus `USBDevice.detach()`, relying on the Caterina bootloader
  starting the sketch after a watchdog reset (true for the SparkFun Pro Micro and Arduino Leonardo bootloaders).
- EEPROM timing (a full `Z` or a 192 byte `CC` is a few hundred milliseconds), first boot id generation, v1
  conversion.
- Real OLED and LCD init sequences (written from the datasheets and common drivers: SSD1306 charge pump,
  SH1106 column offset of 2, PCF8574 wiring P0 RS / P2 EN / P3 backlight / P4-P7 data), WS2812 timing (cycle
  counted by hand: 13 cycles high for a 1 bit, 6 for a 0 bit at 16 MHz), `tone()`, the 1 kHz encoder interrupt
  on real encoders, matrix scanning with real diodes, ADC smoothing on real potentiometers.

What was verified: it compiles cleanly (`-Wall`, no warnings from this code), flash and RAM are within budget
(21.7 KB / 28 KB, 1.0 KB / 2.5 KB static RAM); the descriptor parser (`config.h`) is compiled on a PC and checked
against the bytes the Rust crate produces and against about 45 good and bad descriptors
(`tests/host/run_host_tests.py`); the encoder decoder was simulated in Python (bounce, half step, lost samples);
the font table was rendered and inspected; `tests/test_protocol.py` runs green against a software model
(`--mock`). The serial test script itself has not yet talked to a real board.
