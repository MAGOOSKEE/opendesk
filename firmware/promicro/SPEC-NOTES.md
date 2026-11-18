# Notes on `docs/PROTOCOL-v2.md` from the Pro Micro firmware

(Items 1-25: protocol v2.0. Items 26-41: the v2.1 additions. Items 42-49: v2.2, more than one screen.)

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
14. **`CC` rules** beyond the spec's: at most 4 encoders and 4 sliders; at least 1 key (v2.1: none is allowed on a role 2 device with an encoder, see 32); at most 18 direct keys or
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

## v2.1 additions (firmware `promicro-2.1.0`)

Implemented from the "v2.1 additions" section of the spec (commit 604ec9e). Flash with these: **24,236 of 28,672
bytes (84 %)**, static RAM **1,016 of 2,560 bytes (39 %)**, 1,544 bytes left for the stack. That is +2,526 B flash and
+22 B RAM over v2.0 (21,710 B / 994 B); it all fits, nothing was dropped. If flash ever gets tight, the things to drop
first, cheapest first: the 32x32 logo (128 B; a 32 pixel screen would show no logo), the quiet PWM notes (about 250 B;
the confirm sound would always be the 20 ms fallback), the warning sign bitmap (32 B).

**Decision for you: the shared logo is copied into the sketch folder.** `arduino-cli` copies only the sketch folder to
its build directory, so `#include "../common/opendesk_logo.h"` does not compile (tried: "No such file"). The firmware
therefore has its own copy, `firmware/promicro/opendesk_logo.h`, and `tests/host/run_host_tests.py` fails when it
differs from `firmware/common/opendesk_logo.h`, so CI catches a drift. After regenerating the logo:
`cp firmware/common/opendesk_logo.h firmware/promicro/`. No change to `.github/workflows/build.yml` was needed (its
firmware job already runs the host tests and compiles the folder).

### Interpretations (implemented, please confirm)

26. **`BS` replies.** `ERR nobuzzer` without a buzzer, `ERR range` for an id above 6 or a non number, `ERR sounds` when
    the buzzer flag bit 1 is off. `BS 0` (stop) is accepted whenever a buzzer exists, even with UI sounds off, and also
    stops a `BZ` tone. A new sound or tone replaces the one playing.
27. **Hello tokens.** `sounds=1` whenever a buzzer is configured (even when bit 1 is off: the app has its own copy of
    the flags and `BS` would answer `ERR sounds`). `boot=1` whenever a screen this firmware can drive is configured
    (TFT kinds are ignored, so no `boot=1` for them).
28. **Which flag plays what.** Bit 0 plays `click` on every page change made on the device (by a page key, or by `PS`),
    with or without bit 1. The `boot` sound needs bit 1 and a screen (the spec: "plays with the logo"); a device without
    a screen does nothing at boot, as the spec says.
29. **Quiet notes.** Hardware PWM at about 10 % duty, prescaler 8, only on pins 9 and 10 (Timer1, channels A and B) and
    pin 5 (Timer3). Every other pin plays the 20 ms fallback (pin 6 and 13 have Timer4 PWM but are not supported).
    Plain notes use `tone()` at 50 % duty. A reduced duty only makes a passive piezo or speaker quieter; an active buzzer
    (built in oscillator) is just on or off. `tone()` uses Timer3 as well, so pin 5 is fine: the sequencer reconfigures
    the timer for every note.
30. **Sequencer timing.** The main loop moves to the next note when `millis()` says the note is over, so a note is
    1 ms accurate when the loop is fast, and longer by the length of whatever the loop was busy with (a full OLED
    redraw is about 25 ms, see below). `click` (6 ms) and `tick` (4 ms) are the notes this affects. Nothing waits: serial,
    keys, encoders and sliders keep running while a sound plays (shown on a fake clock in `tests/host`).
31. **Fill mode.** LED flags bit 1 and the optional strip flags byte bit 1; other bits are ignored. A strip without
    the byte, or with the byte 0, is single mode. A second `pages` tag in one descriptor replaces the first
    completely, including its fill flag.
