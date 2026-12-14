// Text-only screen drivers: SSD1306 / SH1106 OLEDs (I2C) and HD44780 LCDs (PCF8574 backpack or 4 bit parallel).
// Nothing needs a frame buffer: text is streamed straight to the controller one 8x8 cell at a time.
// I2C is a polled hardware TWI with timeouts, so a missing or stuck screen can never hang the deck.
#pragma once
#include "config.h"
#include "font.h"


// ---- TWI (SDA = pin 2, SCL = pin 3) ----

static bool twiErr = false;

static bool twiWait() {
  uint16_t t = 12000;
  while (!(TWCR & _BV(TWINT)))
    if (!--t) return false;
  return true;
}

static void twiStop() {
  TWCR = _BV(TWINT) | _BV(TWEN) | _BV(TWSTO);
  uint16_t t = 12000;
  while ((TWCR & _BV(TWSTO)) && --t) {}
}

static void twiFail() {
  twiErr = true;
  if (TWCR & _BV(TWINT)) {
    twiStop();
  } else {  // the bus is stuck: reset the peripheral
    TWCR = 0;
    TWCR = _BV(TWEN);
  }
}

static void twiInit(bool fast) {
  pinMode(2, INPUT_PULLUP);
  pinMode(3, INPUT_PULLUP);
  TWSR = 0;
  TWBR = fast ? 12 : 72;  // 400 kHz / 100 kHz at 16 MHz
  TWCR = _BV(TWEN);
}

static bool twiStart(uint8_t addr7) {
  twiErr = false;
  TWCR = _BV(TWINT) | _BV(TWSTA) | _BV(TWEN);
  if (!twiWait()) { twiFail(); return false; }
  uint8_t s = TWSR & 0xF8;
  if (s != 0x08 && s != 0x10) { twiFail(); return false; }
  TWDR = addr7 << 1;
  TWCR = _BV(TWINT) | _BV(TWEN);
  if (!twiWait() || (TWSR & 0xF8) != 0x18) { twiFail(); return false; }
  return true;
}

static bool twiPut(uint8_t b) {
  if (twiErr) return false;
  TWDR = b;
  TWCR = _BV(TWINT) | _BV(TWEN);
  if (!twiWait() || (TWSR & 0xF8) != 0x28) { twiFail(); return false; }
  return true;
}

// ---- OLED: SSD1306 128x64 / 128x32 and SH1106 128x64 ----

static const uint8_t PROGMEM OLED_INIT_64[] = {0xAE, 0xD5, 0x80, 0xA8, 0x3F, 0xD3, 0x00, 0x40, 0x8D, 0x14, 0x20, 0x02, 0xA1, 0xC8, 0xDA, 0x12, 0x81, 0xCF, 0xD9, 0xF1, 0xDB, 0x40, 0xA4, 0xA6, 0xAF};
static const uint8_t PROGMEM OLED_INIT_32[] = {0xAE, 0xD5, 0x80, 0xA8, 0x1F, 0xD3, 0x00, 0x40, 0x8D, 0x14, 0x20, 0x02, 0xA1, 0xC8, 0xDA, 0x02, 0x81, 0x8F, 0xD9, 0xF1, 0xDB, 0x40, 0xA4, 0xA6, 0xAF};
static const uint8_t PROGMEM OLED_INIT_SH[] = {0xAE, 0xD5, 0x80, 0xA8, 0x3F, 0xD3, 0x00, 0x40, 0xAD, 0x8B, 0xA1, 0xC8, 0xDA, 0x12, 0x81, 0xCF, 0xD9, 0xF1, 0xDB, 0x40, 0xA4, 0xA6, 0xAF};

static void oledCmd(Scr &c, uint8_t a, int16_t b = -1) {
  if (!twiStart(c.addr)) return;
  twiPut(0x00);
  twiPut(a);
  if (b >= 0) twiPut((uint8_t)b);
  twiStop();
}

static void oledPos(Scr &c, uint8_t page, uint8_t col) {
  if (c.kind == SCR_SH1106) col += 2;  // the SH1106 RAM is 132 wide, the panel shows columns 2..129
  if (!twiStart(c.addr)) return;
  twiPut(0x00);
  twiPut(0xB0 | page);
  twiPut(col & 0x0F);
  twiPut(0x10 | (col >> 4));
  twiStop();
}

static void oledBegin(Scr &c) {
  const uint8_t *seq = c.kind == SCR_SSD1306_32 ? OLED_INIT_32 : c.kind == SCR_SH1106 ? OLED_INIT_SH : OLED_INIT_64;
  uint8_t n = c.kind == SCR_SSD1306_32 ? sizeof(OLED_INIT_32) : c.kind == SCR_SH1106 ? sizeof(OLED_INIT_SH) : sizeof(OLED_INIT_64);
  if (!twiStart(c.addr)) { c.ok = false; return; }
  c.ok = true;
  twiPut(0x00);
  while (n--) twiPut(pgm_read_byte(seq++));
  twiStop();
  if (c.flip) {  // turned 180 degrees: mirror both the columns and the rows
    oledCmd(c, 0xA0);
    oledCmd(c, 0xC0);
  }
}

