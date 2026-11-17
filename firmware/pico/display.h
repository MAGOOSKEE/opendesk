// Screens and the WS2812 indicator, all driven from core 1 so that drawing can never stall input scanning on core 0.
// Core 0 only ever calls dq*(): it puts an operation into a lock free ring buffer and returns. Core 1 (loop1) takes
// operations out and talks to the hardware. Every screen is a grid of 8x8 pixel character cells (see PROTOCOL-v2.md).
//
// Drivers: SSD1306 / SH1106 OLEDs (own code, no frame buffer), HD44780 via PCF8574 or 4 bit parallel (own code),
// ST7789 / ILI9341 / ST7735 TFTs (Adafruit libraries, used when installed: see config.h).
#pragma once
#include <Wire.h>
#include <SPI.h>
#include <hardware/sync.h>
#include "config.h"
#include "font.h"
#include "layout.h"
#include "ws2812.h"
#include "../common/opendesk_logo.h"

#define HAVE_TFT (HAVE_ST7789 || HAVE_ILI9341 || HAVE_ST7735)
#if HAVE_ST7789
#include <Adafruit_ST7789.h>
#endif
#if HAVE_ILI9341
#include <Adafruit_ILI9341.h>
#endif
#if HAVE_ST7735
#include <Adafruit_ST7735.h>
#endif

// ---- operation queue: core 0 produces, core 1 consumes ----

enum { OP_CLEAR = 1, OP_TEXT, OP_BAR, OP_LEVEL, OP_STRIP, OP_NOAPP };

struct DispOp {
  uint8_t op, a, b, c, d;
  char t[41];
};

#define DQ_N 64
static DispOp dq[DQ_N];
static volatile uint8_t dqHead = 0, dqTail = 0;

static bool dqPush(const DispOp &o) {
  uint8_t next = (dqHead + 1) % DQ_N;
  for (uint8_t spin = 0; next == dqTail; spin++) {   // full: give core 1 up to ~2 ms, then drop the operation
    if (spin == 20) return false;
    busy_wait_us(100);
  }
  dq[dqHead] = o;
  __dmb();
  dqHead = next;
  return true;
}

static bool dqPop(DispOp &o) {
  if (dqTail == dqHead) return false;
  o = dq[dqTail];
  __dmb();
  dqTail = (dqTail + 1) % DQ_N;
  return true;
}

// The operation at the head of the queue, without taking it out (core 1 only).
static uint8_t dqPeekOp() { return dqTail == dqHead ? 0 : dq[dqTail].op; }

static void dqClear() { DispOp o; o.op = OP_CLEAR; dqPush(o); }
static void dqText(uint8_t row, uint8_t col, const char *s, uint8_t n) {
  DispOp o;
  o.op = OP_TEXT; o.a = row; o.b = col;
  if (n > 40) n = 40;
  o.c = n;
  memcpy(o.t, s, n);
  dqPush(o);
}
static void dqBar(uint8_t row, uint8_t col, uint8_t w, uint8_t pct) {
  DispOp o; o.op = OP_BAR; o.a = row; o.b = col; o.c = w; o.d = pct; dqPush(o);
}
static void dqLevel(uint8_t v) { DispOp o; o.op = OP_LEVEL; o.a = v; dqPush(o); }
static void dqStrip(uint8_t lit, uint8_t level, uint8_t fill) { DispOp o; o.op = OP_STRIP; o.a = lit; o.b = level; o.c = fill; dqPush(o); }
static void dqNoApp() { DispOp o; o.op = OP_NOAPP; dqPush(o); }

// ---- everything below runs on core 1 only ----

static bool scrOk = false;           // the screen answered at boot
static uint8_t lcdBacklight = 0x08;  // PCF8574 bit 3
static TwoWire *wire = NULL;

static bool i2cBegin(const Cfg &c, uint32_t hz) {
  wire = c.scrBus ? &Wire1 : &Wire;
  wire->setSDA(c.scrSda);
  wire->setSCL(c.scrScl);
  wire->setClock(hz);
  wire->begin();
  return true;
}

static bool i2cSend(uint8_t addr, const uint8_t *buf, uint16_t n) {
  wire->beginTransmission(addr);
  wire->write(buf, n);
  return wire->endTransmission() == 0;
}

// ---- OLED: SSD1306 128x64 / 128x32 and SH1106 128x64 ----

