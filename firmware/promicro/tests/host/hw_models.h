// Simulated screen controllers shared by the host test drivers: an HD44780 character LCD and an SSD1306 / SH1106 OLED.
#pragma once
#include <stdint.h>
#include <string.h>
#include <string>

// ---- simulated HD44780 ----
struct Lcd {
  int cols = 0, rows = 0;
  uint8_t ddram[128];
  uint8_t cgramAddr = 0;
  bool cgMode = false, fourBit = false, haveHigh = false;
  uint8_t high = 0, addr = 0;
  uint8_t phys[4] = {0, 0x40, 0, 0};
  bool seenDisplayOn = false;
  void setGeometry(int c, int r) {
    cols = c;
    rows = r;
    fourBit = haveHigh = cgMode = false;
    memset(ddram, ' ', sizeof(ddram));
    // Physical row start addresses of real modules (datasheet, WH2004A): they do not depend on the firmware.
    if (r == 4 && c == 20) { phys[2] = 0x14; phys[3] = 0x54; }
    else if (r == 4 && c == 16) { phys[2] = 0x10; phys[3] = 0x50; }
  }
  void exec(int rs, uint8_t v) {
    if (!rs) {
      if (v == 0x01) { memset(ddram, ' ', sizeof(ddram)); addr = 0; cgMode = false; }
      else if (v == 0x02) { addr = 0; cgMode = false; }
      else if (v == 0x0C) seenDisplayOn = true;
      else if ((v & 0xC0) == 0x40) { cgMode = true; cgramAddr = v & 0x3F; }
      else if (v & 0x80) { cgMode = false; addr = v & 0x7F; }
    } else if (cgMode) {
      cgramAddr = (cgramAddr + 1) & 0x3F;
    } else {
      ddram[addr & 0x7F] = v;
      addr = (addr + 1) & 0x7F;
    }
  }
  void latch(int rs, uint8_t nib) {
    if (!fourBit) { if (nib == 2) fourBit = true; return; }  // 3,3,3 = 8 bit function sets, 2 = switch to 4 bit
    if (!haveHigh) { high = nib; haveHigh = true; return; }
    haveHigh = false;
    exec(rs, (high << 4) | nib);
  }
  std::string row(int r) const {
    std::string s;
    for (int c = 0; c < cols; c++) {
      uint8_t ch = ddram[(phys[r] + c) & 0x7F];
      s += ch == 0 ? '#' : (char)ch;
    }
    return s;
  }
};

// ---- simulated SSD1306 / SH1106 ----
struct Oled {
  uint8_t fb[8][132];
  uint8_t page = 0, col = 0;
  Oled() { memset(fb, 0, sizeof(fb)); }
};