static void oledClear(Scr &c) {
  for (uint8_t p = 0; p < c.rows; p++) {
    oledPos(c, p, 0);
    if (!twiStart(c.addr)) return;
    twiPut(0x40);
    for (uint8_t x = 0; x < 128; x++) twiPut(0);
    twiStop();
  }
}

static void oledText(Scr &c, uint8_t row, uint8_t col, const char *s, uint8_t n) {
  oledPos(c, row, col * 8);
  if (!twiStart(c.addr)) return;
  twiPut(0x40);
  while (n--) {
    uint8_t ch = (uint8_t)*s++;
    if (ch < 0x20 || ch > 0x7E) ch = 0x20;
    const uint8_t *g = FONT5X7 + (ch - 0x20) * 5;
    twiPut(0);
    for (uint8_t k = 0; k < 5; k++) twiPut(pgm_read_byte(g + k));
    twiPut(0);
    twiPut(0);
  }
  twiStop();
}

// Draws a 1 bit bitmap (row by row, 8 pixels per byte, leftmost pixel in the top bit; `w` a multiple of 8, `h` a
// multiple of 8) with its top left corner at pixel column x0 and text row `row0`. Streams one page at a time.
static void oledBitmap(Scr &c, const uint8_t *bmp, uint8_t w, uint8_t h, uint8_t x0, uint8_t row0) {
  uint8_t stride = w >> 3;
  for (uint8_t p = 0; p < (h >> 3); p++) {
    oledPos(c, row0 + p, x0);
    if (!twiStart(c.addr)) return;
    twiPut(0x40);
    for (uint8_t x = 0; x < w; x++) {
      uint8_t col = 0;
      const uint8_t *src = bmp + (uint16_t)(p << 3) * stride + (x >> 3);
      uint8_t sh = 7 - (x & 7);
      for (uint8_t b = 0; b < 8; b++, src += stride) col |= ((pgm_read_byte(src) >> sh) & 1) << b;
      twiPut(col);
    }
    twiStop();
  }
}

static void oledBar(Scr &c, uint8_t row, uint8_t col, uint8_t w, uint8_t pct) {
  oledPos(c, row, col * 8);
  if (!twiStart(c.addr)) return;
  twiPut(0x40);
  uint16_t total = (uint16_t)w * 8;
  uint16_t filled = (uint16_t)((uint32_t)total * pct / 100);
  for (uint16_t px = 0; px < total; px++) twiPut((px == 0 || px == total - 1 || px < filled) ? 0x7E : 0x42);
  twiStop();
}

// ---- HD44780 character LCD ----
// I2C backpack: the common PCF8574 wiring, P0 RS, P1 RW (low), P2 EN, P3 backlight, P4..P7 D4..D7.

static void lcdNibble(Scr &c, uint8_t nib, uint8_t rs) {
  if (c.kind == SCR_LCD_I2C) {
    uint8_t b = (nib << 4) | (rs ? 1 : 0) | (c.dark ? 0 : 0x08);
    twiPut(b | 4);
    twiPut(b);
  } else {
    digitalWrite(c.pin[0], rs);
    for (uint8_t k = 0; k < 4; k++) digitalWrite(c.pin[2 + k], (nib >> k) & 1);
    digitalWrite(c.pin[1], HIGH);
    delayMicroseconds(1);
    digitalWrite(c.pin[1], LOW);
    delayMicroseconds(50);
  }
}

static void lcdByte(Scr &c, uint8_t v, uint8_t rs) {
  lcdNibble(c, v >> 4, rs);
  lcdNibble(c, v & 15, rs);
}

static bool lcdOpen(Scr &c) { return c.kind != SCR_LCD_I2C || twiStart(c.addr); }
static void lcdClose(Scr &c) { if (c.kind == SCR_LCD_I2C) twiStop(); }

static void lcdCmd(Scr &c, uint8_t v) {
  if (!lcdOpen(c)) return;
  lcdByte(c, v, 0);
  lcdClose(c);
  if (v <= 3) delay(2);  // clear and home are slow
}

