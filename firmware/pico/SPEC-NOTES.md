# Notes on `docs/PROTOCOL-v2.md` from the Pico firmware

Deviations, interpretations and open questions found while implementing the spec for the RP2040 (Arduino-Pico 6.3.2,
Adafruit TinyUSB). Nothing in the spec file was changed. The Pro Micro notes (`firmware/promicro/SPEC-NOTES.md`)
apply here too where they are not repeated; items 1-3 deserve a decision.

## Needs a decision

**1. The core's EEPROM emulation cannot hold 256 actions of 32 bytes.** `EEPROM.begin()` is capped at 4096 bytes (one
flash sector); 208 bytes of header and descriptor plus 256 x 32 = 8192 bytes of actions do not fit (4096 would hold
121 actions). The task asked for at least 256, so: the header and the 192 byte descriptor area use the core's
EEPROM emulation as asked, and the **actions live in two more flash sectors (8 KB) directly below the EEPROM
sector**, handled by the firmware itself (RAM image, `flash_range_erase`/`flash_range_program`, same interrupt and
second core handling as the core's own `commit()`). `slots` is the constant 256 (like the Pro Micro's constant 34), the
descriptor area is reserved at the full 192 bytes, so a descriptor change never moves the actions. Consequence for
the sketch: the last 12 KB of flash (below the core's 4 KB EEPROM sector) belong to the firmware's data. That is
free space on a 2 MB Pico with a 112 KB sketch. If somebody builds with a filesystem size selected in the Arduino
menu, the action area moves to the start of that filesystem region instead (so it never overlaps a LittleFS image,
but also never overlaps the sketch) and the stored actions are lost once when the option is changed.

**2. `W <i> <hex>` is acknowledged before it is in flash.** The spec says "Stored immediately". Erasing and
programming a flash sector takes about 60 ms with interrupts off and the other core parked, and the app writes slots
back to back, so each `W` updates the RAM image, answers `OK` and marks the sector dirty. The sector is written
300 ms after the last change (`ACT_FLUSH_IDLE_MS`), before any reboot (`CC`, `CZ`), and `Z` writes before it answers.
Unplugging the board within 300 ms of the last `W` loses that write. While a sector is written (about 60 ms, at most
twice in a row), scanning, USB and serial are paused, and encoder steps in that window are lost; it only happens when
the host has just finished configuring. If this is not acceptable for the app, the alternative is a flash write per
`W` (`#define ACT_FLUSH_IDLE_MS 0` flushes at the next loop pass, still after the reply) at the cost of that pause
for every single action.

**3. Rust `Deck::read_descriptor` fails for descriptors of 32, 64, 96, 128 or 160 bytes** (same as Pro Micro note 1):
the empty last chunk `C 96 ` is trimmed to `C 96` and no longer matches the prefix. Fix: stop at `4 + blob[3]` bytes.
This firmware sends `C <off> ` (spec literal) for a read at or past the end.

## What the app side (`descriptor.rs`) could mirror for `Chip::Pico`

The firmware answers `ERR <why>` to `CC` in these cases that `Descriptor::check` does not catch today:

| Reason | Rule |
|---|---|
| `i2c pins` | a screen's `sda`/`scl` must be a hardware I2C pair on legal pins: SCL = SDA + 1 and SDA one of GP0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 26 (GP22/GP23 does not work: GP23 is not usable). Both left at 0xFF mean GP4/GP5 |
| `dup pin` | TFT screens also use **GP18 (SCK) and GP19 (MOSI)** (fixed SPI0 pins; the descriptor has no SPI pin params), so those two count as claimed |
| `tft pin` | a TFT needs `cs` and `dc` (rst and backlight may be 0xFF) |
| `tft size` | TFT width and height between 64 and 480 |
| `strip` | at most 64 pixels (the Pro Micro: 16) |
| `keys` | matrix with `rows + cols > 26` or more than 64 keys |
| `slots` | `pages * (keys + 2*encoders) > 256` (`slots_available` should be `Some(256)` for a Pico) |
| `slider pin` | sliders only on GP26-28 (so at most 3 sliders; the 4th is `dup pin`) |

`Chip::Pico::pins()` (0-22, 26-28) is identical to what the firmware accepts.

## Interpretations (implemented, please confirm)

4. **USB identity.** VID `0x2E8A` (in `KNOWN_VIDS` already, no change needed in the app), PID `0xDE5C`, a **test PID
   nobody allocated**, product and manufacturer `OpenDesk`, serial number from the chip id. Set at run time
   (`TinyUSBDevice.setID`, then detach/attach so the host sees the final descriptors), not through board menu
   properties. `packaging/linux/70-opendesk.rules` only lists `1b4f:9206`; a `2e8a:de5c` line is needed for Linux.
5. **Keyboard is NKRO only, no boot protocol.** One report: 8 modifier bits and a bitmap of the usages 0x00-0xDF
   (28 bytes). Any number of keys at once, and no 6KRO report exists. The price: a BIOS/UEFI menu or a bootloader that
   only understands the boot keyboard protocol will not see the keys (the Pro Micro firmware has the same limit with
   HID-Project's NKRO). A type 1 action with a usage above 0xE7 is ignored.
6. **Consumer control:** four 16 bit usages at once; a usage above 0x3FF is ignored (every usage of the
   media keys is below it).
7. **HID reports are queued** (64 reports, coalescing when the host does not poll) and sent from `loop()` whenever the
   endpoint is free. Order is exact: a type 1/2 action on an encoder detent queues press then release without waiting
   (the Pro Micro sleeps 2 ms between them). If the host has not configured the device, nothing is sent and the state is
   re-sent when it does.
8. **Type text (slot type 3) is typed asynchronously**, one character per 2 or more USB frames, from a 256 character
   queue, US layout; characters outside 0x20-0x7E are skipped. Releasing the key does not interrupt it.
9. **Encoders** use the Pro Micro's decoder unchanged, sampled by a 1 kHz repeating timer interrupt (`gpio_get_all()`,
   all encoders in one read). Same direction convention and flags (see Pro Micro notes 5 and 6). The interrupt cannot
   run while flash is being written (see item 2).
10. **Sliders:** 12 bit ADC reading shifted to 10 bits, then the Pro Micro's filter (1/4 low pass, dead band 3,
    ends snapped, 50 events per second in total). The RP2040 ADC is noisier than the AVR's: a slider can jitter by
    one or two counts and 0/1023 may need a little travel. Pins GP26-28.
