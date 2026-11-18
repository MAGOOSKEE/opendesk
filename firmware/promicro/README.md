# OpenDesk firmware for the Pro Micro (protocol v2.2)

One generic firmware for Pro Micro / Leonardo style boards (ATmega32U4). You flash it once; the pins, key layout,
encoders, sliders, pages, screen and buzzer are then written from the OpenDesk setup wizard as a *device
descriptor* (stored in the EEPROM), and the board reboots into that configuration. No pin tables, no recompiling.

- Contract: [`docs/PROTOCOL-v2.md`](../../docs/PROTOCOL-v2.md). Where this firmware had to differ or the spec is
  unclear, see [`SPEC-NOTES.md`](SPEC-NOTES.md).
- Out of the box (no descriptor stored) it is the 15 key direct wired deck of the v1 firmware: pins
  2, 3, 4, 5, 6, 7, 8, 9, 10, 16, 14, 15, A0, A1, A2. Keys 1-12 send F13..F24.
- The old `firmware/deck/deck.ino` (protocol v1) is untouched and still builds.

What it can do: up to 64 keys (direct or diode matrix, 5 ms debounce; in practice 34 inputs, see SPEC-NOTES), 4 rotary
encoders with push buttons, 4 sliders, 1-8 pages, page indicators (LEDs, WS2812 strip, screen), a buzzer, and text screens:
SSD1306 128x64 and 128x32, SH1106 (all I2C), HD44780 through a PCF8574 backpack, HD44780 4-bit parallel (16x2, 20x4
such as the WH2004A, 16x4). Hello advertises `screens=1,2,3,4,5`. TFT kinds (6-8) are not supported on this chip.

Added in protocol v2.1 (firmware `promicro-2.1.0`):

- **UI sounds** `BS 0..6` (click, tick, confirm, back, error, boot) on a non blocking sequencer; the page change click
  (buzzer flag bit 0) is sound 1. The quiet confirm note uses about 10 % PWM duty on pins 9, 10 and 5, a 20 ms note
  elsewhere. Hello says `sounds=1` when a buzzer is configured.
- **LED fill mode** for plain LEDs and the WS2812 strip: page 3 of 5 lights three, like a progress bar.
- **Media display without keys**: grid `0,0`, no keys, role exactly 2, at least one encoder.
- **Boot logo** (about 2 s) and the **"App not found"** message while no host has the port open. Hello says `boot=1`
  when a screen is configured.
- **20x4 HD44780** with the right row addresses (0x00, 0x40, 0x14, 0x54).

Added in protocol v2.2 (firmware `promicro-2.2.0`):

- **Two screens**: the screen tag may repeat (at most 2 here). I2C screens share pins 2 and 3 and need different
  addresses (two OLEDs at 0x3C and 0x3D, or an OLED and a 20x4 LCD backpack); a parallel LCD needs its own six pins.
  `TS <n>` chooses the screen that `TC`, `TW`, `TB` and `TL` address (screen 0 after power up). The boot logo and the
  "App not found" message appear on every screen; the page indicator stays on screen 0. Hello adds `nscr=` and
  `scr=16x8,20x4`.

Pins a descriptor may use: 0-10, 14, 15, 16 and A0-A3 (18-21). Sliders need A0-A3. I2C screens always use the
board's fixed I2C pins, 2 (SDA) and 3 (SCL), so nothing else may use those two.

## Build

