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

Protocol v2.1 additions (`docs/PROTOCOL-v2.md`, "v2.1 additions"):

- **UI sounds** `BS <id>` (click, tick, confirm, back, error, boot) on the buzzer through a non blocking PWM sequencer;
  buzzer flag bit0 clicks on page change, bit1 allows `BS`. Hello says `sounds=1` when a buzzer is configured.
- **Fill mode** for plain LEDs (flags bit1) and the WS2812 strip (optional flags byte after the count): pages
  0..current are lit instead of only the current one.
- **Boot logo and "App not found"**: every screen shows the OpenDesk logo for 2 seconds after power up (bitmap on
  OLEDs and TFTs, text on character LCDs), then the "App not found" message while no host has the port open
  (rules for role 1 and role 2 in the spec). Hello says `boot=1` when a screen is configured.
- **Media displays without keys**: role exactly 2, grid `0, 0`, no keys tag, at least one encoder.
- **20x4 HD44780** (WH2004A): kinds 4 and 5 with 20 columns and 4 rows use the row addresses 0x00, 0x40, 0x14, 0x54.

Protocol v2.2 addition: **up to 4 screens**. The descriptor's screen tag (9) may repeat; hello adds `nscr=<n>` and
`scr=COLSxROWS,...`; `TS <n>` chooses the screen that `TC`/`TW`/`TB`/`TL` address (screen 0 after power up). The boot
logo and "App not found" appear on every screen; the page indicator "screen" stays on screen 0.

- I2C screens on one bus (I2C0 = pairs GP0/1, 4/5, 8/9, 12/13, 16/17, 20/21; I2C1 = GP2/3, 6/7, 10/11, 14/15, 18/19, 26/27)
  share the bus's two pins, so they must name the **same** pin pair and **different** addresses. Two screens on different
  buses may have the same address (for example two 0x3C OLEDs, one per bus). Screens of one bus run at 400 kHz, or at 100 kHz
  when a PCF8574 LCD backpack is among them.
- Parallel LCDs need six pins of their own. TFTs all use the fixed SPI0 pins GP18/GP19 (shared) plus their own CS, DC,
  RESET and backlight pins.
- A fifth screen tag is ignored, as is a kind this build cannot drive (it is not counted).

**Status:** protocol v2.0 was flashed and tested on a real Pico (95 checks read only, 129 with `--reconfigure`,
and action persistence over a reboot). The v2.1 and v2.2 additions compile and are tested on a PC only; see "Not verified
without hardware" in `SPEC-NOTES.md`.

## Pins

| What | Pins |
|---|---|
| Any key, encoder, LED, buzzer, strip, LCD line | GP0-GP22 and GP26-GP28 (GP23-25 and GP29 are board internals) |
| Buzzer | any of those pins (every RP2040 pin has PWM). A passive buzzer is driven with a square wave; keep the pin off the PWM slice of a TFT backlight pin (two pins share a slice when `(GPIO number / 2) mod 8` is the same: GP0, GP1, GP16 and GP17 are one slice) |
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

Size: **114,884 bytes of the 2 MB flash** (5 %), **33,764 bytes of the 264 KB RAM** (12 %).

The boot logo comes from `firmware/common/opendesk_logo.h` (generated from the brand icon). arduino-cli builds a
copy of the sketch folder, so a `../common` include cannot work: the sketch includes its **own copy,
`firmware/pico/opendesk_logo.h`**, and `tests/host/run_host_tests.py` (also run by CI) fails when the two differ.
After regenerating the logo run `cp firmware/common/opendesk_logo.h firmware/pico/opendesk_logo.h`.

Without the three Adafruit libraries (no TFT support), build with `-DOD_NO_TFT`; kinds 6-8 then disappear from the
hello `screens=` token and are ignored in descriptors:

```bash
arduino-cli compile --fqbn rp2040:rp2040:rpipico:usbstack=tinyusb \
  --build-property "compiler.cpp.extra_flags=-DOD_NO_TFT" --output-dir build firmware/pico
```

