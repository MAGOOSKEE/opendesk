# OpenDesk device protocol v2

The contract between OpenDesk firmware (Pro Micro, Pico, ...) and the desktop app. v1 (`docs/PROTOCOL.md`)
stays supported by the app so existing decks keep working; new firmware implements v2.

The idea: **one generic firmware per chip family, configured at runtime.** Instead of editing pin tables
and recompiling, the app has a setup wizard that writes a *device descriptor* (pins, layout, encoders, LEDs,
screen) into the board, which then reboots into that configuration. Flash once, reconfigure forever.

## Transport

- USB composite device: HID keyboard (NKRO) + HID consumer control + CDC serial. Keys work with no software.
- CDC serial at 115200 baud (ignored on Pico), DTR high. ASCII lines, `\n` terminated, max 600 bytes a line.
- Binary data is upper case hex. Commands are case sensitive. Errors reply `ERR <reason>`.
- Events are sent while the port is open and DTR is high, and may arrive between a command and its reply.
  A host must match replies by prefix and treat `K`, `R`, `A`, `P` lines as events.

## Hello

`H` replies one line of `key=value` tokens. Unknown tokens must be ignored (forward compatibility):

```
OK OPENDESK 2 id=9F3A22C1 name=Desk fw=promicro-2.0.0 keys=15 pages=3 enc=2 sliders=1 slot=24 slots=34 role=1 cols=16 rows=8 screens=1,2,3,4 chip=atmega32u4
```

