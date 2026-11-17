// Pure layout and bitmap helpers for the screens (no hardware, no Arduino): display.h uses them on the Pico and
// tests/host compiles this file on a PC to check them (HD44780 row addresses, clipping, bars, the "App not found"
// message, and the OLED bitmap transposition).
#pragma once
#include <stdint.h>
#include <string.h>

// ---- HD44780 ----

// DDRAM address of the first cell of `row`. Rows 0 and 1 are at 0x00 and 0x40; rows 2 and 3 continue rows 0 and 1,
// so they start `cols` further on: 16x4 gives 0x00 0x40 0x10 0x50, 20x4 (WH2004A) gives 0x00 0x40 0x14 0x54.
static inline uint8_t lcdRowAddr(uint8_t cols, uint8_t row) {
  switch (row) {
    case 0: return 0x00;
    case 1: return 0x40;
    case 2: return cols;
    default: return 0x40 + cols;
  }
}

// How many characters of a text of `n` written at (row, col) fit on a cols x rows grid (0 when it starts outside).
static inline uint8_t clipLen(uint8_t cols, uint8_t rows, uint8_t row, uint8_t col, uint8_t n) {
  if (row >= rows || col >= cols) return 0;
  return n > (uint8_t)(cols - col) ? (uint8_t)(cols - col) : n;
}

// Cells of a bar `w` wide that are filled at `pct` percent (rounded to the nearest cell: the character LCD bar).
static inline uint8_t barFilledCells(uint8_t w, uint8_t pct) {
  if (pct > 100) pct = 100;
  return (uint8_t)(((uint16_t)w * pct + 50) / 100);
}

static inline uint8_t centerCol(uint8_t cols, uint8_t len) { return len >= cols ? 0 : (uint8_t)((cols - len) / 2); }

// ---- "App not found" message (docs/PROTOCOL-v2.md, v2.1) ----

struct NoApp {
  uint8_t n;               // text lines
  const char *line[4];
  int8_t signRow;          // cell row of the 16x16 warning sign (two cells high), -1 for none
  uint8_t textRow;         // cell row of the first line
};

// 20x4: OpenDesk / App not found / Start OpenDesk on / your computer. 16x4 has no room for "Start OpenDesk on" (17
// characters), so the same sentence breaks differently; 16x2 and smaller keep the first lines only. Graphic screens
// with room for it (the 4 lines plus a 2 cell sign and a blank cell: 7 rows) get the sign above the text, the
// whole block centred vertically; character LCDs always start at row 0.
static inline NoApp noAppLayout(uint8_t cols, uint8_t rows, bool graphic) {
  NoApp m;
  memset(&m, 0, sizeof(m));
  m.signRow = -1;
  if (rows >= 4 && cols >= 17) {
    m.n = 4; m.line[0] = "OpenDesk"; m.line[1] = "App not found"; m.line[2] = "Start OpenDesk on"; m.line[3] = "your computer";
  } else if (rows >= 4 && cols >= 16) {
    m.n = 4; m.line[0] = "OpenDesk"; m.line[1] = "App not found"; m.line[2] = "Start OpenDesk"; m.line[3] = "on your computer";
  } else if (rows >= 2 && cols >= 13) {
    m.n = 2; m.line[0] = "OpenDesk"; m.line[1] = "App not found";
  } else if (cols >= 13) {
    m.n = 1; m.line[0] = "App not found";
  } else if (cols >= 8) {
    m.n = 1; m.line[0] = "OpenDesk";
  }
  if (graphic && m.n) {
    if (rows >= m.n + 3) {
      m.signRow = (int8_t)((rows - (m.n + 3)) / 2);
      m.textRow = (uint8_t)(m.signRow + 3);
    } else {
      m.textRow = (uint8_t)((rows - m.n) / 2);
    }
  }
  return m;
}

// ---- bitmaps ----
// 1 bit per pixel, row major, 8 pixels per byte, leftmost pixel in the highest bit (firmware/common/opendesk_logo.h).

static inline bool bmpPix(const uint8_t *bmp, uint8_t w, uint8_t x, uint8_t y) {
  return (bmp[(uint16_t)y * (w / 8) + (x >> 3)] >> (7 - (x & 7))) & 1;
}

// The byte an SSD1306/SH1106 wants for column x of one 8 pixel high page: bit k is the pixel k rows below the page's top.
// `page` counts from the top of the bitmap (page 0 = rows 0..7).
static inline uint8_t bmpColByte(const uint8_t *bmp, uint8_t w, uint8_t x, uint8_t page) {
  uint8_t out = 0;
  for (uint8_t k = 0; k < 8; k++)
    if (bmpPix(bmp, w, x, (uint8_t)(page * 8 + k))) out |= (uint8_t)(1 << k);
  return out;
}

// 16x16 warning sign (triangle with an exclamation mark) for the "App not found" message.
#define OD_WARN_W 16
#define OD_WARN_H 16
static const uint8_t OD_WARN_16[32] = {
  0x01, 0x80, 0x01, 0x80, 0x03, 0xC0, 0x03, 0xC0, 0x06, 0x60, 0x06, 0x60, 0x0D, 0xB0, 0x0D, 0xB0,
  0x19, 0x98, 0x19, 0x98, 0x31, 0x8C, 0x30, 0x0C, 0x61, 0x86, 0x61, 0x86, 0xC0, 0x03, 0xFF, 0xFF,
};