static void lcdBegin(Scr &c) {
  if (c.kind == SCR_LCD_I2C) {
    twiInit(false);
    if (!twiStart(c.addr)) { c.ok = false; return; }
    twiPut(c.dark ? 0 : 0x08);
    twiStop();
  } else {
    for (uint8_t k = 0; k < 6; k++) { pinMode(c.pin[k], OUTPUT); digitalWrite(c.pin[k], LOW); }
  }
  c.ok = true;
  delay(50);
  // Reset into 4 bit mode: 3, 3, 3, 2 with the timings of the datasheet.
  static const uint8_t PROGMEM seq[] = {3, 3, 3, 2};
  for (uint8_t k = 0; k < 4; k++) {
    if (lcdOpen(c)) { lcdNibble(c, pgm_read_byte(&seq[k]), 0); lcdClose(c); }
    delay(5);
  }
  lcdCmd(c, c.rows > 1 ? 0x28 : 0x20);  // 4 bit, 2 lines (or 1), 5x8 font
  lcdCmd(c, 0x0C);                          // display on, no cursor
  lcdCmd(c, 0x06);                          // entry mode: left to right
  lcdCmd(c, 0x01);                          // clear
  // Custom character 0: a full block, used by bars.
  if (lcdOpen(c)) {
    lcdByte(c, 0x40, 0);
    for (uint8_t k = 0; k < 8; k++) lcdByte(c, 0x1F, 1);
    lcdClose(c);
  }
}

static uint8_t lcdRowBase(Scr &c, uint8_t row) { return lcdRowAddr(c.cols, row); }

// Writes n characters at (row, col); `s` may be NULL with `fill` for a repeated character.
static void lcdText(Scr &c, uint8_t row, uint8_t col, const char *s, uint8_t n) {
  if (!lcdOpen(c)) return;
  lcdByte(c, 0x80 | (lcdRowBase(c, row) + col), 0);
  while (n--) {
    uint8_t ch = (uint8_t)*s++;
    lcdByte(c, (ch < 0x20 || ch > 0x7E) ? 0x20 : ch, 1);
  }
  lcdClose(c);
}

static void lcdBar(Scr &c, uint8_t row, uint8_t col, uint8_t w, uint8_t pct) {
  if (!lcdOpen(c)) return;
  lcdByte(c, 0x80 | (lcdRowBase(c, row) + col), 0);
  uint8_t filled = (uint8_t)(((uint16_t)w * pct + 50) / 100);
  for (uint8_t k = 0; k < w; k++) lcdByte(c, k < filled ? 0x00 : '-', 1);
  lcdClose(c);
}

// ---- common text API (character cells) ----

// Two screens can share the bus at different speeds (OLED 400 kHz, PCF8574 backpack 100 kHz): set it per operation.
static void twiSpeed(const Scr &c) {
  if (c.kind <= SCR_LCD_I2C) TWBR = c.kind <= SCR_SH1106 ? 12 : 72;
}

static void scrBegin(Scr &c) {
  c.ok = false;
  switch (c.kind) {
    case SCR_SSD1306_64:
    case SCR_SSD1306_32:
    case SCR_SH1106:
      twiInit(true);
      oledBegin(c);
      break;
    case SCR_LCD_I2C:
    case SCR_LCD_PAR:
      lcdBegin(c);
      break;
  }
}

static void scrClear(Scr &c) {
  if (!c.ok) return;
  twiSpeed(c);
  if (c.kind <= SCR_SH1106) oledClear(c); else lcdCmd(c, 0x01);
}

// Text at (row, col), clipped to the screen.
static void scrText(Scr &c, uint8_t row, uint8_t col, const char *s, uint8_t n) {
  if (!c.ok || row >= c.rows || col >= c.cols) return;
  if (n > c.cols - col) n = c.cols - col;
  twiSpeed(c);
  if (c.kind <= SCR_SH1106) oledText(c, row, col, s, n); else lcdText(c, row, col, s, n);
}

static void scrBar(Scr &c, uint8_t row, uint8_t col, uint8_t w, uint8_t pct) {
  if (!c.ok || row >= c.rows || col >= c.cols) return;
  if (w > c.cols - col) w = c.cols - col;
  if (pct > 100) pct = 100;
  twiSpeed(c);
  if (c.kind <= SCR_SH1106) oledBar(c, row, col, w, pct); else lcdBar(c, row, col, w, pct);
}

// Bitmap on a graphic screen (no-op on character LCDs).
static void scrBitmap(Scr &c, const uint8_t *bmp, uint8_t w, uint8_t h, uint8_t x0, uint8_t row0) {
  if (!c.ok || c.kind > SCR_SH1106) return;
  twiSpeed(c);
  oledBitmap(c, bmp, w, h, x0, row0);
}

// Brightness: OLED contrast, or the backlight of an I2C LCD (any non zero level turns it on).
static void scrLevel(Scr &c, uint8_t v) {
  if (!c.ok) return;
  twiSpeed(c);
  if (c.kind <= SCR_SH1106) {
    oledCmd(c, 0x81, v);
  } else if (c.kind == SCR_LCD_I2C) {
    c.dark = v == 0;
    if (twiStart(c.addr)) { twiPut(c.dark ? 0 : 0x08); twiStop(); }
  }
}
