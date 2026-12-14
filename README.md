<p align="center"><img src="assets/brand/opendesk-banner.svg" alt="OpenDesk. One open source app for macro decks and mixers." width="100%"></p>

<div align="center">

**Build your own macro deck or mixer. Set the whole thing up from one app.**

[![Latest release](https://img.shields.io/github/v/release/MAGOOSKEE/opendesk?label=release&color=2f5fb8)](https://github.com/MAGOOSKEE/opendesk/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/MAGOOSKEE/opendesk/total?color=2f5fb8)](https://github.com/MAGOOSKEE/opendesk/releases)
[![Build](https://github.com/MAGOOSKEE/opendesk/actions/workflows/build.yml/badge.svg?branch=main)](https://github.com/MAGOOSKEE/opendesk/actions/workflows/build.yml)
[![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-2f5fb8)](#download)
[![Boards](https://img.shields.io/badge/boards-Pro%20Micro%20%7C%20Pi%20Pico-2f5fb8)](#build-your-deck)
[![License](https://img.shields.io/badge/license-PolyForm%20Noncommercial-lightgrey)](LICENSE)

[Download](https://github.com/MAGOOSKEE/opendesk/releases/latest) ·
[Models](#the-models) ·
[A look around](#a-look-around) ·
[Features](#features) ·
[Build your deck](#build-your-deck) ·
[Plugins](docs/PLUGINS.md)

<img src="docs/images/keys.png" width="100%" alt="The Keys page: a 15 key deck with icons, a selected key and its settings.">

</div>

- **Real keyboard keys.** Shortcuts, media keys and typed text work even when OpenDesk is closed.
- **Your deck remembers.** The key map lives on the board, so it moves between computers with you.
- **No cloud, no account.**

## The models

<p align="center"><img src="docs/images/models.png" width="100%" alt="The OpenDesk models side by side: Classic, Live, Live Lite, Mix and Nano."></p>

Each comes as an **M** (Pro Micro) and a **P** (Raspberry Pi Pico).

| Range | M | P |
|---|---|---|
| Classic | 15 MX keys, 2 knobs, screen | the same |
| Live | 4 knobs, 4 sliders, screen | 4 knobs, 3 sliders, screen |
| Live Lite | Live M without the screen | Live P without the screen |
| Mix | 4 sliders | 3 sliders |
| Nano | 6 MX keys | 6 MX keys |

They have no fixed pinout: choose yours in OpenDesk, then press, turn and move each control, and it learns the wiring.
Or build something of your own and pick **Custom**.

## A look around

<table>
  <tr>
    <td width="50%"><img src="docs/images/home.png" alt="The Home page with a connected deck."></td>
    <td width="50%"><img src="docs/images/picker.png" alt="The What are you building? window with every model."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Home</b>: your decks at a glance</sub></td>
    <td align="center"><sub><b>Create New +</b>: pick a model, or go custom</sub></td>
  </tr>
  <tr>
    <td><img src="docs/images/detect.png" alt="Learning the wiring: keys light up as they are pressed."></td>
    <td><img src="docs/images/devices.png" alt="The Devices page with a deck's wiring and tools."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Press to learn</b>: no pin numbers to type</sub></td>
    <td align="center"><sub><b>Devices</b>: wiring, screen, firmware</sub></td>
  </tr>
  <tr>
    <td><img src="docs/images/test.png" alt="Test and calibrate: keys, encoders and sliders with their response curves."></td>
    <td><img src="docs/images/plugins.png" alt="The Plugins page."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Test and calibrate</b>: see every control move</sub></td>
    <td align="center"><sub><b>Plugins</b>: add your own actions</sub></td>
  </tr>
</table>

## Download

| Platform | Get | Notes |
|---|---|---|
| **Windows** | [`setup.exe` or `.zip`](https://github.com/MAGOOSKEE/opendesk/releases/latest) | Tested. The installer is per user (no administrator prompt) and not signed. |
| **Linux** x86_64 | [`.tar.gz`](https://github.com/MAGOOSKEE/opendesk/releases/latest) | Copy `70-opendesk.rules` to `/etc/udev/rules.d/` so you can open the serial port. The tray icon needs GTK 3 and AppIndicator. |
| **macOS** universal | [`.zip`](https://github.com/MAGOOSKEE/opendesk/releases/latest) | Not signed: right click, Open the first time. |

**Updates.** OpenDesk asks GitHub once a day whether there is a newer version and tells you on the Home page. Nothing is
installed until you choose **Update**. A copy installed with the Windows setup program downloads the new one, checks it
against the digest GitHub publishes, installs it and opens again; other copies are sent to the release page. Turn the
daily check off under **Options > About**.

## Features

<details>
<summary><b>Keys, pages and icons</b></summary>

- Several decks at once, each with its own name, pages, labels and PC actions.
- Edit a whole profile, then **Save all** to the deck at once; **Discard** puts everything back.
- Key icons: 248 Material icons or your own picture, with colors, gradient, border, size and a short badge. A key that
  launches an application shows that application's own icon.
- Printable keycap labels.

</details>

<details>
<summary><b>Actions</b></summary>

- While OpenDesk sits in the tray: open programs, folders and links, lock or sleep the computer.
- Control **OBS**, **Discord**, an **Elgato Key Light**, **Home Assistant** and **Philips Hue**.
- Your own, from [plugins](docs/PLUGINS.md).

</details>

<details>
<summary><b>Knobs and sliders</b></summary>

- Encoders nudge volumes (system, an OBS input, Discord) or drive an interactive screen.
- Sliders set system volume, an OBS input's volume, or Discord's speaker or microphone volume.
- Every one can be limited to a range and given a logarithmic (audio taper) feel; sliders can be taught their shape.
- A change shows on the deck's screen, on the monitor, or both.

</details>

<details>
<summary><b>Screens</b></summary>

- SSD1306 and SH1106 OLEDs, HD44780 16x2 and 20x4 (WH2004A) and more, with a boot logo, an "App not found" message and
  sounds on the buzzer. OLEDs can be drawn upside down.
- A **Media Display** (a deck that is mostly a screen) needs no keys, only one or two encoders.
- **Editable screen pages** with a virtual screen that shows exactly what the deck's screen shows: text, system monitor
  lines (CPU, memory, GPU), the clock, OBS status and action lines.
- More than one screen per device: two on a Pro Micro, four on a Pico.

</details>

## Build your deck

Wire the board and choose **Devices > Create New +** in OpenDesk. A brand new board gets the firmware there: first
double-tap a Pro Micro's reset button, or hold BOOTSEL while plugging in a Pico. The firmware is bundled (see
[`firmware/bin`](firmware/bin/README.md)) and can be updated from the app.

<details>
<summary><b>By hand: the original 15 key Pro Micro firmware</b></summary>

Each key is wired between a pin and GND, pin order in [`firmware/deck/deck.ino`](firmware/deck/deck.ino) (`PINS`).

```
arduino-cli core install arduino:avr
arduino-cli lib install "HID-Project"
arduino-cli compile --fqbn arduino:avr:leonardo --build-property build.vid=0x1B4F --build-property build.pid=0x9206 --build-property 'build.usb_product="OpenDesk"' --output-dir build firmware/deck
arduino-cli upload -p <port> --fqbn arduino:avr:leonardo --input-dir build
```

The factory map is F13 to F24 on keys 1 to 12 and play/pause, previous, next on keys 13 to 15. Flashing replaces
whatever firmware was on the board; it cannot be read back.

</details>

## Connecting your apps

<details>
<summary><b>OBS</b></summary>

In OBS open **Tools > WebSocket Server Settings** and enable the server, then enter the port and password in OpenDesk
under **Integrations**. In a key's **Action** dropdown choose **OBS Studio** and pick what it does.

</details>

<details>
<summary><b>Discord</b></summary>

**Direct (recommended).** Keys can mute and deafen and show the live state, even when you change it in Discord itself.
Setup, once:

1. Open <https://discord.com/developers/applications> and create an application (free, any name).
2. Under **OAuth2**, add `http://localhost` as a redirect.
3. Copy the **Client ID** and **Client Secret** into OpenDesk under **Integrations > Discord** and click
   **Save and connect**. Discord asks you to approve OpenDesk once.
4. In a key's **Action** dropdown choose **Discord**, then Mute / unmute or Deafen / undeafen.

The Client Secret and the login token are stored in your OpenDesk settings folder on your computer only. OpenDesk talks
to the Discord app on the same machine and to `discord.com` once to exchange the approval for a token. Discord must be
running.

**No setup.** In Discord open **Settings > Keybinds**, assign Toggle Mute and Toggle Deafen to F13 and F14, then give
two keys those shortcuts.

</details>

<details>
<summary><b>Lights and smart home</b></summary>

Under **Integrations**:

- **Key Light**: enter the light's address (Elgato Control Center or your router shows it). It talks to the light on your
  own network; no account.
- **Home Assistant**: enter its address and a long-lived access token (profile, Security). Keys can toggle or turn on and
  off an entity, activate a scene, run a script, or call any service.
- **Hue**: enter the bridge's address, press its round button and choose Pair. Keys name a light, or a room as
  `group:Living room`.

Addresses are kept in your OpenDesk settings. Tokens and the Hue login are left out of exported backups.

</details>

<details>
<summary><b>Plugins</b></summary>

A folder with a `plugin.json` that runs a program or calls a web address for a key, a dial or a slider. Add it under
**Integrations > Plugins**. See [docs/PLUGINS.md](docs/PLUGINS.md).

</details>

## Status

Early. Built and tested on **Windows 10/11 with a Pro Micro (ATmega32U4) deck** and a Raspberry Pi Pico with a screen.
The Key Light, Home Assistant and Hue integrations are tested against mock servers only, more than one screen has not
been tried on real hardware, and macOS and Linux builds come from CI and are **untested on real hardware**. See the
[release notes](https://github.com/MAGOOSKEE/opendesk/releases/latest) for what is new and not yet tried.

## Build from source

Needs Rust (stable). On Linux install `libxkbcommon-dev libwayland-dev libfontconfig1-dev libgtk-3-dev libayatana-appindicator3-dev libxdo-dev`.

```
cargo run -p opendesk
```

The Windows installer needs [Inno Setup](https://jrsoftware.org/isinfo.php) 6.3 or newer and Python; it lands in `dist`:

```
powershell -ExecutionPolicy Bypass -File scripts\build_installer.ps1
```

The device protocol is in [`docs/PROTOCOL-v2.md`](docs/PROTOCOL-v2.md) (v1, `docs/PROTOCOL.md`, is still supported).
Firmware is in `firmware/promicro`, `firmware/pico` and `firmware/setup`.

Key icons are Google's Material Symbols (Apache-2.0), embedded at build time: see `assets/icons/README.md`. Logo and app
icons are in `assets/brand`; `python scripts/gen_icons.py` regenerates the raster icons from the SVG (needs Pillow).

## Roadmap

- Hold-to-repeat and acceleration for encoder volume, and named profiles with per-app switching.
- More Media Display pages (now playing, per-app volume).
- More Discord controls (push to talk, voice channel and volume), Spotify, Twitch, multi-actions.
- Signed builds.

## License

[PolyForm Noncommercial 1.0.0](LICENSE). Free for personal and other non-commercial use. What OpenDesk includes from
others, and their licences, is in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). The interface is made with
[Slint](https://slint.dev).