32. **Zero key media display.** `CC` accepts grid `0,0` with no keys tag or an empty one only when the role is exactly
    2 and at least one encoder exists; otherwise `ERR keys` (role 1, role 3, or no encoder). A grid that is not `0,0`
    but has no keys is `ERR grid`; grid `0,0` with keys is `ERR grid`. An encoder without a button on such a device is
    accepted (zero keys, only the turn slots). Matrix with no rows or columns is still `ERR matrix`. Slot indexing is as
    before: input `K + 2e` is encoder `e` clockwise, with `K` counting only the push buttons.
33. **Boot logo timing.** The logo goes up when the screen has been initialised (after about 0.1 s of LCD init) and stays
    for 2 s, then the message or the normal content takes over. A host that draws earlier cuts it short: the first
    `TC`, `TW` or `TB` that arrives while the logo or the message is up clears the screen and lets the host draw, because
    otherwise a host that connects in the first two seconds would lose its first frame. Open question: if you would
    rather hold the logo for the full 2 s, the host's drawing during that time has to be queued, which costs RAM.
34. **Message rules.** "Host present" is `Serial.dtr()`. After the logo: DTR high, or a host seen since power up, goes
    straight to normal content; otherwise the message appears. Role bit 2 (so also role 3, deck plus display) shows the
    message again when DTR has been low for more than 3 s, measured from the last loop in which DTR was high, and removes
    it when DTR returns. Role 1 only at power up: a deck that never sees a host shows the message until one comes. Normal
    content on leaving the message is: the page indicator for a role 1 deck with the screen indicator, otherwise a
    cleared screen. A role 2 host must therefore redraw everything after DTR returns (a fresh connection normally does).
    USB suspend or a hung app that keeps the port open leaves DTR high, so the firmware cannot notice it.
35. **While the logo or message is up**, page changes still update LEDs, strip and sounds; the screen's `PAGE n/N` is
    drawn when normal content returns.
36. **Logo size and text.** 64x64 bitmap centred on 128x64 OLEDs (SSD1306, SH1106), 32x32 centred on the 128x32 one. There
    is no room for the word `OpenDesk` under it on either (64 of 64 pixels, 32 of 32), so no text is drawn there. Character
    LCDs: `OpenDesk` centred on row 0 and the firmware name (`promicro-2.1.0`) centred on row 1.
37. **"App not found" layouts.** 20x4: the four lines of the spec, centred. 16x2: the first two lines. 1 row: `App not
    found` only. 3 rows: first two lines. **16 columns cannot hold `Start OpenDesk on` (17 characters)**, so screens with
    fewer than 17 columns (16x4 LCDs and every OLED, whose grid is 16 wide) use `Start OpenDesk` / `on your computer`.
    128x64: the 16x16 sign centred on top, four lines below. 128x32: the sign top left, `OpenDesk` and `App not found`
    beside it, the other two lines below. The sign is my own 16x16 bitmap (`WARN_SIGN` in `splash.h`).
38. **Drawing time** (computed, not measured): the 64x64 logo is 512 data bytes plus cursor commands, about 15 ms on I2C at
    400 kHz; clearing a 128x64 OLED about 25 ms; an I2C character LCD clear 2 ms plus text. Key scanning pauses for that
    long once (the 1 kHz encoder interrupt keeps running). Page redraws on an OLED are unchanged from v2.0.
39. **20x4 (WH2004A).** Row start addresses come from `lcdRowAddr(cols, row)` in `config.h`: `0x00, 0x40, cols, 0x40+cols`,
    which is `0x00, 0x40, 0x14, 0x54` for 20 columns and `0x10, 0x50` for rows 2 and 3 of a 16x4. Row 2 and 3 on a 16x2 are
    not addressable (the commands refuse them with `ERR range`, as before). Function set `0x28` already selects the
    2 line (multiplexed) mode that 4 line modules use. Behaviour on a real module is unverified.
40. **Names.** A name written with `CC` is stored with the descriptor and reported by `H` (`name=`, spaces as
    underscores) and by `CR`. A rename needs the usual `CC` reboot. No change to the format.
41. **Firmware version** is now `promicro-2.1.0` (hello `fw=` and the second line of an LCD logo).

### Proposals for the spec (not edited)

- Say that `BS 0` stops any sound and is accepted without UI sounds, and name the errors (`nobuzzer`, `sounds`, `range`).
- Say whether host drawing may cut the boot logo short (the firmware does, see 33).
- Say which role bits repeat the message (the firmware uses bit 2).
- The 16 column grid of the OLEDs cannot show the 17 character `Start OpenDesk on`; allow the two line variant (37).
- A 64 pixel OLED has no room for text under a 64x64 logo; the spec's "when there is room" may as well say "never on OLED".