static const uint8_t OLED_INIT_64[] = {0xAE, 0xD5, 0x80, 0xA8, 0x3F, 0xD3, 0x00, 0x40, 0x8D, 0x14, 0x20, 0x02, 0xA1, 0xC8, 0xDA, 0x12, 0x81, 0xCF, 0xD9, 0xF1, 0xDB, 0x40, 0xA4, 0xA6, 0xAF};
static const uint8_t OLED_INIT_32[] = {0xAE, 0xD5, 0x80, 0xA8, 0x1F, 0xD3, 0x00, 0x40, 0x8D, 0x14, 0x20, 0x02, 0xA1, 0xC8, 0xDA, 0x02, 0x81, 0x8F, 0xD9, 0xF1, 0xDB, 0x40, 0xA4, 0xA6, 0xAF};
static const uint8_t OLED_INIT_SH[] = {0xAE, 0xD5, 0x80, 0xA8, 0x3F, 0xD3, 0x00, 0x40, 0xAD, 0x8B, 0xA1, 0xC8, 0xDA, 0x12, 0x81, 0xCF, 0xD9, 0xF1, 0xDB, 0x40, 0xA4, 0xA6, 0xAF};

static void oledCmd(const Cfg &c, uint8_t a, int16_t b = -1) {
  uint8_t buf[3] = {0x00, a, (uint8_t)b};
  i2cSend(c.scrAddr, buf, b >= 0 ? 3 : 2);
}

static void oledPos(const Cfg &c, uint8_t page, uint8_t col) {
  if (c.scrKind == SCR_SH1106) col += 2;  // the SH1106 RAM is 132 wide, the panel shows columns 2..129
  uint8_t buf[4] = {0x00, (uint8_t)(0xB0 | page), (uint8_t)(col & 0x0F), (uint8_t)(0x10 | (col >> 4))};
  i2cSend(c.scrAddr, buf, 4);
}

static void oledBegin(const Cfg &c) {
  const uint8_t *seq = c.scrKind == SCR_SSD1306_32 ? OLED_INIT_32 : c.scrKind == SCR_SH1106 ? OLED_INIT_SH : OLED_INIT_64;
  uint8_t n = c.scrKind == SCR_SSD1306_32 ? sizeof(OLED_INIT_32) : c.scrKind == SCR_SH1106 ? sizeof(OLED_INIT_SH) : sizeof(OLED_INIT_64);
  uint8_t buf[1 + sizeof(OLED_INIT_64)];
  buf[0] = 0x00;
  memcpy(buf + 1, seq, n);
  scrOk = i2cSend(c.scrAddr, buf, 1 + n);
}

// Streams `n` data bytes (page addressing mode: the column pointer advances by itself) in chunks.
static void oledData(const Cfg &c, const uint8_t *d, uint16_t n) {
  uint8_t buf[65];
  buf[0] = 0x40;
  while (n) {
    uint8_t k = n > 64 ? 64 : n;
    memcpy(buf + 1, d, k);
    i2cSend(c.scrAddr, buf, 1 + k);
    d += k;
    n -= k;
  }
}

static void oledClear(const Cfg &c) {
  uint8_t zero[128] = {0};
  for (uint8_t p = 0; p < c.scrRows; p++) {
    oledPos(c, p, 0);
    oledData(c, zero, 128);
  }
}

static void oledText(const Cfg &c, uint8_t row, uint8_t col, const char *s, uint8_t n) {
  uint8_t px[40 * 8];
  uint16_t o = 0;
  for (uint8_t i = 0; i < n; i++) {
    uint8_t ch = (uint8_t)s[i];
    if (ch < 0x20 || ch > 0x7E) ch = 0x20;
    const uint8_t *g = FONT5X7 + (ch - 0x20) * 5;
    px[o++] = 0;
    for (uint8_t k = 0; k < 5; k++) px[o++] = g[k];
    px[o++] = 0;
    px[o++] = 0;
  }
  oledPos(c, row, col * 8);
  oledData(c, px, o);
}

static void oledBar(const Cfg &c, uint8_t row, uint8_t col, uint8_t w, uint8_t pct) {
  uint8_t px[40 * 8];
  uint16_t total = (uint16_t)w * 8;
  uint16_t filled = (uint16_t)((uint32_t)total * pct / 100);
  for (uint16_t i = 0; i < total; i++) px[i] = (i == 0 || i == total - 1 || i < filled) ? 0x7E : 0x42;
  oledPos(c, row, col * 8);
  oledData(c, px, total);
}

// ---- HD44780 character LCD ----
// I2C backpack: the common PCF8574 wiring, P0 RS, P1 RW (low), P2 EN, P3 backlight, P4..P7 D4..D7.
// Bytes are collected in `lb` and sent as one I2C transaction (I2C) or written straight to the pins (parallel).

static uint8_t lb[200];
static uint8_t lbn = 0;

