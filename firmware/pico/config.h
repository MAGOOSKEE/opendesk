// OpenDesk protocol v2 firmware for the Raspberry Pi Pico (RP2040): storage layout and device descriptor parser.
// The descriptor format is defined in docs/PROTOCOL-v2.md and crates/opendesk-device/src/descriptor.rs.
// This file has no hardware dependencies beyond <Arduino.h>, so tests/host compiles it on a PC.
#pragma once
#include <Arduino.h>

#define FW_NAME "pico-2.5.0"
#define CHIP_NAME "rp2040"
#define SLOT_SIZE 32      // bytes per stored action
#define SLOT_COUNT 256    // stored actions (8 KB of flash, see pico.ino)
#define DESC_MAX 192      // descriptor blob limit
#define MAX_KEYS 64       // grid keys + encoder push buttons
#define MAX_KPINS 64      // entries in a direct key list (NONE entries allowed, as the Rust side allows them)
#define MAX_ENC 8
#define MAX_SLIDERS 4
#define MAX_PAGES 8
#define MAX_SCREENS 4     // v2.2: the Pico drives up to 4 screens (a fifth screen tag is ignored)
#define NONE 0xFF

// GPIOs a descriptor may use: 0-22 and 26-28 (23-25 are wired to the board's power/LED functions, 29 to VSYS sense).
// Same set as Chip::Pico in crates/opendesk-device/src/descriptor.rs.
#define LEGAL_PINS 0x1C7FFFFFUL
#define ANALOG_FIRST 26
#define ANALOG_LAST 28
#define SPI_SCK_PIN 18    // TFTs use SPI0 on its default pins; the descriptor only names CS, DC, RESET and backlight
#define SPI_MOSI_PIN 19
#define DEFAULT_SDA 4     // used when a screen leaves both I2C pins at 0xFF
#define DEFAULT_SCL 5

// Page indicators
#define IND_NONE 0
#define IND_LEDS 1
#define IND_STRIP 2
#define IND_SCREEN 3

#define STRIP_MAX 64      // longest WS2812 strip we drive

// Screen kinds
#define SCR_NONE 0
#define SCR_SSD1306_64 1
#define SCR_SSD1306_32 2
#define SCR_SH1106 3
#define SCR_LCD_I2C 4
#define SCR_LCD_PAR 5
#define SCR_ST7789 6
#define SCR_ILI9341 7
#define SCR_ST7735 8

// The TFT drivers come from Adafruit libraries ("Adafruit GFX Library", "Adafruit ST7735 and ST7789 Library",
// "Adafruit ILI9341", see README.md). They are compiled in by default. Building without them is possible:
// add -DOD_NO_TFT to the compiler flags (README.md); the hello `screens=` token and the descriptor parser then
// leave kinds 6-8 out, as the spec asks of firmware that does not know a kind. (Arduino's library finder cannot
// detect a missing library with __has_include, so this is a switch and not automatic.)
#ifdef OD_NO_TFT
#define HAVE_TFT_DEFAULT 0
#else
#define HAVE_TFT_DEFAULT 1
#endif
#ifndef HAVE_ST7789
#define HAVE_ST7789 HAVE_TFT_DEFAULT
#endif
#ifndef HAVE_ILI9341
#define HAVE_ILI9341 HAVE_TFT_DEFAULT
#endif
#ifndef HAVE_ST7735
#define HAVE_ST7735 HAVE_TFT_DEFAULT
#endif
#if HAVE_ST7789
#define S_ST7789 ",6"
#else
#define S_ST7789 ""
#endif
#if HAVE_ILI9341
#define S_ILI9341 ",7"
#else
#define S_ILI9341 ""
#endif
#if HAVE_ST7735
#define S_ST7735 ",8"
#else
#define S_ST7735 ""
#endif
#define SCREENS_TOKEN "1,2,3,4,5" S_ST7789 S_ILI9341 S_ST7735

static inline bool kindSupported(uint8_t kind) {
  switch (kind) {
    case SCR_SSD1306_64: case SCR_SSD1306_32: case SCR_SH1106: case SCR_LCD_I2C: case SCR_LCD_PAR: return true;
    case SCR_ST7789: return HAVE_ST7789;
    case SCR_ILI9341: return HAVE_ILI9341;
    case SCR_ST7735: return HAVE_ST7735;
  }
  return false;
}