11. **Core 1 owns all screens and the strip.** Core 0 puts operations into a 64 entry lock free queue; if it is
    full for more than 2 ms the operation is dropped (a host that floods `TW` faster than the screen can draw loses
    rows, but input scanning never waits for more than those 2 ms). `OK` for `TC`/`TW`/`TB`/`TL` therefore means
    "accepted", not "drawn". A screen that does not answer at boot (I2C NACK) is left alone for the session; the
    commands are still acknowledged.
12. **Screens advertised** (`screens=1,2,3,4,5,6,7,8`, only 1-5 without the TFT libraries): 1-3 OLED and 4-5 HD44780 with own
    drivers (same as the Pro Micro, now over the Wire library on the pins the descriptor names), 6-8 TFT through
    Adafruit GFX. Text is 8x8 cells with the 5x7 font; `cols`/`rows` of a TFT are width/8 and height/8 **after rotation**
    (240x320 gives 30x40, rotated 40x30), capped at 60. Hence a 240x320 screen shows tiny text: that is the price
    of identical cell grids on every screen. Details:
    - ST7789 is initialised with the descriptor's width and height (`init(w, h)`; 240x240, 240x320 and 135x240 are known to the library),
      ILI9341 with `begin()`, ST7735 with `initR(INITR_BLACKTAB)`: green/red tab ST7735 panels may show a shifted image.
    - TFTs use SPI0 default pins GP18/GP19 at the library's default clock; `rst` or `backlight` 0xFF means none.
      The backlight pin is switched on at boot and `TL` sets it with PWM (`analogWrite`); keep it off the PWM slice of the buzzer.
    - `TB` draws an outlined bar (OLED: pixels; TFT: outline and green fill; LCD: block characters and `-`).
    - `TL`: OLED contrast, I2C LCD backlight on/off, TFT backlight PWM, WS2812 brightness; the parallel LCD ignores it
      (`OK`).