(12 KB smaller, 102,336 bytes, `screens=1,2,3,4,5`. Arduino's library finder cannot detect a missing library by itself, hence the switch.)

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

Note: the 1200 baud "touch" (next section) reboots the Pico into its bootloader. OpenDesk talks at 115200, so it never
happens by accident; do not point other tools that use 1200 baud at the port.

## Bootloader from software (no BOOTSEL button): the 1200 baud touch

Works with `usbstack=tinyusb`. Checked in the core source (arduino-pico 6.3.2, Adafruit TinyUSB 3.7.7:
`Adafruit_USBD_CDC.cpp`, `tud_cdc_line_state_cb`, and `TinyUSB_Port_EnterDFU` in `ports/rp2040/Adafruit_TinyUSB_rp2040.cpp`):

- **Trigger:** the host drops DTR on the first CDC port (the only one this firmware has) **while the line coding is
  1200 baud**. The reboot happens on the *falling edge of DTR*, not on opening the port. In practice: open the port,
  set 1200 baud (this sends SET_LINE_CODING), make sure DTR was high, then close the port or set DTR low. Data bits,
  parity and stop bits do not matter, and nothing has to be sent. Windows drops DTR when the handle is closed;
  with pyserial `Serial("COMn", 1200)` then `.close()` is enough; with the Rust `serialport` crate open at 1200 baud,
  `write_data_terminal_ready(true)`, then `(false)`, then drop the port.
- **What the firmware does:** calls `reset_usb_boot(0, 0)` (the RP2040 ROM function): the chip resets straight into the
  ROM bootloader with both interfaces, mass storage and PICOBOOT. It does not write anything first, so a flash write
  that is just running (up to 300 ms after the last `W`, see SPEC-NOTES item 2) is lost: wait a moment after
  the last action write.
- **How it shows up:** the OpenDesk USB device disappears and, within about a second, a new device appears with
  **VID `2E8A`, PID `0003`** (product "RP2 Boot") and a **mass storage drive labelled `RPI-RP2`** (the drive letter is
  assigned by the OS; `INFO_UF2.txt` and `INDEX.HTM` are on it). Copy the `.uf2` onto it (drag and drop, or a plain file
  copy from the app); the board reboots into the new firmware by itself when the copy finishes and the drive vanishes.
  The stored descriptor and actions survive (see Flash below).
- **Not covered:** a Pico that runs a sketch without the touch (the stock one, or a build with another USB stack) and a
  board that is hung: those still need BOOTSEL held while plugging in. If a host stack cannot do the DTR edge, an
  alternative would be a `BL` serial command that calls `reset_usb_boot(0, 0)` (a few lines; not in the spec, not
  implemented here).
- Not tested on the board (the touch was verified by reading the source only: nothing on a user's board was touched).

## Flash

**The prebuilt file:** CI builds it on every push. The workflow artifact is **`firmware-pico`** and holds exactly one
file, **`pico.ino.uf2`** (path `build/out/pico.ino.uf2` in the job); a tagged release carries it as the release asset
`pico.ino.uf2`, next to `deck.ino.hex` and `promicro.ino.hex`. The app can bundle that file.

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
python firmware/pico/tests/host/run_host_tests.py        # compiles config.h and layout.h on the PC: descriptor parser (including several screens), 20x4 LCD addresses, logo bitmaps (187 checks)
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
`--reconfigure` writes four test descriptors (a matrix with 2 encoders, 2 sliders and fill mode LEDs on GP0/GP1/GP21; an
OLED on GP4/GP5 with a buzzer on GP15; a keyless media display with 2 encoders, a 20x4 LCD on GP4/GP5, a buzzer with UI sounds
on GP17 and a fill mode strip on GP22; two screens, an OLED on I2C0 GP4/GP5 and a 20x4 LCD at the same address 0x3C on I2C1 GP2/GP3, with `TS`), checks them after the reboot, and puts your original descriptor back. It reconfigures
the board for a few seconds: run it only on a port you named and only when the board's attached hardware may flicker and beep.

## How it is built

| File | What |
|---|---|
| `pico.ino` | core 0: keys, encoders (1 kHz timer interrupt), sliders, pages, actions, serial protocol, flash storage. Core 1: `setup1`/`loop1` run the screen and strip |
| `config.h` | storage limits, descriptor parser and pin legality checks (compiled on a PC by the host tests) |
| `layout.h` | pure screen helpers (HD44780 row addresses, clipping, bars, the "App not found" layout, bitmap to OLED page bytes), also compiled on a PC |
| `opendesk_logo.h` | copy of `firmware/common/opendesk_logo.h` (see Build) |
| `hid.h` | USB identity, HID report descriptor (NKRO bitmap keyboard + consumer), report queue, typing text |
| `display.h`, `font.h` | operation queue from core 0 to core 1, OLED/LCD drivers (no frame buffer), TFT through Adafruit GFX |
| `ws2812.h` | WS2812 strip on a PIO state machine |
| `tests/` | serial test script, descriptor encoder, software model, PC parser tests |

Input scanning never waits for a screen: core 0 only puts drawing commands into a queue, core 1 does the I2C/SPI work.
USB reports and serial replies never block either: if the host stops polling or reading, reports coalesce to the
latest state and replies are dropped until the host drains the port again.