## v2.2 additions: more than one screen (firmware `promicro-2.2.0`)

Flash **25,436 of 28,672 bytes (88 %)**, static RAM **1,030 of 2,560 bytes (40 %)**: +1,200 B flash and +14 B RAM over
v2.1 (24,236 / 1,016), 3,236 B of flash left. Compiles with `-Wall` without warnings from this code.

How: `Cfg` now holds `Scr scr[2]` (kind, address, size, parallel pins and the little state each screen keeps: answered
at boot, backlight, logo/message/normal mode) instead of one set of fields; the drivers in `display.h` and `splash.h`
take a `Scr &`, so there is one copy of the code and no swapping. `TS` only sets which entry TC/TW/TB/TL use.

### Validation rules the firmware enforces (mirror these in `descriptor.rs`)

1. **Count.** At most **2** screens. Only kinds the firmware can drive count (1 SSD1306 128x64, 2 SSD1306 128x32,
   3 SH1106, 4 HD44780 I2C, 5 HD44780 parallel). Kinds 6-9 (TFTs, custom) are skipped and **not counted**, as the spec
   says, so a TFT before an OLED leaves the OLED as screen 0. A third drivable screen is **ignored, not refused** (the
   spec: "has no room for another... ignores that tag"); `nscr=2` in the hello then tells the app. A third tag is still
   checked like any other first, so a malformed one is an error. The wizard should refuse more than 2 for this chip.
2. **I2C addresses.** All I2C screens (kinds 1-4) share the one bus on pins 2 (SDA) and 3 (SCL), so two of them on the
   same address are `ERR dup addr`, whatever their kinds (an OLED and an LCD backpack at 0x3C clash too). Address range
   0x08-0x77 as before (`ERR addr`).
3. **Pins.** Pins 2 and 3 are claimed **once** when there is at least one I2C screen (so two I2C screens do not clash
   with each other); keys, encoders, LEDs and so on on 2 or 3 are `ERR dup pin`. A parallel LCD claims its six pins
   (rs, en, d4..d7); each must be a legal pin (`ERR pin`), not `0xFF` (`ERR lcd pin`) and not used by anything else,
   including the other screen's pins and pins 2 and 3 when an I2C screen is present (`ERR dup pin`). Two parallel LCDs
   are therefore possible when 12 pins are free.
4. **Per screen**, unchanged: LCD 8-40 columns and 1-4 rows (`ERR lcd size`), short parameter lists (`ERR screen`).
5. **Page indicator 3 (screen)** is screen 0 only. It is `ERR no screen` when the descriptor has no screen tag at all
   and falls back to "none" when there is a tag but nothing drivable.
6. The `sda`/`scl` parameters are still ignored (fixed pins).

### Interpretations (implemented, please confirm)

42. **Hello.** `nscr=<n>` is sent always (`nscr=0` without a screen); `scr=COLSxROWS,...` only when n >= 1. `cols` and
    `rows` are screen 0's (0 and 0 without one). `boot=1` as before whenever there is a screen. A one screen descriptor
    behaves as before, with these two extra tokens at the end of the hello line.
43. **`TS <n>`**: `OK` and the selection is kept until the next `TS`; `ERR range` for a missing screen, a non number, no
    argument or extra arguments. With no screen at all even `TS 0` is `ERR range` (there is no screen 0). The selection
    is a RAM variable: 0 after power up and after `CC`/`CZ` (they reboot). `TN`, `BZ`, `BS`, `PS` do not use it.
44. **Per screen rules.** `TW`/`TB` range checks use the selected screen's grid. `TC` clears the selected screen only.
    `TL` sets the selected screen's contrast or backlight; the LED strip brightness follows `TL` only while screen 0 is
    selected (the strip belongs to screen 0).
