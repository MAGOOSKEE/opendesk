<p align="center"><img src="assets/brand/opendesk-wordmark-dark.svg" alt="OpenDesk" width="420"></p>

One open source app for macro decks and mixers on Windows, macOS and Linux. Build the hardware, flash it,
and set every key from a desktop app. No cloud, no account.

- Keys are real USB keyboard keys, so shortcuts, media keys and typed text work even when OpenDesk is closed.
- **PC actions** run while OpenDesk sits in the tray: open programs, folders and links, and control **OBS**.
- The key map lives on the device itself, so you can move the deck between computers.
- Several decks at once, each with its own name, pages, labels and PC actions.
- Pages, rotary encoders and sliders, on a Pro Micro or a Raspberry Pi Pico (see `docs/PROTOCOL-v2.md`).
- Key icons: pick from 248 Material icons or import your own picture, with colors, gradient, border and size. A key that launches an application shows that application's own icon (Windows: the shell icon; macOS: the app bundle's icon; Linux: the icon of its desktop entry from your icon theme).
- Encoders can nudge volumes (system, an OBS input, Discord) or drive an interactive screen (choose page and option, back, select); any key can do the same with a Screen action.
- Sliders control system volume, an OBS input's volume, or Discord's speaker or microphone volume.

## Status

Early. Everything here was built and tested on **Windows 10/11 with a Pro Micro (ATmega32U4) deck of 15 keys**.
macOS and Linux builds come from CI and are **untested on real hardware**.

| Platform | Download | Notes |
|---|---|---|
| Windows | `OpenDesk-<version>-windows-x86_64.zip` | Tested. |
| Linux x86_64 | `OpenDesk-<version>-linux-x86_64.tar.gz` | Copy `70-opendesk.rules` to `/etc/udev/rules.d/` so you can open the serial port. The tray icon needs GTK 3 and AppIndicator. |
| macOS | `OpenDesk-<version>-macos-universal.zip` | Not signed: right click, Open the first time. |

## Build the deck

Hardware: a Pro Micro (5 V, 16 MHz) with each key wired between a pin and GND. The pin order is in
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
OpenDesk under **Integrations**. Give a key the **PC** action and pick what it does.

## Discord

Two ways:

**Direct (recommended).** Keys can mute and deafen and show the live state (Mic muted, Mic live, ...), even when
you change it in Discord itself. Setup, once:

1. Open <https://discord.com/developers/applications> and create an application (free, any name).
2. Under **OAuth2**, add `http://localhost` as a redirect.
3. Copy the **Client ID** and **Client Secret** into OpenDesk under **Integrations > Discord** and click
   **Save and connect**. Discord asks you to approve OpenDesk once.
4. Give a key the **PC** action **Discord: mute / unmute** or **Discord: deafen / undeafen**.

The Client Secret and the login token are stored in your OpenDesk settings folder on your computer only.
OpenDesk talks to the Discord app on the same machine (the same local channel Rich Presence uses) and to
`discord.com` once to exchange the approval for a token. Discord must be running.

**No setup.** In Discord open **Settings > Keybinds**, assign Toggle Mute and Toggle Deafen to F13 and F14, then
give two keys those shortcuts.

## Build from source

Needs Rust (stable). On Linux install `libxkbcommon-dev libwayland-dev libfontconfig1-dev libgtk-3-dev libayatana-appindicator3-dev libxdo-dev`.

```
cargo run -p opendesk
```

The device protocol is in [`docs/PROTOCOL-v2.md`](docs/PROTOCOL-v2.md) (v1, `docs/PROTOCOL.md`, is still supported). Firmware is in `firmware/promicro` and `firmware/pico`.

Key icons are Google's Material Symbols (Apache-2.0), embedded at build time: see `assets/icons/README.md`. Logo and app icons are in `assets/brand`; `python scripts/gen_icons.py` regenerates the raster icons from the SVG (needs Pillow).

## Roadmap

- Setup wizard: describe a custom deck (size, matrix or direct wiring, encoders, sliders, LEDs or a screen for
  pages) and write it to the board from the app, with firmware flashing built in.
- Icon text overlays.
- More Media Display pages (now playing, per-app volume).
- Hold-to-repeat and acceleration for encoder volume, and per-app profile switching.
- Profiles and per-app profile switching.
- More Discord controls (push to talk, voice channel and volume).
- Installer and signed builds.

## License

[PolyForm Noncommercial 1.0.0](LICENSE). Free for personal and other non-commercial use.