13. **I2C:** the screen's `sda`/`scl` are honoured (400 kHz for OLEDs, 100 kHz for the PCF8574 backpack). They must be a
    pair of one hardware I2C block (see the table above), otherwise `ERR i2c pins`; the block (I2C0 or I2C1) follows from
    the pins. Left at 0xFF/0xFF: GP4/GP5.
14. **WS2812** is driven by a PIO state machine (the usual 800 kHz program), one lit pixel (v2.1 fill mode: pixels
    0..current) in a dim teal scaled by `TL`, up to 64 pixels. It uses one state machine and a few instruction slots of
    `pio0` or `pio1`.
15. **Buzzer:** since v2.1 every tone comes from the firmware's own PWM sequencer (see "v2.1" below), not `tone()`.
    `BZ` returns `OK` at once, frequency clamped to 31-20000 Hz, at most 2000 ms, 50 percent duty; `BZ <hz> 0` stops.
16. **`id`** is a 32 bit FNV-1a hash of the chip's 64 bit unique id (`pico_get_unique_board_id`, the flash chip's id),
    the same after every reboot and reflash. Two Picos virtually never collide. The USB serial number is the full id.
17. **`Z`** zeroes all 32 bytes of every slot (RAM is cheap; the Pro Micro only cleared 5 bytes of each), then sets the
    first 12 keys of page 0 to F13..F24, and writes to flash before answering.
18. **Factory descriptor** is byte for byte `Descriptor::factory_promicro()` (CRC 242), so `CZ` gives the same layout on
    both chips: the pin numbers are read as GPIO numbers (GP2-GP10, GP14-GP16, GP18-GP20).
19. **Lines** of up to 639 bytes are accepted (`ERR long` beyond); the spec says 600. Replies are built in a 256 byte
    buffer and sent only if the whole line fits in the USB FIFO, otherwise dropped, and the firmware stays silent until
    the host has drained the FIFO (no half lines, no waiting). Events need DTR high; replies are always attempted.
20. **Reboot after `CC`/`CZ`** is `rp2040.reboot()` (watchdog) after detaching USB; the board is back and enumerated in
    about 1-2 seconds. The reply `OK` is sent first and given 60 ms to leave the FIFO.
21. **Page changes, roles, `TN`, matrix diode modes, debounce, slot types, event ordering** are exactly as in the Pro Micro
    firmware (its notes 4, 8, 11, 15, 18, 19). A page change releases held keys and sets the indicator; a `PS` reply and the `P` event have the
    same form.
22. **Power loss** during a descriptor commit leaves the old descriptor, none (the built in default) or the new one:
    the length is zeroed, the blob and CRC written, and the whole EEPROM sector committed at once; a torn sector
    makes the next boot re-format the storage (factory descriptor and **factory action map**, because the magic number
    is gone too). A power cut in the middle of an action sector write corrupts up to 128 actions of that sector (they read
    back as garbage, mostly type 0 = none after a clean erase). Both need a power cut within a 60 ms window.
23. **Pico W, Pico 2:** not built. The pins and ADC are the same on a Pico W (the LED is on the radio chip), but its FQBN is
    `rpipicow`, and RP2350 boards need `rpipico2`; the sketch uses nothing RP2040 specific except `chip=rp2040` and the
    flash layout.

## v2.1 (sounds, fill modes, keyless media displays, boot logo, 20x4)

Everything in `docs/PROTOCOL-v2.md` "v2.1 additions" is implemented. Choices the spec leaves open:

