# OpenDesk firmware for the Raspberry Pi Pico (protocol v2)

One generic firmware for the Raspberry Pi Pico (RP2040). You flash it once; the pins, key layout, encoders, sliders,
pages, screen and buzzer are then written from the OpenDesk setup wizard as a *device descriptor* (stored in the
Pico's flash), and the board reboots into that configuration. No pin tables, no recompiling.

- Contract: [`docs/PROTOCOL-v2.md`](../../docs/PROTOCOL-v2.md). Where this firmware had to differ or the spec is
  unclear, see [`SPEC-NOTES.md`](SPEC-NOTES.md). It behaves like the Pro Micro firmware in `firmware/promicro`.
- Out of the box (no descriptor stored) it is the 15 key direct wired deck of the Pro Micro, with the same pin
  numbers read as GPIO numbers: **GP2-GP10, GP14, GP15, GP16, GP18, GP19, GP20**, keys 1-12 send F13..F24.

What it can do: up to 64 keys (direct or diode matrix, 5 ms debounce), 4 rotary encoders with push buttons,
up to 3 sliders (the Pico has three ADC pins), 1-8 pages, page indicators (LEDs, WS2812 strip, screen), a buzzer, and
text screens: SSD1306 128x64 and 128x32, SH1106, HD44780 through a PCF8574 backpack, HD44780 4-bit parallel
(own drivers), and ST7789, ILI9341 and ST7735 SPI TFTs (Adafruit libraries). 256 stored actions of 32 bytes.
Hello advertises `screens=1,2,3,4,5,6,7,8`.

**Status: compiles, and the protocol and descriptor logic are tested on a PC. Nothing here has been run on a
real Pico yet** (see "Not verified without hardware" in `SPEC-NOTES.md`).

## Pins

| What | Pins |
|---|---|
| Any key, encoder, LED, buzzer, strip, LCD line | GP0-GP22 and GP26-GP28 (GP23-25 and GP29 are board internals) |
| Sliders | GP26, GP27, GP28 (ADC0-2) |
| I2C screens | the descriptor's `sda`/`scl`: a hardware pair, SCL = SDA + 1: GP0/1, 4/5, 8/9, 12/13, 16/17, 20/21 (I2C0) or GP2/3, 6/7, 10/11, 14/15, 18/19, 26/27 (I2C1). Left at 0xFF they mean GP4/GP5 |
| TFT screens | SPI0 on **GP18 (SCK) and GP19 (MOSI)**, fixed (the descriptor names only CS, DC, RESET and backlight); nothing else may use those two |
| WS2812 strip | any pin, driven by a PIO state machine, up to 64 pixels |

The Pico's 3.3 V logic means 3.3 V screens only. Keys and encoders go from the pin to GND (internal pull ups).

## Build

Needs [arduino-cli](https://arduino.github.io/arduino-cli/) (or the Arduino IDE with the same board package and libraries).
The board package is Earle Philhower's **arduino-pico**, tested with 6.3.2:

```bash
arduino-cli config add board_manager.additional_urls https://github.com/earlephilhower/arduino-pico/releases/download/global/package_rp2040_index.json
arduino-cli core update-index
arduino-cli core install rp2040:rp2040
arduino-cli lib install "Adafruit GFX Library" "Adafruit ST7735 and ST7789 Library" "Adafruit ILI9341"
```

```bash
arduino-cli compile --fqbn rp2040:rp2040:rpipico:usbstack=tinyusb --output-dir build firmware/pico
```

`usbstack=tinyusb` (Adafruit TinyUSB) is required: it gives one USB device with a HID keyboard, HID consumer control
and CDC serial. The result is `build/pico.ino.uf2` (and `.bin`/`.elf`).

Size: **112 KB of the 2 MB flash** (5 %), **33.5 KB of the 264 KB RAM** (12 %).

Without the three Adafruit libraries (no TFT support), build with `-DOD_NO_TFT`; kinds 6-8 then disappear from the
hello `screens=` token and are ignored in descriptors:

```bash
arduino-cli compile --fqbn rp2040:rp2040:rpipico:usbstack=tinyusb \
  --build-property "compiler.cpp.extra_flags=-DOD_NO_TFT" --output-dir build firmware/pico
```

(10 KB smaller, `screens=1,2,3,4,5`. Arduino's library finder cannot detect a missing library by itself, hence the switch.)

## USB identity

The sketch sets the USB identity at start up (`hid.h`):

| | |
|---|---|
| Vendor id | `0x2E8A` (Raspberry Pi), already in `KNOWN_VIDS` of the desktop app |
| Product id | `0xDE5C`, **a test id that nobody has allocated**. Fine for your own desk. Before giving boards to other people, get your own id (Raspberry Pi hands out PIDs for RP2040 products; pid.codes for open hardware) and change `USB_PID_OD` |
| Product / manufacturer | `OpenDesk` / `OpenDesk` |
| Serial number | the chip's unique id, so every board keeps its own COM port number on Windows |

The Pro Micro build is `1B4F:9206`; the two never clash. On Linux the udev rule in
`packaging/linux/70-opendesk.rules` only names the Pro Micro: add a line for `2e8a:de5c` there.

Note: opening the serial port at **1200 baud** reboots the Pico into its bootloader (BOOTSEL), a feature of the
TinyUSB stack. OpenDesk opens at 115200, so it never happens by accident; do not point other tools at the port.

## Flash

**Drag and drop** (works with any Pico): hold the BOOTSEL button while plugging the USB cable in (or press BOOTSEL
and tap RESET). A drive called `RPI-RP2` appears; copy `build/pico.ino.uf2` onto it. The Pico reboots by itself.

**With arduino-cli**, if the board already runs a sketch (it resets itself into the bootloader):

```bash
arduino-cli upload -p COM7 --fqbn rp2040:rp2040:rpipico:usbstack=tinyusb --input-dir build
```

Replace `COM7` with the port (`arduino-cli board list`; `/dev/ttyACM0` on Linux).

Flashing a new `.uf2` does **not** erase the stored descriptor and actions: they live in the last 12 KB of the
flash, which the sketch never uses. A Pico that had other software on it starts with the factory deck and the
factory action map, because the first boot formats that area (anything that was stored there is overwritten). To wipe a
board completely, flash Raspberry Pi's `flash_nuke.uf2`.

## Configure

Use the OpenDesk app's setup wizard. By hand, the commands are `CR`/`CW`/`CC`/`CZ` in the protocol document;
`python tests/test_protocol.py COM7 --reconfigure` shows complete examples. Defaults for a first try, wiring only
what you have: a key between any pin and GND, an encoder A/B/button between three pins and GND (common to GND).

## Tests without a board

```bash
python firmware/pico/tests/test_protocol.py --selftest   # descriptor encoder == Rust's bytes
python firmware/pico/tests/test_protocol.py --mock       # the test script against a software model of the protocol
python firmware/pico/tests/host/run_host_tests.py        # compiles config.h on the PC and tests the descriptor parser
```

(the host tests need g++, clang++ or Visual Studio Build Tools; the CI job installs g++.)

With a Pico flashed and plugged in, close the OpenDesk app and name the port on purpose (the script never guesses,
because it writes to the board's memory):

```bash
pip install pyserial
python firmware/pico/tests/test_protocol.py COM7              # read only apart from one scratch action slot
python firmware/pico/tests/test_protocol.py COM7 --reconfigure
```

It checks the hello line, descriptor round trip with CRC, action read/write at the reported size, `PS`/`PG`, the
`ERR` replies for bad input (bad CRC, duplicate or illegal pins, too many actions, bad hex, 640 byte lines), and with
`--reconfigure` writes two test descriptors (a matrix with 2 encoders, 2 sliders and LED indicator on GP0/GP1/GP21, then an
OLED on GP4/GP5 with a buzzer on GP15), checks them after the reboot, and puts your original descriptor back.

## How it is built

| File | What |
|---|---|
| `pico.ino` | core 0: keys, encoders (1 kHz timer interrupt), sliders, pages, actions, serial protocol, flash storage. Core 1: `setup1`/`loop1` run the screen and strip |
| `config.h` | storage limits, descriptor parser and pin legality checks (compiled on a PC by the host tests) |
| `hid.h` | USB identity, HID report descriptor (NKRO bitmap keyboard + consumer), report queue, typing text |
| `display.h`, `font.h` | operation queue from core 0 to core 1, OLED/LCD drivers (no frame buffer), TFT through Adafruit GFX |
| `ws2812.h` | WS2812 strip on a PIO state machine |
| `tests/` | serial test script, descriptor encoder, software model, PC parser tests |

Input scanning never waits for a screen: core 0 only puts drawing commands into a queue, core 1 does the I2C/SPI work.
USB reports and serial replies never block either: if the host stops polling or reading, reports coalesce to the
latest state and replies are dropped until the host drains the port again.