45. **Role 1 ownership.** "The firmware owns the screen until the host sends TC" now concerns screen 0, the only screen
    that can show the page indicator. `TC`/`TW`/`TB` on screen 1 never change that, and on screen 1 (nothing of the
    firmware's own is drawn there) they always draw. A page change with screen 1 selected still redraws the indicator
    on screen 0 and leaves screen 1 alone.
46. **Logo and message per screen.** Each screen has its own mode. Both logos go up at power up, both leave after the same
    2 s (one timer), both show the message and both drop it when DTR is high; the role bit 2 rule (message again after
    3 s without DTR) applies to each. A host that draws on one screen (`TC`/`TW`/`TB` with that screen selected) cuts only
    that screen's logo or message short; the other keeps its own until its time is up or DTR goes high.
47. **Screens that do not answer.** A screen that does not acknowledge at boot is dark for the session (its drawing
    calls do nothing) but still counts: the hello, `TS` and the range checks follow the descriptor, not what answered.
48. **I2C speed.** OLEDs run at 400 kHz and the PCF8574 backpack at 100 kHz; the speed is set before every screen
    operation, so an OLED and an LCD can share the bus. Each operation on the slower device takes as long as before.
49. **Draw cost** (computed, not measured): two screens double the boot drawing (about 40 ms for an OLED logo plus an LCD
    clear and text) and a page change redraws screen 0 only. Key scanning pauses for that time, as in v2.1.

### What was added to the tests

`tests/host/firmware_driver.cpp` compiles the **whole sketch** (`promicro.ino`) for the PC against simulated hardware (a
serial port with DTR, EEPROM kept in a file across the sketch's own reboots, pins, a fake clock, OLEDs and HD44780
backpacks on I2C addresses) and `run_host_tests.py` drives it: hello tokens, `TS`, drawing isolation between two screens,
logo and message on every screen, the role 1 and role 2 message rules, the page indicator on screen 0 only, a one screen
descriptor, and (for the first time through the real sketch) LED fill, the strip flag, the boot sound, `BS` and a keyless
media display's key events. Two guards were needed in the sketch for this: `#ifdef __AVR__` around the early watchdog
function and around the WS2812 assembly. The PC build was compiled with MSVC only (no g++ on this machine).

### Proposals for the spec (not edited)

- Say that a firmware may ignore a screen beyond its limit (as written) but that the wizard should not offer it.
- Say that `TS` on a device without screens is `ERR`, and that the choice is per power up.
- Say whether a host's first drawing on one screen may end the boot logo of the others (the firmware: it does not).

## Not verified without hardware

Compiled and unit tested on a PC only (see below); never run on a board. Specifically unverified:

- USB: HID keyboard and consumer output, CDC replies and events, `Serial.dtr()` behaviour on Windows, macOS and
  Linux, the 20 ms output guard with a stalled host.
- Rebooting after `CC`/`CZ` through the watchdog plus `USBDevice.detach()`, relying on the Caterina bootloader
  starting the sketch after a watchdog reset (true for the SparkFun Pro Micro and Arduino Leonardo bootloaders).
- EEPROM timing (a full `Z` or a 192 byte `CC` is a few hundred milliseconds), first boot id generation, v1
  conversion.
- v2.2: two I2C devices on one bus on real hardware (pull ups, address jumpers, an OLED and a PCF8574 backpack sharing
  the bus at different speeds), and the time two screens take at boot.
- v2.1: the whole screen side (boot logo and message on real OLEDs and LCDs, 20x4 row addresses on a real WH2004A, the
  cost of a redraw), the buzzer (tone() and the Timer1/Timer3 PWM on a real piezo, how quiet the confirm note is, the
  length of the 4 and 6 ms notes under load), WS2812 fill mode on a strip, and a zero key media display with real
  encoders. The DTR based "host present" rules were not tried with a real host (Windows, macOS, Linux differ in when DTR
  drops).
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

v2.1 on the PC (`tests/host/run_host_tests.py`, 149 checks): the descriptors Rust writes for fill, strip flags, buzzer
flags and a zero key media display; the sound table against the spec table; the real `sounds.h` sequencer on a fake
clock (every sound's timeline, PWM channel, frequency and duty, `BS 0`, re triggering, clamps); the real `display.h` and
`splash.h` against a simulated HD44780 (parallel and PCF8574 backpack; 16x2, 20x4, 16x4: row addresses, text, bars,
clipping, logo and "App not found" screens) and a simulated SSD1306 / SH1106 (the logo and the message pixel for pixel).
The simulators encode the datasheet addresses (0x14 / 0x54 for a 20x4) separately from the firmware; a deliberate
bug in the row address or the bitmap orientation makes 13 of the checks fail.