24. **`BS` and the hello.** `sounds=1` is advertised whenever a buzzer is configured (the spec's wording), even when
    bit1 of the buzzer flags is off; `BS` then answers `ERR sounds` (`ERR nobuzzer` with no buzzer, `ERR range` for an id
    above 6, `ERR format` without a number). If the app should only offer sounds the user switched on, the cleaner
    hello would be `sounds=1` only when bit1 is set; that is a one line change in `cmdHello`, say if you want it.
    `BS 0` stops a sound. A new sound replaces one in progress. `BZ` and `BS` share the sequencer.
25. **Sound table, exact:** 1 click 2000 Hz 6 ms, 2 tick 1500 Hz 4 ms, 3 confirm 2200 Hz 35 ms at **10 percent duty**
    (the only quiet one), 4 back 1600 Hz 25 ms then 1100 Hz 35 ms, 5 error 300 Hz 80 ms / silence 50 ms / 300 Hz 80 ms,
    6 boot 1200, 1800, 2400 Hz 50 ms each. All others are 50 percent duty (loudest on a passive buzzer; an active buzzer
    ignores the frequency). The sequencer runs from `loop()` and uses the microsecond timer, so a 4 ms tick is 4 ms
    to within one loop pass; the notes stretch only while a flash write (about 60 ms) stops core 0. Page change click
    (flag bit0) is sound 1 (6 ms), no longer 2000 Hz for 30 ms. The boot sound plays at power up only when a screen
    is configured and flag bit1 is set (the spec ties it to the logo, and says a device without a screen does nothing).
26. **Fill modes:** plain LEDs: flags bit1 (the last byte of the tag, as before). Strip: the optional byte after
    `count`, bit1. Both are read leniently: bit0 of the strip flags is ignored. The strip is still driven as a whole
    frame, `TL` still scales its brightness.
27. **Zero grid keys:** accepted when `role == 2` exactly and at least one encoder exists, with or without a keys tag
    (an empty tag is fine); `ERR keys` in every other case (role 0, 1, 3, or no encoder). Declaring a non empty grid
    with no keys is `ERR grid` as before. Hello `keys=` is the number of encoder push buttons (possibly 0); the grid reports as
    `0x0`. A device with encoders without buttons and no grid has `keys=0`, which this firmware accepts.
28. **Boot logo timing.** Core 1 draws the logo as soon as the screen answers and holds every other drawing operation
    behind it for 2000 ms (an LCD's own initialisation, about 300 ms, comes before). Operations that core 0 queues in that
    time (a page, the message, even a host's `TW`) run in order afterwards, so a host that connects during the logo
    does not cut it short and loses nothing. The LED strip is not held back. A screen that does not answer at boot gets
    no logo and no waiting.
29. **"App not found".** *Host present* is `Serial.dtr()`, read on core 0 at the top of every loop pass, before any
    command is parsed. At the end of the logo: no host -> the message; host -> the normal content (role 1 with a
    screen indicator: `PAGE n/N` and the name). The message goes (clear, then the page or nothing) as soon as DTR goes
    high. Role 1: never comes back after that, even if the host leaves. **Role 2 is taken as "bit1 set"**, so role 3
    (deck and media display) follows the media rule too: the message returns when DTR has been low for more than 3 seconds and goes when it returns. A key
    that changes the page on a deck that still shows the message draws the page over it (the deck has to be usable
    without the app). A `TC`/`TW`/`TB` that arrives while the message is up counts as a host (it removes the message and
    restarts the 3 second timer) even if DTR is low, because some terminals never raise DTR.
30. **Layouts.** Character LCDs 20x4: the four lines of the spec from row 0 (`OpenDesk`, `App not found`,
    `Start OpenDesk on`, `your computer`); 16x4: same lines but `Start OpenDesk` / `on your computer` (17 characters do not
    fit 16 columns); 16x2: the first two; smaller than 13 columns: one line. Graphic screens (OLED, TFT): the same lines centred,
    plus a 16x16 warning sign when the grid has 7 rows or more (so on a 128x64 OLED and every TFT, not on the 128x32 OLED where the four
    lines fill the screen); the block is centred vertically. Logo: the 64x64 bitmap centred on a 128x64 OLED and the 32x32 bitmap on a
    128x32 OLED. **A 64 pixel OLED has no room under the 64 pixel bitmap, so no word there** (spec: "when there is room");
    on a TFT the bitmap is scaled by the largest whole factor that leaves 14 pixels for the word `OpenDesk` (3x on 240x240,
    2x on 128x160) and the word is placed under it in 8x8 cells. LCD logo: `OpenDesk` on row 0, the firmware name and version
    (`pico-2.1.0`) on row 1.
31. **20x4:** kinds 4 and 5 already accepted 20x4. Rows 2 and 3 start at `cols` and `0x40 + cols`: 0x14 and 0x54 for 20
    columns, 0x10 and 0x50 for 16 (tested on a PC in `tests/host`). Both controllers of a 40x4 are not supported (cols are
    accepted up to 40, rows 2 and 3 of such a display would be wrong).
32. **Shared logo header.** `#include "../common/..."` does not compile: arduino-cli builds from a copy of the sketch
    folder. The sketch therefore carries a **copy of `firmware/common/opendesk_logo.h` in `firmware/pico/`**; the host
    tests (run by CI) fail when the copy differs from the original. The warning sign is in `layout.h`.
33. **1200 baud touch:** see README ("Bootloader from software"). It works with the TinyUSB stack, but the trigger is
    DTR going low while the line coding is 1200 baud (closing the port), not opening it. **Correction to the v2.0
    notes below and to the earlier README text, which said "opening".** A `BL` command is not needed; if a host
    library cannot drop DTR, `reset_usb_boot(0, 0)` from a `BL` command is the alternative.

## v2.2 (more than one screen)

Implemented as in `docs/PROTOCOL-v2.md` "v2.2 additions". Descriptor rules this firmware enforces (answered with `ERR <why>`
to `CC`; these are the ones to mirror in `Descriptor::check` for `Chip::Pico`):

| Reason | Rule |
|---|---|
| (no error) | at most **4** screens; a fifth screen tag is **ignored**, not refused, and its pins are not claimed (a malformed fifth tag is still `ERR screen`). Screen kinds the firmware does not drive (9, unknown, or 6-8 in a `-DOD_NO_TFT` build) are ignored and not counted, so the next tag becomes the next screen number |
| `i2c pins` | every I2C screen (kinds 1-4) names a valid pair, as before (SCL = SDA + 1, SDA on GP0/2/4/.../20/26; 0xFF/0xFF = GP4/GP5) |
| `i2c bus` | two I2C screens on the same bus (I2C0 or I2C1, decided by the SDA pin) must name the **identical** SDA/SCL pair (one bus has one pair of pins) |
| `i2c addr` | two I2C screens on the same bus must have different addresses. The address space is shared by kinds 1-4 (an OLED and a PCF8574 LCD collide too). The same address on different buses is fine |
| `dup pin` | I2C pins are claimed once per bus (by the first screen on it); each parallel LCD claims its 6 pins; each TFT claims CS, DC, RESET and backlight (0xFF skipped); the fixed SPI0 pins GP18/GP19 are claimed once, by the first TFT. Any clash with another pin in the descriptor (keys, encoders, sliders, LEDs, strip, buzzer, another screen) is `dup pin` |
| `lcd pin`, `tft pin`, `lcd size`, `tft size`, `addr`, `screen` | per screen, unchanged (checked for every tag, the ignored fifth included) |

A descriptor with a single screen tag behaves exactly as before (all v2.0/v2.1 host tests pass unchanged).

34. **`TS <n>`.** `ERR noscreen` when there is no screen, `ERR range` for `n` at or above the screen count, `ERR format`
    for a missing or non numeric argument. The selection is a RAM variable: 0 after power up and after `CC` (the board
    reboots anyway). It applies to `TC`, `TW`, `TB`, `TL`; `TN`, `BZ`, `BS`, `PS` do not use it. `TW`/`TB` range checks use
    the selected screen's `cols` x `rows`.
35. **Role 1 and screen 0.** The page indicator and "the firmware owns the screen until the host sends `TC`" apply to screen 0
    only: with `TS 1` a role 1 host can draw at once, and a `TC` on screen 1 does not take screen 0 over. `TL` still sets the
    strip brightness and also goes to the selected screen.
36. **Boot logo, message and the role 2 timer** run on every screen together: one 2 second logo hold for all screens (a screen
    that did not answer at boot is skipped), the message is drawn on all screens, and it is removed from all of them by DTR,
    by a host drawing command, or by a page redraw (then screen 0 shows the page and the others are blank).
37. **Hello:** `nscr=<n>` always, `scr=` (`COLSxROWS` per screen, screen 0 first) only when `n > 0` (no empty `scr=`). `cols`/`rows`
    are screen 0's, `boot=1` whenever `n > 0`. The longest possible hello line is about 225 bytes (reply buffer: 255).
38. **I2C clock:** each bus is started once with the pins of its screens; 400 kHz, or 100 kHz when a PCF8574 LCD is on it.
    A screen that does not answer at boot (no ACK) is left alone for the session; the others keep working.
39. **Not verified on hardware:** two screens on one board. Core 1 switches a per-screen context before every operation; it is
    plain software and compiles, but only the descriptor rules and the protocol model are tested on a PC.

## Things in the spec that cannot be done on the Pico as written

- **"CDC serial at 115200 baud (ignored on Pico)"** is true, with one trap: the TinyUSB stack reboots the Pico into
  the UF2 bootloader when the host closes (drops DTR on) the port while it is set to 1200 baud. OpenDesk never does,
  but a generic serial monitor or a port scanner that uses 1200 baud will. The app uses it on purpose for flashing.
- **"Stored immediately"** (`W`) is relaxed, see item 2.
- **"The Pro Micro build id is random, the Pico's comes from the chip"**: no problem; the descriptor's `name` is the only
  per-user value.
- Nothing else in the spec is impossible on the Pico. 64 keys are possible (the Pro Micro cannot, its 34 stored actions
  limit it), at 4 pages of 64 inputs or fewer.

## Not verified without hardware

**v2.0** ran on a real Pico (flashed, `tests/test_protocol.py COM8` 95 checks, 129 with `--reconfigure`, action persistence
over a reboot; no screen, encoder, slider, buzzer or strip was attached then). **The v2.1 and v2.2 firmware have not been flashed
or run**; it compiles (arduino-cli, arduino-pico 6.3.2, Adafruit GFX 1.13.0, ST7735 and ST7789 1.12.0, ILI9341 1.7.0, no warnings
from this code) and is tested on a PC only. Specifically unverified:

- All screen drivers on real hardware: OLED and LCD init sequences (ported from the Pro Micro code, itself written from
  datasheets), the TFT libraries on core 1, I2C pin selection through `Wire`/`Wire1`, the logo and "App not found" drawing
  (the bitmap transposition is checked on a PC against an independent implementation, the pixels on a screen are not),
  the 20x4 row addresses on a WH2004A (the address math is tested, the glass is not).
- The PWM sequencer on a real buzzer: note timing, the 10 percent duty confirm, the boot jingle. Only checked by reading
  the pico-sdk PWM calls.
- The PIO WS2812 program (the stock pico-sdk program words) and the fill mode on a real strip.
- The 1200 baud touch (source reading only, see README), the DTR edge timing of the "App not found" rules with real hosts
  (Windows closing the port drops DTR; a host that never raises DTR is treated as absent), the timing of a host that
  connects during the 2 second logo.
- NKRO typing on a host, the encoder decoder on real encoders, matrix scanning with real diodes, ADC noise, a zero key
  device with real encoders.

What was verified: the sketch compiles with and without `-DOD_NO_TFT` (114,884 B flash / 33,764 B RAM and 102,336 B / 33,296 B);
`config.h` and `layout.h` are compiled on a PC and checked against the bytes the Rust crate produces and 187 checks
(`tests/host/run_host_tests.py`: good and bad descriptors, up to 4 screens with the bus, address and pin rules, including fill flags and keyless displays, the Pico pin set, I2C pairs,
TFT pins, the 256 action limit, HD44780 row addresses 16x2 / 20x4 / 16x4, text clipping and bars on a 20x4 grid, the "App not found"
layouts, the logo bitmaps against an independent transposition, and that the logo header copy matches `firmware/common`);
`tests/test_protocol.py --selftest` and `--mock --reconfigure` run green (197 checks against a software model of the protocol,
now including `BS`, fill modes, a keyless 20x4 media display and two screens with `TS`).