static void lcdNibble(const Cfg &c, uint8_t nib, uint8_t rs) {
  if (c.scrKind == SCR_LCD_I2C) {
    uint8_t b = (nib << 4) | (rs ? 1 : 0) | lcdBacklight;
    lb[lbn++] = b | 4;
    lb[lbn++] = b;
  } else {
    digitalWrite(c.scrPin[0], rs);
    for (uint8_t k = 0; k < 4; k++) digitalWrite(c.scrPin[2 + k], (nib >> k) & 1);
    digitalWrite(c.scrPin[1], HIGH);
    delayMicroseconds(1);
    digitalWrite(c.scrPin[1], LOW);
    delayMicroseconds(50);
  }
}

static void lcdByte(const Cfg &c, uint8_t v, uint8_t rs) {
  lcdNibble(c, v >> 4, rs);
  lcdNibble(c, v & 15, rs);
}

static void lcdFlush(const Cfg &c) {
  if (c.scrKind == SCR_LCD_I2C && lbn) i2cSend(c.scrAddr, lb, lbn);
  lbn = 0;
}

static void lcdCmd(const Cfg &c, uint8_t v) {
  lcdByte(c, v, 0);
  lcdFlush(c);
  if (v <= 3) delay(2);  // clear and home are slow
}

static void lcdBegin(const Cfg &c) {
  if (c.scrKind == SCR_LCD_I2C) {
    i2cBegin(c, 100000);
    uint8_t b = lcdBacklight;
    if (!i2cSend(c.scrAddr, &b, 1)) { scrOk = false; return; }
  } else {
    for (uint8_t k = 0; k < 6; k++) { pinMode(c.scrPin[k], OUTPUT); digitalWrite(c.scrPin[k], LOW); }
  }
  scrOk = true;
  delay(50);
  // Reset into 4 bit mode: 3, 3, 3, 2 with the timings of the datasheet.
  static const uint8_t seq[] = {3, 3, 3, 2};
  for (uint8_t k = 0; k < 4; k++) {
    lcdNibble(c, seq[k], 0);
    lcdFlush(c);
    delay(5);
  }
  lcdCmd(c, c.scrRows > 1 ? 0x28 : 0x20);  // 4 bit, 2 lines (or 1), 5x8 font
  lcdCmd(c, 0x0C);                          // display on, no cursor
  lcdCmd(c, 0x06);                          // entry mode: left to right
  lcdCmd(c, 0x01);                          // clear
  // Custom character 0: a full block, used by bars.
  lcdByte(c, 0x40, 0);
  for (uint8_t k = 0; k < 8; k++) lcdByte(c, 0x1F, 1);
  lcdFlush(c);
}

static uint8_t lcdRowBase(const Cfg &c, uint8_t row) {
  static const uint8_t base[] = {0x00, 0x40};
  return row < 2 ? base[row] : (row == 2 ? c.scrCols : 0x40 + c.scrCols);
}

static void lcdText(const Cfg &c, uint8_t row, uint8_t col, const char *s, uint8_t n) {
  lcdByte(c, 0x80 | (lcdRowBase(c, row) + col), 0);
  while (n--) {
    uint8_t ch = (uint8_t)*s++;
    lcdByte(c, (ch < 0x20 || ch > 0x7E) ? 0x20 : ch, 1);
  }
  lcdFlush(c);
}

static void lcdBar(const Cfg &c, uint8_t row, uint8_t col, uint8_t w, uint8_t pct) {
  lcdByte(c, 0x80 | (lcdRowBase(c, row) + col), 0);
  uint8_t filled = (uint8_t)(((uint16_t)w * pct + 50) / 100);
  for (uint8_t k = 0; k < w; k++) lcdByte(c, k < filled ? 0x00 : '-', 1);
  lcdFlush(c);
}

// ---- TFT (ST7789 / ILI9341 / ST7735 on SPI0: SCK GP18, MOSI GP19) ----

#if HAVE_TFT
static Adafruit_SPITFT *tft = NULL;

static void tftBegin(const Cfg &c) {
  int8_t cs = c.tftCs, dc = c.tftDc, rst = c.tftRst == NONE ? -1 : c.tftRst;
  switch (c.scrKind) {
#if HAVE_ST7789
    case SCR_ST7789: { Adafruit_ST7789 *t = new Adafruit_ST7789(cs, dc, rst); t->init(c.tftW, c.tftH); tft = t; break; }
#endif
#if HAVE_ILI9341
    case SCR_ILI9341: { Adafruit_ILI9341 *t = new Adafruit_ILI9341(cs, dc, rst); t->begin(); tft = t; break; }
#endif
#if HAVE_ST7735
    case SCR_ST7735: { Adafruit_ST7735 *t = new Adafruit_ST7735(cs, dc, rst); t->initR(INITR_BLACKTAB); tft = t; break; }
#endif
  }
  if (!tft) return;
  tft->setRotation(c.tftRot);
  tft->fillScreen(0);
  if (c.tftBl != NONE) { pinMode(c.tftBl, OUTPUT); analogWrite(c.tftBl, 255); }
  scrOk = true;
}

