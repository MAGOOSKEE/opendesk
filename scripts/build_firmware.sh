#!/usr/bin/env bash
# Builds the firmware the app installs and puts it in firmware/bin. Needs arduino-cli with the
# arduino:avr and rp2040:rp2040 cores and the libraries listed in each firmware folder's README.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

arduino-cli compile --fqbn arduino:avr:leonardo \
  --build-property build.vid=0x1B4F --build-property build.pid=0x9206 \
  --build-property 'build.usb_product="OpenDesk"' \
  --build-path "$tmp/pm" firmware/promicro
cp "$tmp/pm/promicro.ino.hex" firmware/bin/promicro-v2.hex

arduino-cli compile --fqbn rp2040:rp2040:rpipico:usbstack=tinyusb --build-path "$tmp/pico" firmware/pico
cp "$tmp/pico/pico.ino.uf2" firmware/bin/pico-v2.uf2
# The setup firmware: installed only while a home built deck's wiring is being found.
arduino-cli compile --fqbn arduino:avr:leonardo \
  --build-property build.vid=0x1B4F --build-property build.pid=0x9206 \
  --build-property 'build.usb_product="OpenDesk Setup"' \
  --build-path "$tmp/pm-setup" firmware/setup
cp "$tmp/pm-setup/setup.ino.hex" firmware/bin/promicro-setup.hex

arduino-cli compile --fqbn rp2040:rp2040:rpipico --build-path "$tmp/pico-setup" firmware/setup
cp "$tmp/pico-setup/setup.ino.uf2" firmware/bin/pico-setup.uf2
echo "Built firmware/bin: promicro-v2.hex, pico-v2.uf2, promicro-setup.hex, pico-setup.uf2"