| Token | Meaning |
|---|---|
| `id` | 8 hex digits, unique per board, stable forever (Pro Micro: random, made at first boot and stored; Pico: from the chip's unique id). The app keys all per-device data on it. |
| `name` | User given name, from the descriptor. |
| `fw` | `<family>-<version>`. |
| `keys` | Number of keys K, including encoder push buttons. |
| `pages` | Pages in use (1..8). |
| `enc` / `sliders` | Counts E and S. |
| `slot` / `slots` | Bytes per stored action, and how many the device can store in total. `pages * (keys + 2*enc)` must be `<= slots`; the app refuses to configure more. `slots` is fixed by the firmware (the Pro Micro reports 34: its 1 KB EEPROM) and does not change when the descriptor changes, so stored actions never move. |
| `role` | Bit mask: 1 deck, 2 media display. |
| `cols` `rows` | Text cells of the screen (0 when none). |
| `screens` | Screen kinds this firmware can drive (see below), so the wizard offers only those. |
| `chip` | Chip name, informational. |

An old v1 device answers `OK DECK 1 <keys>`; the app treats it as 32 byte slots, one page, no extras.

## Inputs and slots

Inputs per page: `I = K + 2E`.

- `0 .. K-1`: key `i` (physical order: grid keys first in row-major order, then encoder push buttons in encoder order).
- `K + 2e` and `K + 2e + 1`: encoder `e` turned clockwise / counter-clockwise (one slot fires per detent).

An action lives in slot `page * I + input`. Sliders have no slots: their value goes to the app, which maps them
to PC volume, an OBS input, a Discord volume and so on.

### Slot (`slot` bytes, at least 16)

| Byte | Meaning |
|---|---|
| 0 | type: 0 none, 1 key combo, 2 media key, 3 type text, 4 PC action, 5 page |
| 1 | modifiers: bit0 Ctrl, bit1 Shift, bit2 Alt, bit3 Win |
| 2-3 | code, little endian. Type 1: HID keyboard usage. Type 2: consumer usage. Type 5: `0` next page (wraps), `1` previous page (wraps), `2+n` go to page `n` (0-based) |
| 4 | text length (type 3) |
| 5.. | text, ASCII, at most `slot - 5` bytes (type 3) |

Type 4 sends nothing over HID; the app sees the event and runs the action. Types 1, 2 and 3 on an encoder
rotation press and release once per detent. A type 5 slot changes the page on the device itself, so the host
does not need to be running.

### Commands

| Command | Reply | Meaning |
|---|---|---|
| `R <i>` | `S <i> <hex>` | Read slot `i` (absolute index). |
| `W <i> <hex>` | `OK <i>` | Write slot `i` (hex length must be `2*slot`). Stored immediately. |
| `Z` | `OK` | Restore the factory map: the first keys send F13.. on page 0, everything else none. |
| `PG` | `P <n>` | Current page. |
| `PS <n>` | `P <n>` | Switch page (updates indicators). |

### Events

| Line | Meaning |
|---|---|
| `K <i> 1` / `K <i> 0` | Key `i` pressed / released. |
| `R <e> <delta>` | Encoder `e` moved `delta` detents (signed, usually +1 or -1). |
| `A <i> <value>` | Slider `i` moved to `0..1023`. Sent on change beyond a small dead band, at most 50 per second, and once after connect. |
| `P <n>` | Page changed to `n` (by a page action, the host, or after connect). |

## Descriptor

A small TLV blob (at most 192 bytes) stored in non volatile memory.

| Command | Reply | Meaning |
|---|---|---|
| `CR <off> <len>` | `C <off> <hex>` | Read up to 32 bytes of the descriptor. Read from 0 until the length in the header (`4 + byte 3`) is reached. A read at or past the end answers `C <off> ` with nothing after it. |
| `CW <off> <hex>` | `OK` | Write up to 32 bytes into a staging buffer. |
| `CC <len> <crc8>` | `OK` | Validate the staged blob (length, CRC-8/ATM poly 0x07 over the blob, every tag sane, pins legal for the chip), store it, and reboot into it. On failure `ERR <why>` and nothing changes. The USB device disappears and returns within a couple of seconds. |
| `CZ` | `OK` | Erase the descriptor and reboot into the built in default (a 15 key direct deck on the Pro Micro pins of v1). |

Layout: `'O' 'D' <version=1> <len>` then TLVs `<tag> <len> <value...>`. Unknown tags are skipped, so new tags
never break old firmware. Pin numbers are the board's Arduino style pin numbers (`A0` on the Pro Micro is 18;
on a Pico they are GPIO numbers; slider pins are the board's analog pins). `0xFF` means none.

| Tag | Name | Value |
|---|---|---|
| 1 | name | ASCII, 1..20 bytes |
| 2 | role | 1 byte bit mask (1 deck, 2 media display) |
| 3 | grid | `rows`, `cols` (for drawing and for matrix scanning). `0, 0` means no grid keys (v2.1, see *Media Display without keys*). |
| 4 | keys direct | one pin per key, key index order; each key goes from the pin to GND with the internal pull up. Requires `rows*cols == count`. |
| 5 | keys matrix | `diode`, `nrows`, `ncols`, then `nrows` row pins, then `ncols` column pins. `diode`: 0 none (the keys ghost; allowed but warned in the app), 1 diode anode on the column (current flows column to row), 2 anode on the row. Key index = `row * ncols + col`. Scanning: diodes 0 and 1 drive rows low one at a time and read the columns with pull ups; diode 2 drives columns and reads rows with pull ups (AVR and RP2040 inputs have pull ups, so "reverse" never means driving high). 5 ms debounce. |
| 6 | encoder | repeated, one per encoder: `pinA`, `pinB`, `pinButton` (0xFF none), `flags` (bit0 reverse direction, bit1 two counts per detent instead of four) |
| 7 | slider | repeated: `pin`, `flags` (bit0 invert) |
| 8 | pages | `count` (1..8), `indicator`, then data. `indicator`: 0 none, 1 plain LEDs (data: one pin per page, `flags` byte last: bit0 active low, bit1 fill), 2 WS2812 strip (data: `pin`, `count`, optional `flags`: bit1 fill; pixel `n` is page `n`), 3 screen (shows the page number and name). *Fill* (v2.1): with bit1 clear exactly the current page's LED or pixel is lit; with bit1 set every LED or pixel up to and including the current page is lit, like a progress bar (page 3 of 5 lights three). Firmware that predates the flag ignores it and lights one. |
| 9 | screen | `kind`, then params (below) |
| 10 | buzzer | `pin`, `flags` (bit0 click on page change, bit1 play UI sounds sent with `BS`; v2.1) |

### Chip limits

Firmware is free to be stricter than the descriptor format and answers `ERR <why>` to `CC` when it is. The Pro Micro
accepts at most 4 encoders, 4 sliders, 18 direct keys or a matrix with `rows + cols <= 18`, sliders only on A0 to A3,
I2C screens only on pins 2 (SDA) and 3 (SCL) (the `sda`/`scl` params are ignored there), and 34 stored actions in all.
`Chip::check` in `crates/opendesk-device/src/descriptor.rs` mirrors these so the wizard can warn before writing.

### Screen kinds

| Kind | Hardware | Params after `kind` |
|---|---|---|
| 1 | SSD1306 OLED 128x64, I2C | `addr` (usually 0x3C), `sda`, `scl` (Pico; ignored on boards with fixed I2C pins) |
| 2 | SSD1306 OLED 128x32, I2C | same |
| 3 | SH1106 OLED 128x64, I2C | same |
| 4 | HD44780 character LCD via I2C backpack (PCF8574) | `addr` (0x27 or 0x3F), `cols`, `rows`, `sda`, `scl` |
| 5 | HD44780 character LCD, parallel 4 bit | `cols`, `rows`, `rs`, `en`, `d4`, `d5`, `d6`, `d7` |
| 6 | ST7789 TFT, SPI (240x240, 240x320) | `width16`, `height16` (LE), `cs`, `dc`, `rst`, `backlight`, `rotation` |
| 7 | ILI9341 TFT, SPI (240x320) | same as 6 |
| 8 | ST7735 TFT, SPI (128x160) | same as 6 |
| 9 | custom / other | reserved. Firmware that does not know a kind ignores the screen and reports `screens=` without it. |

Graphic screens render a character grid (8x8 cells; 16x8 on a 128x64 OLED) so the same text commands work on all
of them. Not every firmware supports every kind: the hello `screens=` list says which.

### Page indicators

With `pages` greater than 1 and indicator 1 or 2, exactly the current page's LED or pixel is lit. With
indicator 3 the screen shows `PAGE n/N` and the names the host sends with `TN` (below). With indicator 0 the page
still works but is invisible; the app warns about that in the wizard.

## Screen and buzzer commands (host to device)

Used for the **Media Display** role and for custom indicators. All coordinates are character cells.

| Command | Reply | Meaning |
|---|---|---|
| `TC` | `OK` | Clear the screen. |
| `TW <row> <col> <text>` | `OK` | Write ASCII text (rest of the line, at most 40 bytes). Existing text under it is overwritten. |
| `TB <row> <col> <width> <pct>` | `OK` | Draw a horizontal bar `width` cells wide filled to `pct` percent. |
| `TN <page> <name>` | `OK` | Name of page `page` (at most 12 ASCII bytes), shown by indicator 3. Not stored: the app resends the names after every connect. |
| `TL <0-255>` | `OK` | Brightness or backlight. |
| `BZ <hz> <ms>` | `OK` | Play a tone; `hz = 0` is silence. At most 2000 ms. |

Role 1 (deck): the firmware draws `PAGE n/N` plus the page name itself and ignores `TW`/`TB` unless the host
has sent `TC` since the last page change (so a host can take over). Role 2 (media display): the firmware never
draws by itself; it only reports input events, and the host decides everything shown. Rows are redrawn only
when the host sends them, so a host should send changes, not frames.

## Media Display role

The device is a small information panel driven entirely by the app (CPU, memory, volume, now playing, time,
OBS and Discord state). Input is reported with the same events: two encoders and two buttons are enough.

Recommended mapping, implemented by the app and configurable: encoder 0 selects the *page* of information,
encoder 1 selects an *item* on that page, and the two buttons are *back* and *forward* (or select).

## Compatibility rules

- Firmware never rejects an unknown descriptor tag; it ignores it.
- The app never sends a command the hello did not advertise (for example no `TW` when `rows=0`).
- A change that breaks these rules needs protocol 3.

## v2.1 additions

Everything here is backward compatible: a v2.0 app or firmware ignores what it does not know, and the hello
line says what a firmware can do (`sounds=1`, `boot=1`).

### Sounds (`BS`)

`BS <id>` plays a named UI sound on the buzzer and replies `OK` (or `ERR` when there is no buzzer, or UI sounds
are off in the buzzer flags). The host sends these for things it handles itself (moving around a screen); the
firmware plays `click` by itself when the page changes on the device and the buzzer flag asks for it. Hello
says `sounds=1` when a buzzer is configured and the firmware knows `BS`.

| id | name | sound | used for |
|---|---|---|---|
| 1 | click | 2000 Hz, 6 ms | page change |
| 2 | tick | 1500 Hz, 4 ms | moving between options |
| 3 | confirm | one quiet note, 2200 Hz, 35 ms | select / confirm pressed |
| 4 | back | two falling notes: 1600 Hz 25 ms, then 1100 Hz 35 ms | going back a page or level |
| 5 | error | two low buzzes: 300 Hz 80 ms, silence 50 ms, 300 Hz 80 ms | something refused |
| 6 | boot | three rising notes: 1200, 1800, 2400 Hz, 50 ms each | power up |

*Quiet* means as quiet as the hardware allows: a reduced duty cycle (about 10 percent) where the chip has
PWM on the buzzer pin, otherwise the same note shortened to 20 ms. `BS 0` stops a sound in progress.
`BZ <hz> <ms>` keeps working for custom tones.

### Boot logo and "app not found"

Every device with a screen shows the OpenDesk logo for about 2 seconds after power up:

- Graphic screens (OLED, TFT): the bitmap in `firmware/common/opendesk_logo.h` (64x64, or 32x32 on a 32 pixel
  high screen), centred, with the word `OpenDesk` under it when there is room.
- Character LCDs: the word `OpenDesk` centred on the first row, the firmware version on the second.

Then, if no host is present, the screen shows a message instead of the normal content:

| 20x4 | 16x2 | graphic |
|---|---|---|
| `OpenDesk` / `App not found` / `Start OpenDesk on` / `your computer` | `OpenDesk` / `App not found` | same text lines, centred, with a small warning sign |

A **host is present** while the serial port is open with DTR high (the same condition that allows events).
The message disappears the moment a host appears, and normal content (or the page indicator) takes over.

- Role 1 (deck): the message appears only at power up, until a host has been seen once.
- Role 2 (media display): the message also appears whenever the host goes away for more than 3 seconds, because
  the screen would otherwise freeze on old information, and disappears when the host returns.
- A device without a screen does nothing here. The `boot` sound plays with the logo when sounds are on.

### Media Display without keys

A device may have no grid keys at all when its role is exactly 2 (media display, not 3) and it has at least one
encoder. The descriptor then has grid `0, 0` and no keys tag (or an empty one); the only keys are the encoder
push buttons, which are numbered as before (so `keys` in the hello counts just those). Firmware accepts this
configuration in `CC`, and the app's wizard offers it.

Recommended input mapping for such a device, implemented by the app and changeable per input:

| Inputs | Turn | Push |
|---|---|---|
| two encoders | encoder 0 chooses the page, encoder 1 chooses the option | encoder 0: back, encoder 1: select |
| one encoder | chooses the option | select; hold and turn chooses the page; hold for a second goes back |

### Screens

A 20x4 character LCD (for example the Winstar WH2004A, a standard HD44780) is a first class screen: the firmware
must use the 20x4 row addresses (`0x00`, `0x40`, `0x14`, `0x54`) for kinds 4 and 5 with `cols=20`, `rows=4`.
The app reports and draws it as a 20 by 4 text grid like any other.

### Writing a whole profile

Nothing new on the wire: the app writes a whole profile by sending `W` for every slot that changed, then reads
nothing back. A firmware must stay responsive while that burst is written (the Pico flushes flash 300 ms after
the last write; the Pro Micro writes EEPROM immediately and answers `OK` in the meantime).

## v2.2 additions: more than one screen

A device may drive several screens, for example two OLEDs showing different pages of a Media Display. Everything
below is backward compatible: a firmware that predates it simply drives the first screen, and an app talking to an
older firmware never selects another one.

### Descriptor

Tag 9 (*screen*) may appear more than once. The first is **screen 0**, the next **screen 1**, and so on, in the order
they appear. Limits: the Pro Micro drives at most 2 screens, the Pico at most 4. Firmware that does not know how to
drive a screen kind (or has no room for another) ignores that tag, as it always did, and does not count it.

- I2C screens on the same bus need different addresses (two SSD1306 at 0x3C and 0x3D, for example). The Pro Micro has
  one I2C bus (pins 2 and 3). The Pico has two: `i2c0` for SDA/SCL pairs GP0/1, GP4/5, GP8/9, GP12/13, GP16/17,
  GP20/21 and `i2c1` for GP2/3, GP6/7, GP10/11, GP14/15, GP18/19, GP26/27, so two screens with the same address can
  share a Pico if they are on different buses.
- Parallel LCDs and SPI TFTs need their own pins, which must not clash with any other pin in the descriptor.
- A page indicator of kind 3 (*screen*) shows the page on screen 0 only.

### Hello

Two tokens are added; without them the device has one screen (or none, when `cols=0`):

| Token | Meaning |
|---|---|
| `nscr` | Number of screens the device is driving (0 to 4). |
| `scr` | The text cells of every screen, screen 0 first, as `COLSxROWS` separated by commas, for example `scr=16x8,20x4`. The first entry equals `cols` and `rows`. |

### Command

| Command | Reply | Meaning |
|---|---|---|
| `TS <n>` | `OK` or `ERR` | Choose screen `n` (0 based) for the screen commands that follow: `TC`, `TW`, `TB` and `TL`. `ERR` when there is no screen `n`. |

The choice is kept until the next `TS` and is screen 0 after power up and after `CC`. `TN` (page names), `BZ` and
`BS` do not depend on it. The boot logo, the *app not found* message and the show-again-after-host-loss behaviour
(v2.1) apply to **every** screen. A device with one screen answers `OK` to `TS 0` and `ERR` to anything else.

### App behaviour

Each screen of a Media Display shows either **what the controls have navigated to** (the usual interactive page) or a
**fixed page** chosen in the app. Only navigated screens show the selection marker.

## v2.3 additions: button groups, more encoders and sliders

Backward compatible for existing setups: a descriptor with one button group and no layout is unchanged.

- Tags 4 (direct keys) and 5 (matrix) may repeat, up to 4 button groups. Key indices run through the groups in the
  order they appear, then the encoder push buttons. Each group has its own pins.
- Tag 11 (layout): one byte per grid key, `row << 4 | column`, saying where the key sits. Only the app draws it. With
  a layout, or with several groups, the grid of tag 3 only has to be large enough for every key.
- Up to 8 encoders. The Pro Micro takes up to 9 sliders: A0 to A3 and pins 4, 6, 8, 9 and 10.
- The hello adds `groups=4`. The app writes a setup that needs any of the above only to firmware that says so;
  older firmware would read repeated key tags as one.
- `MU 1` stops the board typing its actions (keys, media, text, page changes) while events still arrive; `MU 0`, or
  closing the port, ends it. The hello says `mute=1`.

## v2.4 additions: upside down OLEDs

- Screen kinds 1 to 3 may carry one more byte after `scl`: flags, bit 0 = draw turned 180 degrees. It is written only
  when set, and older firmware ignores it. The hello says `flip=1`. TFTs already have `rotation`; character LCDs
  cannot be turned.

## v2.4: decks of sliders

A descriptor with no grid keys is also accepted when it has at least one slider, whatever its role.

## Setup firmware

`firmware/setup` is a second, small program the app installs while it learns a home built deck's wiring, after which
it puts the normal firmware back. It stores nothing and types nothing. Its hello has `setup=1`; `keys=1 slot=24
slots=0` are there only so the line parses like a deck's.

| Command | Meaning |
|---|---|
| `PB 0` | stop, and forget which pins are analog |
| `PB 1` | watch for pins pulled to ground and analog pins that move |
| `PB 2` | also drive each line low in turn to find keys in a matrix; never a pin whose analog reading has moved |

Events: `Q a 255` (pin `a` connected to ground), `Q a b` (driving `a` low pulls `b` low; with a diode only one way
round), `N pin` (an analog reading moved). Looking stops when DTR drops.

## v2.5: which model a board is

- Tag 12 (model): `range`, `flags`. Range 1 Classic, 2 Live, 3 Live Lite, 4 Mix, 5 Nano. Flags bit 0: Custom, the
  setup has controls that model does not. The app sets the tag when it writes a setup from a model, and recomputes
  Custom at every write. Firmware only reports it.
- The hello adds `model=<range>-<m|p>` (`classic`, `live`, `livelite`, `mix`, `nano`; `m` on a Pro Micro, `p` on a
  Pico), and `custom=1` when the Custom flag is set. A board with no tag says neither; so does older firmware, and the
  app shows both as unknown.
