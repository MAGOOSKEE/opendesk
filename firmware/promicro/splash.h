// Boot logo and "App not found" screens (protocol v2.1). Kept apart from the sketch so the host tests can run the
// same drawing code against a simulated screen (tests/host/display_driver.cpp).
#pragma once
#include "display.h"
#include "opendesk_logo.h"   // a copy of firmware/common/opendesk_logo.h (arduino-cli only sees the sketch folder)

static const char S_OPEN[] PROGMEM = "OpenDesk";
static const char S_FW[] PROGMEM = FW_NAME;
static const char S_NOAPP[] PROGMEM = "App not found";
static const char S_START_A[] PROGMEM = "Start OpenDesk on";   // 17 columns or more
static const char S_YOUR_A[] PROGMEM = "your computer";
static const char S_START_B[] PROGMEM = "Start OpenDesk";      // narrower screens (16 columns)
static const char S_YOUR_B[] PROGMEM = "on your computer";

// A small warning sign (triangle with an exclamation mark), 16x16, same bit layout as the logo.
static const uint8_t PROGMEM WARN_SIGN[32] = {
  0x00, 0x00, 0x01, 0x80, 0x03, 0xC0, 0x02, 0x40, 0x06, 0x60, 0x05, 0xA0, 0x0D, 0xB0, 0x09, 0x90,
  0x19, 0x98, 0x11, 0x88, 0x31, 0x8C, 0x20, 0x04, 0x61, 0x86, 0x41, 0x82, 0xFF, 0xFF, 0x00, 0x00,
};

// Centres a flash string in text row `row`, inside the columns from .. from+width-1 (clipped to the screen).
static void centerP(const Cfg &cfg, uint8_t row, const char *s, uint8_t from, uint8_t width) {
  char t[41];
  if (from >= cfg.scrCols) return;
  if (width > cfg.scrCols - from) width = cfg.scrCols - from;
  uint8_t n = strlen_P(s);
  if (n > width) n = width;
  memcpy_P(t, s, n);
  scrText(cfg, row, from + (width - n) / 2, t, n);
}

static void splashLogo(const Cfg &cfg) {
  scrClear(cfg);
  if (!scrOk) return;
  if (cfg.scrKind <= SCR_SH1106) {
    bool small = cfg.scrKind == SCR_SSD1306_32;  // 32x32 on a 32 pixel high screen, else 64x64; no room for text
    scrBitmap(cfg, small ? OD_LOGO_32 : OD_LOGO_64, small ? 32 : 64, small ? 32 : 64, small ? 48 : 32, 0);
  } else {
    centerP(cfg, 0, S_OPEN, 0, 255);
    if (cfg.scrRows > 1) centerP(cfg, 1, S_FW, 0, 255);
  }
}

static void splashNotFound(const Cfg &cfg) {
  scrClear(cfg);
  if (!scrOk) return;
  bool wide = cfg.scrCols >= 17;
  const char *start = wide ? S_START_A : S_START_B, *your = wide ? S_YOUR_A : S_YOUR_B;
  if (cfg.scrKind <= SCR_SH1106) {
    if (cfg.scrRows >= 8) {   // 128x64: sign on top, four lines below
      scrBitmap(cfg, WARN_SIGN, 16, 16, 56, 0);
      centerP(cfg, 3, S_OPEN, 0, 255); centerP(cfg, 4, S_NOAPP, 0, 255); centerP(cfg, 5, start, 0, 255); centerP(cfg, 6, your, 0, 255);
    } else {                  // 128x32: sign top left, two lines beside it, two below
      scrBitmap(cfg, WARN_SIGN, 16, 16, 0, 0);
      centerP(cfg, 0, S_OPEN, 3, 13); centerP(cfg, 1, S_NOAPP, 3, 13);
      centerP(cfg, 2, start, 0, 255); centerP(cfg, 3, your, 0, 255);
    }
  } else if (cfg.scrRows == 1) {
    centerP(cfg, 0, S_NOAPP, 0, 255);
  } else {
    centerP(cfg, 0, S_OPEN, 0, 255); centerP(cfg, 1, S_NOAPP, 0, 255);
    if (cfg.scrRows >= 4) { centerP(cfg, 2, start, 0, 255); centerP(cfg, 3, your, 0, 255); }
  }
}