// One screen (v2.2: a descriptor may have several, tag 9 repeated).
struct Scr {
  uint8_t kind;            // SCR_*; 0 never occurs in Cfg::scr (unknown kinds are not counted)
  uint8_t addr;            // I2C screens
  uint8_t flip;            // OLEDs: draw turned 180 degrees
  uint8_t cols, rows;      // text cells
  uint8_t pin[6];          // parallel LCD: rs, en, d4..d7
  uint8_t sda, scl, bus;   // I2C screens: pins and the I2C block (0 or 1) they belong to
  uint16_t tftW, tftH;     // TFTs: native panel size
  uint8_t cs, dc, rst, bl, rot;   // TFTs
};


// v2.3: the grid keys may come from several groups, each direct or a matrix (tags 4 and 5 may repeat).
#define MAX_GROUPS 4
struct KeyGroup {
  uint8_t matrix, diode, nRows, nCols;
  uint8_t start;           // first pin of this group in kpin
  uint8_t first, n;        // its keys: first index and count
};

struct Cfg {
  uint8_t role;
  uint8_t gridRows, gridCols;
  uint8_t nGroups;
  KeyGroup grp[MAX_GROUPS];
  uint8_t nGrid;           // keys in the grid
  uint8_t kpin[MAX_KPINS]; // direct: one pin per key; matrix: row pins then column pins
  uint8_t nX;              // extra keys: encoder push buttons
  uint8_t xpin[MAX_ENC];
  uint8_t nKeys;           // nGrid + nX
  uint8_t nEnc;
  uint8_t encA[MAX_ENC], encB[MAX_ENC], encBtn[MAX_ENC], encFlags[MAX_ENC];
  uint8_t nSl;
  uint8_t slPin[MAX_SLIDERS], slFlags[MAX_SLIDERS];
  uint8_t pages;
  uint8_t indicator;
  uint8_t ledPin[MAX_PAGES];
  uint8_t ledLow;
  uint8_t ledFill;         // v2.1: plain LEDs light pages 0..current instead of only the current page
  uint8_t stripPin, stripCount;
  uint8_t stripFill;       // v2.1: same for the WS2812 strip
  uint8_t nScr;            // screens this firmware drives (0..MAX_SCREENS), in descriptor order; screen 0 is the first
  Scr scr[MAX_SCREENS];
  uint8_t buzPin, buzFlags;  // flags: bit0 click on page change, bit1 UI sounds (BS)
  uint8_t model, custom;     // v2.5: which OpenDesk model this was set up as (1 to 5, 0 none), and if it has more
  char name[21];
};

static inline uint8_t inputsPerPage(const Cfg &c) { return c.nKeys + 2 * c.nEnc; }

// CRC-8, polynomial 0x07, initial 0 (same as descriptor::crc8 in Rust).
static uint8_t crc8(const uint8_t *d, uint16_t n) {
  uint8_t crc = 0;
  while (n--) {
    crc ^= *d++;
    for (uint8_t i = 0; i < 8; i++) crc = (crc & 0x80) ? (crc << 1) ^ 0x07 : (crc << 1);
  }
  return crc;
}

// The built in default: Descriptor::factory_promicro() in Rust, byte for byte (the spec says `CZ` gives "a 15 key
// direct deck"). The pin numbers are GPIO numbers here: GP2-GP10, GP14, GP15, GP16, GP18, GP19, GP20.
static const uint8_t FACTORY_DESC[] = {
  'O', 'D', 1, 38,
  1, 8, 'O', 'p', 'e', 'n', 'D', 'e', 's', 'k',
  2, 1, 1,
  3, 2, 3, 5,
  4, 15, 2, 3, 4, 5, 6, 7, 8, 9, 10, 15, 16, 14, 18, 19, 20,
  8, 2, 1, 0,
};
#define FACTORY_LEN (sizeof(FACTORY_DESC))

// Claims `pin` for something; returns an error text or NULL.
static const char *claim(uint32_t &used, uint8_t pin) {
  if (pin == NONE) return NULL;
  if (pin > 31 || !((LEGAL_PINS >> pin) & 1)) return "pin";
  if ((used >> pin) & 1) return "dup pin";
  used |= 1UL << pin;
  return NULL;
}

#define TRY(x) do { const char *e_ = (x); if (e_) return e_; } while (0)

// The I2C block a pin pair belongs to: 0 or 1, or -1 when the pair cannot be an I2C bus on the RP2040.
// I2C0 SDA is GP0/4/8/12/16/20, I2C1 SDA is GP2/6/10/14/18/22/26, and SCL is always the next pin up.
static int i2cBus(uint8_t sda, uint8_t scl) {
  if (sda > 28 || scl != (uint8_t)(sda + 1)) return -1;
  if (!((LEGAL_PINS >> sda) & 1) || !((LEGAL_PINS >> scl) & 1)) return -1;
  if ((sda & 3) == 0) return 0;
  if ((sda & 3) == 2) return 1;
  return -1;
}