Needs [arduino-cli](https://arduino.github.io/arduino-cli/) (or the Arduino IDE with the same board and library).

```bash
arduino-cli core update-index
arduino-cli core install arduino:avr
arduino-cli lib install "HID-Project"
```

```bash
arduino-cli compile --fqbn arduino:avr:leonardo \
  --build-property build.vid=0x1B4F --build-property build.pid=0x9206 \
  --build-property 'build.usb_product="OpenDesk"' \
  --output-dir build firmware/promicro
```

The USB ids (`1B4F:9206`) and product name `OpenDesk` are how the desktop app recognises the board.
In PowerShell write the last property as `--build-property "build.usb_product=\"OpenDesk\""`.

Size on the Pro Micro: 25.4 KB of the 28 KB flash (88 %) and about 1 KB of the 2.5 KB RAM, which leaves room for
the stack. No external screen library is used: the OLED and LCD drivers, the 5x7 font and the WS2812 driver are
in this folder (`display.h`, `font.h`, `ws2812.h`).

`opendesk_logo.h` is a copy of `firmware/common/opendesk_logo.h`: `arduino-cli` only sees the sketch folder, so the
shared bitmap cannot be included from `../common`. The host tests fail when the two differ; after regenerating the logo
run `cp firmware/common/opendesk_logo.h firmware/promicro/`.

## Flash

Put the board in its bootloader (double tap the reset pad, or let `upload` do the 1200 baud touch), then:

```bash
arduino-cli upload -p COM5 --fqbn arduino:avr:leonardo --input-dir build
```

Replace `COM5` with the port (`arduino-cli board list`; `/dev/ttyACM0` on Linux). Or with avrdude, once the
bootloader port has appeared:

```bash
avrdude -p atmega32u4 -c avr109 -P COM6 -b 57600 -U flash:w:build/promicro.ino.hex:i
```

Flashing does not erase the EEPROM, so a board keeps its id, descriptor and action map across firmware updates.
A board that ran the v1 firmware is converted on first boot: its 15 actions are kept (32 byte slots become 24
byte slots, text longer than 19 characters is cut).

## Configure

Use the OpenDesk app's setup wizard. By hand, the commands are `CR`/`CW`/`CC`/`CZ` in the protocol document;
`python tests/test_protocol.py --reconfigure` shows a complete example.

## Test without wiring anything

```bash
pip install pyserial
python firmware/promicro/tests/test_protocol.py COM5               # read only (+ one scratch slot, restored)
python firmware/promicro/tests/test_protocol.py COM5 --reconfigure
```

Name the port of a board you mean to test: the script never picks one (it writes to the board's memory) and
`--mock` needs none. It checks the hello line, the descriptor read/write round trip with CRC, slot read/write at the reported slot size,
`PS`/`PG`, and the `ERR` replies for bad input (bad CRC, duplicate or illegal pins, too many actions, bad hex, long
lines, ...) and, from v2.1, `BS`, the 20x4 grid limits, the hello `sounds=` / `boot=` tokens and the refusal of keyless
decks that are not a role 2 display. `--reconfigure` also writes test descriptors (a deck with LED fill, then a keyless
media display with a 20x4 I2C screen and a buzzer on pin 21, then the same with a new name, to check the rename),
waits for each reboot, checks it, and puts your original descriptor back (or `CZ` if you were on the default). It drives
pins 0, 1 and 21 as outputs (none of which the default deck uses), makes pins 4-9 pull up inputs and claims pins 2 and 3 for
I2C while the media display descriptor is active; unplug anything else wired to those if you care. Close the OpenDesk app
first.

Checks that need no board at all:

```bash
python firmware/promicro/tests/test_protocol.py --selftest   # descriptor encoder == Rust's bytes
python firmware/promicro/tests/test_protocol.py --mock       # the test script against a software model
python firmware/promicro/tests/host/run_host_tests.py        # compiles the firmware's logic on the PC and tests it
```

## Files

| File | What |
|---|---|
| `promicro.ino` | main loop: keys, encoders (1 kHz timer interrupt), sliders, pages, actions, serial protocol |
| `config.h` | EEPROM layout, descriptor parser and pin legality checks (testable on a PC) |
| `display.h`, `font.h` | TWI driver and the text-only OLED / LCD drivers (no frame buffer) |
| `ws2812.h` | bit-banged WS2812 strip driver |
| `splash.h`, `opendesk_logo.h` | boot logo and "App not found" screens, the logo bitmap (copy of `firmware/common/`) |
| `sounds.h` | non blocking buzzer sequencer (`BS`, `BZ`, page click) |
| `tests/` | serial test script, descriptor encoder, software model |
| `tests/host/` | PC tests: descriptor parser, sound sequencer on a fake clock, screen drivers against a simulated HD44780 and SSD1306 (16x2, 20x4, 16x4), and the **whole sketch** (`firmware_driver.cpp`) running against simulated serial, EEPROM, pins, clock and up to two I2C screens |