static void tftText(uint8_t row, uint8_t col, const char *s, uint8_t n) {
  for (uint8_t i = 0; i < n; i++) {
    uint8_t ch = (uint8_t)s[i];
    if (ch < 0x20 || ch > 0x7E) ch = 0x20;
    int16_t x = (col + i) * 8, y = row * 8;
    tft->drawChar(x, y, ch, 0xFFFF, 0x0000, 1);   // the 5x7 font in a 6x8 box ...
    tft->fillRect(x + 6, y, 2, 8, 0x0000);        // ... and the 2 blank columns of the 8x8 cell
  }
}

static void tftBar(uint8_t row, uint8_t col, uint8_t w, uint8_t pct) {
  int16_t x = col * 8, y = row * 8 + 1, total = w * 8;
  int16_t filled = (int16_t)((int32_t)(total - 2) * pct / 100);
  tft->fillRect(x, y, total, 6, 0x0000);
  tft->drawRect(x, y, total, 6, 0xFFFF);
  if (filled > 0) tft->fillRect(x + 1, y + 1, filled, 4, 0x07E0);
}
#endif

// ---- common text API (character cells) ----

static void scrBegin(const Cfg &c) {
  scrOk = false;
  switch (c.scrKind) {
    case SCR_SSD1306_64:
    case SCR_SSD1306_32:
    case SCR_SH1106:
      i2cBegin(c, 400000);
      oledBegin(c);
      break;
    case SCR_LCD_I2C:
    case SCR_LCD_PAR:
      lcdBegin(c);
      break;
#if HAVE_TFT
    case SCR_ST7789:
    case SCR_ILI9341:
    case SCR_ST7735:
      tftBegin(c);
      break;
#endif
  }
}

static void scrClear(const Cfg &c) {
  if (!scrOk) return;
  if (c.scrKind <= SCR_SH1106) oledClear(c);
  else if (c.scrKind <= SCR_LCD_PAR) lcdCmd(c, 0x01);
#if HAVE_TFT
  else tft->fillScreen(0);
#endif
}

static void scrText(const Cfg &c, uint8_t row, uint8_t col, const char *s, uint8_t n) {
  if (!scrOk || row >= c.scrRows || col >= c.scrCols) return;
  if (n > c.scrCols - col) n = c.scrCols - col;
  if (c.scrKind <= SCR_SH1106) oledText(c, row, col, s, n);
  else if (c.scrKind <= SCR_LCD_PAR) lcdText(c, row, col, s, n);
#if HAVE_TFT
  else tftText(row, col, s, n);
#endif
}

static void scrBar(const Cfg &c, uint8_t row, uint8_t col, uint8_t w, uint8_t pct) {
  if (!scrOk || row >= c.scrRows || col >= c.scrCols) return;
  if (w > c.scrCols - col) w = c.scrCols - col;
  if (pct > 100) pct = 100;
  if (c.scrKind <= SCR_SH1106) oledBar(c, row, col, w, pct);
  else if (c.scrKind <= SCR_LCD_PAR) lcdBar(c, row, col, w, pct);
#if HAVE_TFT
  else tftBar(row, col, w, pct);
#endif
}

// Brightness: OLED contrast, the backlight of an I2C LCD (any non zero level turns it on), a TFT's backlight pin (PWM).
static void scrLevel(const Cfg &c, uint8_t v) {
  if (!scrOk) return;
  if (c.scrKind <= SCR_SH1106) {
    oledCmd(c, 0x81, v);
  } else if (c.scrKind == SCR_LCD_I2C) {
    lcdBacklight = v ? 0x08 : 0;
    uint8_t b = lcdBacklight;
    i2cSend(c.scrAddr, &b, 1);
  } else if (c.scrKind >= SCR_ST7789) {
    if (c.tftBl != NONE) analogWrite(c.tftBl, v);
  }
}

// Runs one queued operation (core 1).
static void dispRun(const Cfg &c, const DispOp &o) {
  switch (o.op) {
    case OP_CLEAR: scrClear(c); break;
    case OP_TEXT: scrText(c, o.a, o.b, o.t, o.c); break;
    case OP_BAR: scrBar(c, o.a, o.b, o.c, o.d); break;
    case OP_LEVEL: scrLevel(c, o.a); break;
    case OP_STRIP: wsShow(c.stripCount, o.a, o.b); break;
  }
}