// Reads the I2C pins of a screen (`p` points at sda, scl). 0xFF 0xFF means the board's default Wire pins.
static const char *i2cPins(Scr &c, uint8_t sda, uint8_t scl) {
  if (sda == NONE && scl == NONE) { sda = DEFAULT_SDA; scl = DEFAULT_SCL; }
  int bus = i2cBus(sda, scl);
  if (bus < 0) return "i2c pins";
  c.sda = sda;
  c.scl = scl;
  c.bus = bus;
  return NULL;
}

// Parses and checks a descriptor blob into `c`. Returns NULL when it is valid, otherwise a short reason.
// Unknown tags are skipped, and unknown (or not compiled in) screen kinds are ignored, as the spec asks.
static const char *parseDesc(const uint8_t *b, uint16_t len, Cfg &c) {
  memset(&c, 0, sizeof(c));
  c.role = 1;
  c.pages = 1;
  c.stripPin = c.buzPin = NONE;
  for (uint8_t i = 0; i < MAX_ENC; i++) c.encBtn[i] = NONE;
  strcpy(c.name, "OpenDesk");

  if (len < 4 || len > DESC_MAX) return "length";
  if (b[0] != 'O' || b[1] != 'D') return "magic";
  if (b[2] != 1) return "version";
  if (b[3] != len - 4) return "length";

  bool haveGrid = false, haveScreenTag = false, haveKeys = false;
  bool haveLayout = false;
  uint8_t nPins = 0;
  uint16_t i = 4;
  while (i + 2 <= len) {
    uint8_t tag = b[i], n = b[i + 1];
    if (i + 2 + n > len) return "truncated";
    const uint8_t *v = b + i + 2;
    i += 2 + n;
    switch (tag) {
      case 1: {  // name
        if (n < 1 || n > 20) return "name";
        for (uint8_t k = 0; k < n; k++) {
          if (v[k] < 0x20 || v[k] > 0x7E) return "name";
          c.name[k] = v[k];
        }
        c.name[n] = 0;
        break;
      }
      case 2:
        if (n >= 1) c.role = v[0];
        break;
      case 3:
        if (n >= 2) { c.gridRows = v[0]; c.gridCols = v[1]; haveGrid = true; }
        break;
      case 4: {  // keys, direct
        if (c.nGroups >= MAX_GROUPS || nPins + n > MAX_KPINS || c.nGrid + n > MAX_KEYS) return "keys";
        if (!n) break;
        KeyGroup &g = c.grp[c.nGroups++];
        g.matrix = 0;
        g.start = nPins;
        g.first = c.nGrid;
        g.n = n;
        memcpy(c.kpin + nPins, v, n);
        nPins += n;
        c.nGrid += n;
        haveKeys = true;
        break;
      }
      case 5: {  // keys, matrix
        if (n < 3) return "matrix";
        uint8_t nr = v[1], nc = v[2];
        if (v[0] > 2 || nr < 1 || nc < 1 || n != 3 + nr + nc) return "matrix";
        if (c.nGroups >= MAX_GROUPS || nPins + nr + nc > MAX_KPINS || c.nGrid + nr * nc > MAX_KEYS) return "keys";
        for (uint8_t k = 0; k < nr + nc; k++)
          if (v[3 + k] == NONE) return "matrix";
        KeyGroup &g = c.grp[c.nGroups++];
        g.matrix = 1;
        g.diode = v[0];
        g.nRows = nr;
        g.nCols = nc;
        g.start = nPins;
        g.first = c.nGrid;
        g.n = nr * nc;
        memcpy(c.kpin + nPins, v + 3, nr + nc);
        nPins += nr + nc;
        c.nGrid += nr * nc;
        haveKeys = true;
        break;
      }
      case 11:  // v2.3: where each key sits. Only the app draws it; its presence frees the grid shape.
        haveLayout = true;
        break;
      case 12:  // v2.5: the model it was set up as. Only reported.
        if (n >= 2 && v[0] >= 1 && v[0] <= 5) { c.model = v[0]; c.custom = v[1] & 1; }
        break;
      case 6:  // encoder
        if (n < 4) break;
        if (c.nEnc >= MAX_ENC) return "encoders";
        c.encA[c.nEnc] = v[0];
        c.encB[c.nEnc] = v[1];
        c.encBtn[c.nEnc] = v[2];
        c.encFlags[c.nEnc] = v[3];
        if (v[0] == NONE || v[1] == NONE) return "encoder";
        c.nEnc++;
        break;
      case 7:  // slider
        if (n < 2) break;
        if (c.nSl >= MAX_SLIDERS) return "sliders";
        if (v[0] < ANALOG_FIRST || v[0] > ANALOG_LAST) return "slider pin";
        c.slPin[c.nSl] = v[0];
        c.slFlags[c.nSl] = v[1];
        c.nSl++;
        break;
      case 8: {  // pages
        if (n < 2) break;
        if (v[0] < 1 || v[0] > MAX_PAGES) return "pages";
        c.pages = v[0];
        c.indicator = IND_NONE;
        switch (v[1]) {
          case 1:
            if (n < 3 || n - 3 != c.pages) return "leds";
            memcpy(c.ledPin, v + 2, c.pages);
            c.ledLow = v[n - 1] & 1;
            c.ledFill = (v[n - 1] >> 1) & 1;
            c.indicator = IND_LEDS;
            break;
          case 2:
            if (n < 4) return "strip";
            c.stripPin = v[2];
            c.stripCount = v[3];
            if (n >= 5) c.stripFill = (v[4] >> 1) & 1;   // optional flags byte (v2.1)
            if (c.stripCount < c.pages || c.stripCount > STRIP_MAX) return "strip";
            c.indicator = IND_STRIP;
            break;
          case 3:
            c.indicator = IND_SCREEN;
            break;
          default:
            break;
        }
        break;
      }
      case 9: {  // screen; may repeat (v2.2): screen 0, 1, ... in the order they appear
        haveScreenTag = true;
        if (n < 1) break;
        uint8_t kind = v[0];
        const uint8_t *p = v + 1;
        uint8_t pn = n - 1;
        if (!kindSupported(kind)) break;  // unknown, or its library is not compiled in: ignored, not counted
        Scr t;
        memset(&t, 0, sizeof(t));
        t.kind = kind;
        if (kind >= SCR_SSD1306_64 && kind <= SCR_SH1106) {
          if (pn < 3) return "screen";
          if (p[0] < 0x08 || p[0] > 0x77) return "addr";
          TRY(i2cPins(t, p[1], p[2]));
          t.addr = p[0];
          t.flip = pn > 3 && (p[3] & 1);  // v2.4: mounted upside down
          t.cols = 16;
          t.rows = (kind == SCR_SSD1306_32) ? 4 : 8;
        } else if (kind == SCR_LCD_I2C) {
          if (pn < 5) return "screen";
          if (p[0] < 0x08 || p[0] > 0x77) return "addr";
          if (p[1] < 8 || p[1] > 40 || p[2] < 1 || p[2] > 4) return "lcd size";
          TRY(i2cPins(t, p[3], p[4]));
          t.addr = p[0];
          t.cols = p[1];
          t.rows = p[2];
        } else if (kind == SCR_LCD_PAR) {
          if (pn < 8) return "screen";
          if (p[0] < 8 || p[0] > 40 || p[1] < 1 || p[1] > 4) return "lcd size";
          t.cols = p[0];
          t.rows = p[1];
          memcpy(t.pin, p + 2, 6);
        } else {  // TFTs: width16, height16, cs, dc, rst, backlight, rotation
          if (pn < 9) return "screen";
          uint16_t w = p[0] | (p[1] << 8), h = p[2] | (p[3] << 8);
          if (w < 64 || h < 64 || w > 480 || h > 480) return "tft size";
          t.tftW = w;
          t.tftH = h;
          t.cs = p[4];
          t.dc = p[5];
          t.rst = p[6];
          t.bl = p[7];
          t.rot = p[8] & 3;
          uint16_t cw = (t.rot & 1) ? h : w, ch = (t.rot & 1) ? w : h;  // size after rotation
          t.cols = cw / 8 > 60 ? 60 : cw / 8;
          t.rows = ch / 8 > 60 ? 60 : ch / 8;
        }
        if (c.nScr < MAX_SCREENS) c.scr[c.nScr++] = t;   // no room for another: ignored, as the spec asks
        break;
      }
      case 10:  // buzzer
        if (n >= 2) { c.buzPin = v[0]; c.buzFlags = v[1]; }
        break;
      default:
        break;  // unknown tag: skip, never fail
    }
  }

  // Encoder push buttons become keys after the grid keys.
  for (uint8_t e = 0; e < c.nEnc; e++)
    if (c.encBtn[e] != NONE) c.xpin[c.nX++] = c.encBtn[e];
  c.nKeys = c.nGrid + c.nX;
  // A device without grid keys (v2.1, "Media Display without keys") is a media display (role exactly 2) with at least
  // one encoder; its only keys are the encoder push buttons. Everything else needs at least one grid key.
  if (c.nGrid == 0) {
    if (c.nSl == 0 && (c.role != 2 || c.nEnc < 1)) return "keys";  // v2.4: sliders alone are enough
  } else if (!haveKeys) {
    return "keys";
  }
  if (c.nKeys > MAX_KEYS) return "keys";
  bool single = c.nGroups == 1 && !haveLayout;
  bool matrix = c.nGroups && c.grp[0].matrix;
  if (!haveGrid) {
    c.gridRows = c.nGrid ? (matrix ? c.grp[0].nRows : 1) : 0;
    c.gridCols = c.nGrid ? (matrix ? c.grp[0].nCols : c.nGrid) : 0;
  }
  if (c.nGrid && !single) {
    if ((uint16_t)c.gridRows * c.gridCols < c.nGrid) return "grid";
  } else if (matrix ? (c.gridRows != c.grp[0].nRows || c.gridCols != c.grp[0].nCols) : (c.gridRows * c.gridCols != c.nGrid)) {
    return "grid";
  }
  if ((uint16_t)c.pages * inputsPerPage(c) > SLOT_COUNT) return "slots";
  if (c.indicator == IND_SCREEN) {
    if (!haveScreenTag) return "no screen";
    if (c.nScr == 0) c.indicator = IND_NONE;  // no screen kind we can drive
  }

  // Pins: all legal, none twice.
  uint32_t used = 0;
  for (uint8_t g = 0; g < c.nGroups; g++) {
    const KeyGroup &grp = c.grp[g];
    uint8_t pins = grp.matrix ? grp.nRows + grp.nCols : grp.n;
    for (uint8_t k = 0; k < pins; k++) TRY(claim(used, c.kpin[grp.start + k]));
  }
  for (uint8_t e = 0; e < c.nEnc; e++) {
    TRY(claim(used, c.encA[e]));
    TRY(claim(used, c.encB[e]));
    TRY(claim(used, c.encBtn[e]));
  }
  for (uint8_t s = 0; s < c.nSl; s++) TRY(claim(used, c.slPin[s]));
  if (c.indicator == IND_LEDS)
    for (uint8_t k = 0; k < c.pages; k++) {
      if (c.ledPin[k] == NONE) return "leds";
      TRY(claim(used, c.ledPin[k]));
    }
  if (c.indicator == IND_STRIP) {
    if (c.stripPin == NONE) return "strip";
    TRY(claim(used, c.stripPin));
  }
  // Screens (v2.2). I2C screens of one bus (I2C0 or I2C1) share its two pins, so they must name the same pair and
  // different addresses; screens on different buses may even share an address. Parallel LCDs and TFTs need pins of
  // their own. All TFTs share the fixed SPI0 SCK/MOSI pins (claimed once), each needs its own CS, DC, RESET, backlight.
  bool spiClaimed = false;
  for (uint8_t s = 0; s < c.nScr; s++) {
    const Scr &t = c.scr[s];
    if (t.kind >= SCR_SSD1306_64 && t.kind <= SCR_LCD_I2C) {
      bool busUsed = false;
      for (uint8_t j = 0; j < s; j++) {
        const Scr &o = c.scr[j];
        if (o.kind < SCR_SSD1306_64 || o.kind > SCR_LCD_I2C || o.bus != t.bus) continue;
        if (o.sda != t.sda || o.scl != t.scl) return "i2c bus";   // one bus has one pair of pins
        if (o.addr == t.addr) return "i2c addr";
        busUsed = true;
      }
      if (!busUsed) {
        TRY(claim(used, t.sda));
        TRY(claim(used, t.scl));
      }
    } else if (t.kind == SCR_LCD_PAR) {
      for (uint8_t k = 0; k < 6; k++) {
        if (t.pin[k] == NONE) return "lcd pin";
        TRY(claim(used, t.pin[k]));
      }
    } else if (t.kind >= SCR_ST7789 && t.kind <= SCR_ST7735) {
      if (t.cs == NONE || t.dc == NONE) return "tft pin";
      if (!spiClaimed) {
        TRY(claim(used, SPI_SCK_PIN));
        TRY(claim(used, SPI_MOSI_PIN));
        spiClaimed = true;
      }
      TRY(claim(used, t.cs));
      TRY(claim(used, t.dc));
      TRY(claim(used, t.rst));
      TRY(claim(used, t.bl));
    }
  }
  TRY(claim(used, c.buzPin));
  return NULL;
}
