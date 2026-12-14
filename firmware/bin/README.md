# Bundled firmware

OpenDesk embeds these files, so a release needs no extra downloads. The `-v2` pair is what **Update firmware** on the
Devices page installs. The `-setup` pair is on a board only while **Deck styles** learns its wiring.

| File | For | Built from | Installed by |
| --- | --- | --- | --- |
| `promicro-v2.hex` | Pro Micro (ATmega32U4, Caterina bootloader, USB 1B4F:9206) | `firmware/promicro` | 1200 baud touch, then the AVR109 protocol, read back and checked |
| `pico-v2.uf2` | Raspberry Pi Pico (RP2040) | `firmware/pico` | 1200 baud touch (or BOOTSEL), then the UF2 file is copied to the drive |
| `promicro-setup.hex` | Pro Micro | `firmware/setup` | as above |
| `pico-setup.uf2` | Pico | `firmware/setup` | as above |

The `-v2` files are firmware version **2.5** (see `docs/PROTOCOL-v2.md`). They hold the program only, not a bootloader, so a
failed update never leaves a board that cannot be recovered: the bootloader stays in place.

## Rebuilding

```bash
scripts/build_firmware.sh
```

needs `arduino-cli` with the `arduino:avr` and `rp2040:rp2040` cores and the libraries named in the README of each
firmware folder. Commit the changed files together with the source change that caused them, and raise
`flasher::BUNDLED` in `crates/app/src/flasher.rs` when the version changes.

The app's tests check that the hex file parses, fits below the bootloader (28 KiB) and starts with a reset vector,
and that the UF2 file is made of well formed blocks.
