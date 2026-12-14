<p align="center"><img src="assets/brand/opendesk-banner.svg" alt="OpenDesk. One open source app for macro decks and mixers." width="100%"></p>

One open source app for macro decks and mixers on Windows, macOS and Linux. Build the hardware, flash it,
and set every key from a desktop app. No cloud, no account.

- Keys are real USB keyboard keys, so shortcuts, media keys and typed text work even when OpenDesk is closed.
- **Actions** run while OpenDesk sits in the tray: open programs, folders and links, lock or sleep the computer, and
  control **OBS**, **Discord**, an **Elgato Key Light**, **Home Assistant** and **Philips Hue**. Each has its own
  section in the key editor's Action dropdown.
- The key map lives on the device itself, so you can move the deck between computers.
- Several decks at once, each with its own name, pages, labels and PC actions.
- Pages, rotary encoders and sliders, on a Pro Micro or a Raspberry Pi Pico (see `docs/PROTOCOL-v2.md`).
- Key icons: pick from 248 Material icons or import your own picture, with colors, gradient, border and size. A key that launches an application shows that application's own icon (Windows: the shell icon; macOS: the app bundle's icon; Linux: the icon of its desktop entry from your icon theme).
- Encoders can nudge volumes (system, an OBS input, Discord) or drive an interactive screen (choose page and option, back, select); any key can do the same with a Screen action.
- Sliders control system volume, an OBS input's volume, or Discord's speaker or microphone volume. Every slider and
  encoder can be limited to a range and given a logarithmic (audio taper) feel.
- Edit a whole profile, then **Save all** to the deck at once; **Discard** puts everything back.
- Turning a knob that changes a value (volume and so on) shows it on the deck's screen, on the monitor, or both, as set
  on the **Options** page. With no screen connected it appears on the monitor.
- A **Media Display** (a deck that is mostly a screen) needs no keys: one encoder (turn for options, push to select,
  hold and turn for pages) or two encoders with buttons. Screens: SSD1306/SH1106 OLED, HD44780 16x2, 20x4 (WH2004A) and
  more, with a boot logo, an "App not found" message when OpenDesk is not running, and click, tick, confirm and back
  sounds on the buzzer. Page lights can show only the current page or fill up like a progress bar.
- **Editable screen pages** with a **virtual screen** that shows exactly what the deck's screen shows, using the
  firmware's own font and pixel layout (OLED 8 x 8 pixel cells; LCD 5 x 8 dot cells). Pages hold text, **System monitor** lines (CPU, memory or GPU
  load as a value, a bar or both), the clock, OBS status and action lines. GPU load comes from `nvidia-smi`, the Windows
  GPU counters (AMD and Intel), Linux sysfs or macOS `ioreg`. The first page is Home: knobs keep their jobs there and on pages with
  nothing to select; on a page with lines to select, the screen takes the knobs (turn to choose, push to run).
- **More than one screen on a device** (protocol v2.2): for example an OLED and a 20x4 LCD. Add screens on the Devices
  page; each screen either follows the controls or always shows a page of its own, and the virtual screen draws each
  at its own size and type. A Pro Micro drives two screens, a Pico four.
- Key icons can carry a short **badge text** (a number, for example).
- **Firmware updates from the app:** Devices page, Update firmware (Pro Micro over its bootloader, Pico as a UF2 copy).

## Status

Early. Everything here was built and tested on **Windows 10/11 with a Pro Micro (ATmega32U4) deck of 15 keys** and a
Raspberry Pi Pico with a screen; firmware updates from the app have been run on both boards. The Key Light, Home
Assistant and Hue integrations are tested against mock servers only, and more than one screen has not been tried on
real hardware.
macOS and Linux builds come from CI and are **untested on real hardware**.

| Platform | Download | Notes |
|---|---|---|
| Windows | `OpenDesk-<version>-windows-x86_64-setup.exe` or `.zip` | Tested. The installer is per user (no administrator prompt) and not signed. |
| Linux x86_64 | `OpenDesk-<version>-linux-x86_64.tar.gz` | Copy `70-opendesk.rules` to `/etc/udev/rules.d/` so you can open the serial port. The tray icon needs GTK 3 and AppIndicator. |
| macOS | `OpenDesk-<version>-macos-universal.zip` | Not signed: right click, Open the first time. |

## Updates

OpenDesk asks GitHub once a day whether there is a newer version, and tells you on the Home page. Nothing is installed
until you choose **Update**. A copy installed with the Windows setup program downloads the new one, checks it against
the digest GitHub publishes, installs it and opens again; other copies are sent to the release page. Turn the daily
check off under **Options > About**.

## Build the deck

The easy way: wire the board and choose **Devices > Create New +** in OpenDesk. A brand new board gets the firmware
there: double-tap a Pro Micro's reset button, or hold BOOTSEL while plugging in a Pico, first. The firmware is bundled;
see [`firmware/bin`](firmware/bin/README.md). Pick a model, or Custom to describe the keys, encoders, sliders, lights,
screen and buzzer yourself.

By hand, the original 15-key Pro Micro firmware: each key wired between a pin and GND, pin order in
[`firmware/deck/deck.ino`](firmware/deck/deck.ino) (`PINS`).

```
arduino-cli core install arduino:avr
arduino-cli lib install "HID-Project"
arduino-cli compile --fqbn arduino:avr:leonardo --build-property build.vid=0x1B4F --build-property build.pid=0x9206 --build-property 'build.usb_product="OpenDesk"' --output-dir build firmware/deck
arduino-cli upload -p <port> --fqbn arduino:avr:leonardo --input-dir build
```

The factory map is F13 to F24 on keys 1 to 12 and play/pause, previous, next on keys 13 to 15. Flashing
replaces whatever firmware was on the board; it cannot be read back.

## OBS

In OBS open **Tools > WebSocket Server Settings** and enable the server, then enter the port and password in
OpenDesk under **Integrations**. In a key's **Action** dropdown choose **OBS Studio** and pick what it does.

## Discord

Two ways:

**Direct (recommended).** Keys can mute and deafen and show the live state (Mic muted, Mic live, ...), even when
you change it in Discord itself. Setup, once:

1. Open <https://discord.com/developers/applications> and create an application (free, any name).
2. Under **OAuth2**, add `http://localhost` as a redirect.
3. Copy the **Client ID** and **Client Secret** into OpenDesk under **Integrations > Discord** and click
   **Save and connect**. Discord asks you to approve OpenDesk once.
4. In a key's **Action** dropdown choose **Discord**, then Mute / unmute or Deafen / undeafen.

The Client Secret and the login token are stored in your OpenDesk settings folder on your computer only.
OpenDesk talks to the Discord app on the same machine (the same local channel Rich Presence uses) and to
`discord.com` once to exchange the approval for a token. Discord must be running.

**No setup.** In Discord open **Settings > Keybinds**, assign Toggle Mute and Toggle Deafen to F13 and F14, then
give two keys those shortcuts.

## The OpenDesk models

Each comes as an M (Pro Micro) and a P (Raspberry Pi Pico).

| Range | M | P |
|---|---|---|
| Classic | 15 MX keys, 2 knobs, screen | the same |
| Live | 4 knobs, 4 sliders, screen | 4 knobs, 3 sliders, screen |
| Live Lite | Live M without the screen | Live P without the screen |
| Mix | 4 sliders | 3 sliders |
| Nano | 6 MX keys | 6 MX keys |

They have no fixed pinout. Under Devices, **Create New +**, choose yours, then press, turn and move each control and
OpenDesk learns the wiring. It installs a small setup firmware for this and puts the normal one back afterwards.

## Plugins

Write your own integrations: a folder with a `plugin.json` that runs a program or calls a web address for a key, a dial
or a slider. Add them under Integrations, Plugins. See [docs/PLUGINS.md](docs/PLUGINS.md).

## Lights and smart home

Under **Integrations**:

- **Key Light**: enter the light's address (Elgato Control Center or your router shows it). Keys can turn it on and
  off and change brightness and warmth. It talks to the light on your own network; no account.
- **Home Assistant**: enter its address and a long-lived access token (profile, Security). Keys can toggle or turn on
  and off an entity, activate a scene, run a script, or call any service.
- **Hue**: enter the bridge's address, press its round button and choose Pair. Keys name a light, or a room as
  `group:Living room`.

Addresses are kept in your OpenDesk settings. Tokens and the Hue login are left out of exported backups.

## Build from source

Needs Rust (stable). On Linux install `libxkbcommon-dev libwayland-dev libfontconfig1-dev libgtk-3-dev libayatana-appindicator3-dev libxdo-dev`.

```
cargo run -p opendesk
```

The Windows installer needs [Inno Setup](https://jrsoftware.org/isinfo.php) 6.3 or newer and Python; it lands in `dist`:

```
powershell -ExecutionPolicy Bypass -File scripts\build_installer.ps1
```

The device protocol is in [`docs/PROTOCOL-v2.md`](docs/PROTOCOL-v2.md) (v1, `docs/PROTOCOL.md`, is still supported). Firmware is in `firmware/promicro` and `firmware/pico`.

Key icons are Google's Material Symbols (Apache-2.0), embedded at build time: see `assets/icons/README.md`. Logo and app icons are in `assets/brand`; `python scripts/gen_icons.py` regenerates the raster icons from the SVG (needs Pillow).

## Roadmap

- Hold-to-repeat and acceleration for encoder volume, and named profiles with per-app switching.
- More Media Display pages (now playing, per-app volume).
- More Discord controls (push to talk, voice channel and volume), Spotify, Twitch, multi-actions.
- Signed builds.

## License

[PolyForm Noncommercial 1.0.0](LICENSE). Free for personal and other non-commercial use. What OpenDesk includes from
others, and their licences, is in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). The interface is made with
[Slint](https://slint.dev).
