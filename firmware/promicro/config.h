// OpenDesk protocol v2 firmware for the Pro Micro (ATmega32U4): EEPROM layout, device descriptor parser.
// The descriptor format is defined in docs/PROTOCOL-v2.md and crates/opendesk-device/src/descriptor.rs.
#pragma once
#include <Arduino.h>
#include <avr/eeprom.h>
#include <avr/pgmspace.h>

#define FW_NAME "promicro-2.5.0"
#define PROTO_VERSION 2
#define SLOT_SIZE 24      // bytes per stored action
#define DESC_MAX 192      // descriptor blob limit
#define MAX_KEYS 64       // grid keys + encoder push buttons
#define MAX_PINS 18       // distinct usable GPIOs on the Pro Micro
#define MAX_ENC 8
#define MAX_SLIDERS 9
#define MAX_PAGES 8
#define NONE 0xFF

// ---- EEPROM layout (1 KB) ----
//   0       magic (EE_MAGIC)           v1 firmware used 0xD3 here
//   1       layout version
//   2..5    device id, little endian
//   6       stored descriptor length (0 = none, use the built in default)
//   7       CRC-8 of the stored descriptor
//   16..207 descriptor blob (reserved at the full 192 bytes so slots never move when it changes)
//   208..   actions, SLOT_SIZE bytes each
#define EE_MAGIC 0xE2
#define EE_V1_MAGIC 0xD3
#define EE_LAYOUT 1
#define EE_A_MAGIC 0
#define EE_A_LAYOUT 1
#define EE_A_ID 2
#define EE_A_DLEN 6
#define EE_A_DCRC 7
#define EE_A_DESC 16
#define EE_A_SLOTS (EE_A_DESC + DESC_MAX)
#define SLOT_COUNT ((E2END + 1 - EE_A_SLOTS) / SLOT_SIZE)

// Pins a descriptor may use: 0-10, 14-16 and 18-21 (A0-A3). 11, 12, 13 and 17 are not on the board.
#define LEGAL_PINS 0x003DC7FFUL
#define ANALOG_FIRST 18
#define ANALOG_LAST 21

// v2.3: pins 4, 6, 8, 9 and 10 are analog inputs too (A6 to A10), so a slider may use them.
static inline bool isAnalog(uint8_t p) {
  return (p >= ANALOG_FIRST && p <= ANALOG_LAST) || p == 4 || p == 6 || p == 8 || p == 9 || p == 10;
}

// Page indicators
#define IND_NONE 0
#define IND_LEDS 1
#define IND_STRIP 2
#define IND_SCREEN 3

#define STRIP_MAX 16      // longest WS2812 strip we drive (interrupts are off while a frame is sent)

// Screen kinds this firmware can drive (the hello `screens=` token).
#define SCR_NONE 0
#define SCR_SSD1306_64 1
#define SCR_SSD1306_32 2
#define SCR_SH1106 3
#define SCR_LCD_I2C 4
#define SCR_LCD_PAR 5
#define SCREENS_TOKEN "1,2,3,4,5"

#define MAX_SCR 2         // v2.2: screens driven at once (one I2C bus, so two I2C screens need different addresses)
enum { SM_NORMAL, SM_LOGO, SM_MSG };  // what a screen shows: normal content, the boot logo, "App not found"

// One screen: its configuration and the little state the drivers keep for it.
struct Scr {
  uint8_t kind;      // SCR_*; SCR_NONE for an unused slot
  uint8_t addr;      // I2C address (I2C screens)
  uint8_t flip;      // OLEDs: draw turned 180 degrees
  uint8_t cols, rows;
  uint8_t pin[6];    // parallel LCD: rs, en, d4..d7
  bool ok;           // answered at boot
  bool dark;         // I2C LCD: backlight off
  uint8_t mode;      // SM_*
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
  uint8_t kpin[MAX_PINS];  // direct: one pin per key; matrix: row pins then column pins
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
  uint8_t fill;            // v2.1: light every LED / pixel up to the current page instead of only its own
  uint8_t stripPin, stripCount;
  uint8_t nScr;            // screens we can drive, in descriptor order (screen 0 first)
  Scr scr[MAX_SCR];
  uint8_t buzPin, buzFlags;
  uint8_t model, custom;   // v2.5: which OpenDesk model this was set up as (1 to 5, 0 none), and if it has more
  char name[21];
};

static inline uint8_t inputsPerPage(const Cfg &c) { return c.nKeys + 2 * c.nEnc; }

// HD44780 DDRAM address of the first cell of `row`. Rows 0 and 1 are 0x00 and 0x40 on every module; on the
// 4 row modules, rows 2 and 3 continue rows 0 and 1, so they start `cols` further on: 0x14 and 0x54 on a
// 20x4 (WH2004A), 0x10 and 0x50 on a 16x4.
static inline uint8_t lcdRowAddr(uint8_t cols, uint8_t row) {
  switch (row) {
    case 0: return 0x00;
    case 1: return 0x40;
    case 2: return cols;
    default: return 0x40 + cols;
  }
}

// ---- UI sounds (v2.1 `BS <id>`) ----
// A sound is a few notes: frequency (0 = silence), length in ms, and `quiet` (reduced duty where the buzzer
// pin has hardware PWM, otherwise cut to 20 ms). The sequencer in promicro.ino plays them without blocking.
struct Note { uint16_t hz; uint16_t ms; uint8_t quiet; };
#define SOUND_MAX 6
static const Note PROGMEM NOTES[] = {
  {2000, 6, 0},                              // 1 click
  {1500, 4, 0},                              // 2 tick
  {2200, 35, 1},                             // 3 confirm
  {1600, 25, 0}, {1100, 35, 0},              // 4 back
  {300, 80, 0}, {0, 50, 0}, {300, 80, 0},    // 5 error
  {1200, 50, 0}, {1800, 50, 0}, {2400, 50, 0},  // 6 boot
};
static const uint8_t PROGMEM SOUND_FIRST[SOUND_MAX] = {0, 1, 2, 3, 5, 8};
static const uint8_t PROGMEM SOUND_LEN[SOUND_MAX] = {1, 1, 1, 2, 3, 3};

// CRC-8, polynomial 0x07, initial 0 (same as descriptor::crc8 in Rust).
static uint8_t crc8(const uint8_t *d, uint8_t n) {
  uint8_t crc = 0;
  while (n--) {
    crc ^= *d++;
    for (uint8_t i = 0; i < 8; i++) crc = (crc & 0x80) ? (crc << 1) ^ 0x07 : (crc << 1);
  }
  return crc;
}

// The built in default: the 15 key direct wired deck (Descriptor::factory_promicro() in Rust).
static const uint8_t PROGMEM FACTORY_DESC[] = {
  'O', 'D', 1, 38,
  1, 8, 'O', 'p', 'e', 'n', 'D', 'e', 's', 'k',
  2, 1, 1,
  3, 2, 3, 5,
  4, 15, 2, 3, 4, 5, 6, 7, 8, 9, 10, 16, 14, 15, 18, 19, 20,
  8, 2, 1, 0,
};
#define FACTORY_LEN (sizeof(FACTORY_DESC))

// Claims `pin` for something; returns an error text (in flash) or NULL.
static const char *claim(uint32_t &used, uint8_t pin) {
  if (pin == NONE) return NULL;
  if (pin > 31 || !((LEGAL_PINS >> pin) & 1)) return PSTR("pin");
  if ((used >> pin) & 1) return PSTR("dup pin");
  used |= 1UL << pin;
  return NULL;
}

#define TRY(x) do { const char *e_ = (x); if (e_) return e_; } while (0)

// Parses and checks a descriptor blob into `c`. Returns NULL when it is valid, otherwise a reason
// (a PROGMEM string). Unknown tags are skipped, and unknown screen kinds are ignored, as the spec asks.
static const char *parseDesc(const uint8_t *b, uint8_t len, Cfg &c) {
  memset(&c, 0, sizeof(c));
  c.role = 1;
  c.pages = 1;
  c.stripPin = c.buzPin = NONE;
  for (uint8_t i = 0; i < MAX_ENC; i++) c.encBtn[i] = NONE;
  strcpy_P(c.name, PSTR("OpenDesk"));

  if (len < 4 || len > DESC_MAX) return PSTR("length");
  if (b[0] != 'O' || b[1] != 'D') return PSTR("magic");
  if (b[2] != 1) return PSTR("version");
  if (b[3] != len - 4) return PSTR("length");

  bool haveGrid = false, haveScreenTag = false, haveLayout = false;
  uint8_t nPins = 0;
  uint8_t i = 4;
  while (i + 2 <= len) {
    uint8_t tag = b[i], n = b[i + 1];
    if (i + 2 + n > len) return PSTR("truncated");
    const uint8_t *v = b + i + 2;
    i += 2 + n;
    switch (tag) {
      case 1: {  // name
        if (n < 1 || n > 20) return PSTR("name");
        for (uint8_t k = 0; k < n; k++) {
          if (v[k] < 0x20 || v[k] > 0x7E) return PSTR("name");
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
        if (c.nGroups >= MAX_GROUPS || nPins + n > MAX_PINS || c.nGrid + n > MAX_KEYS) return PSTR("keys");
        if (!n) break;
        KeyGroup &g = c.grp[c.nGroups++];
        g.matrix = 0;
        g.start = nPins;
        g.first = c.nGrid;
        g.n = n;
        memcpy(c.kpin + nPins, v, n);
        nPins += n;
        c.nGrid += n;
        break;
      }
      case 5: {  // keys, matrix
        if (n < 3) return PSTR("matrix");
        uint8_t nr = v[1], nc = v[2];
        if (v[0] > 2 || nr < 1 || nc < 1 || n != 3 + nr + nc) return PSTR("matrix");
        if (c.nGroups >= MAX_GROUPS || nPins + nr + nc > MAX_PINS || c.nGrid + nr * nc > MAX_KEYS) return PSTR("keys");
        for (uint8_t k = 0; k < nr + nc; k++)
          if (v[3 + k] == NONE) return PSTR("matrix");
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
        if (c.nEnc >= MAX_ENC) return PSTR("encoders");
        c.encA[c.nEnc] = v[0];
        c.encB[c.nEnc] = v[1];
        c.encBtn[c.nEnc] = v[2];
        c.encFlags[c.nEnc] = v[3];
        if (v[0] == NONE || v[1] == NONE) return PSTR("encoder");
        c.nEnc++;
        break;
      case 7:  // slider
        if (n < 2) break;
        if (c.nSl >= MAX_SLIDERS) return PSTR("sliders");
        if (!isAnalog(v[0])) return PSTR("slider pin");
        c.slPin[c.nSl] = v[0];
        c.slFlags[c.nSl] = v[1];
        c.nSl++;
        break;
      case 8: {  // pages
        if (n < 2) break;
        if (v[0] < 1 || v[0] > MAX_PAGES) return PSTR("pages");
        c.pages = v[0];
        c.indicator = IND_NONE;
        c.fill = 0;
        switch (v[1]) {
          case 1:
            if (n < 3 || n - 3 != c.pages) return PSTR("leds");
            memcpy(c.ledPin, v + 2, c.pages);
            c.ledLow = v[n - 1] & 1;
            c.fill = (v[n - 1] >> 1) & 1;
            c.indicator = IND_LEDS;
            break;
          case 2:
            if (n < 4) return PSTR("strip");
            c.stripPin = v[2];
            c.stripCount = v[3];
            c.fill = n >= 5 ? (v[4] >> 1) & 1 : 0;  // the flags byte is optional; without it: single mode
            if (c.stripCount < c.pages || c.stripCount > STRIP_MAX) return PSTR("strip");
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
      case 9: {  // screen (v2.2: the tag may repeat; screen 0 is the first one we can drive)
        haveScreenTag = true;
        if (n < 1) break;
        Scr sc;
        memset(&sc, 0, sizeof(sc));
        uint8_t kind = v[0];
        const uint8_t *p = v + 1;
        uint8_t pn = n - 1;
        if (kind >= 1 && kind <= 3) {
          if (pn < 3) return PSTR("screen");
          if (p[0] < 0x08 || p[0] > 0x77) return PSTR("addr");
          sc.kind = kind;
          sc.addr = p[0];
          sc.flip = pn > 3 && (p[3] & 1);  // v2.4: mounted upside down
          sc.cols = 16;
          sc.rows = (kind == SCR_SSD1306_32) ? 4 : 8;
        } else if (kind == SCR_LCD_I2C) {
          if (pn < 5) return PSTR("screen");
          if (p[0] < 0x08 || p[0] > 0x77) return PSTR("addr");
          if (p[1] < 8 || p[1] > 40 || p[2] < 1 || p[2] > 4) return PSTR("lcd size");
          sc.kind = kind;
          sc.addr = p[0];
          sc.cols = p[1];
          sc.rows = p[2];
        } else if (kind == SCR_LCD_PAR) {
          if (pn < 8) return PSTR("screen");
          if (p[0] < 8 || p[0] > 40 || p[1] < 1 || p[1] > 4) return PSTR("lcd size");
          sc.kind = kind;
          sc.cols = p[0];
          sc.rows = p[1];
          memcpy(sc.pin, p + 2, 6);
        }
        // anything else (TFTs, custom) is ignored and not counted; so is a screen beyond MAX_SCR
        if (sc.kind == SCR_NONE || c.nScr >= MAX_SCR) break;
        if (sc.kind <= SCR_LCD_I2C)  // the one I2C bus: no two devices on the same address
          for (uint8_t k = 0; k < c.nScr; k++)
            if (c.scr[k].kind <= SCR_LCD_I2C && c.scr[k].addr == sc.addr) return PSTR("dup addr");
        c.scr[c.nScr++] = sc;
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
  // v2.1: no grid keys at all (grid 0,0, no keys tag or an empty one) is allowed for a pure media display:
  // role exactly 2 and at least one encoder. v2.4: or for a deck with sliders. Anything else needs at least one key.
  if (c.nGrid == 0 && c.nSl == 0 && !(c.role == 2 && c.nEnc >= 1)) return PSTR("keys");
  if (c.nKeys > MAX_KEYS) return PSTR("keys");
  bool single = c.nGroups == 1 && !haveLayout;
  bool matrix = c.nGroups && c.grp[0].matrix;
  if (!haveGrid) {
    c.gridRows = matrix ? c.grp[0].nRows : (c.nGrid ? 1 : 0);
    c.gridCols = matrix ? c.grp[0].nCols : c.nGrid;
  }
  if (c.nGrid == 0) {
    if (c.gridRows || c.gridCols) return PSTR("grid");
  } else if (!single) {
    if ((uint16_t)c.gridRows * c.gridCols < c.nGrid) return PSTR("grid");
  } else if (matrix ? (c.gridRows != c.grp[0].nRows || c.gridCols != c.grp[0].nCols) : (c.gridRows * c.gridCols != c.nGrid)) {
    return PSTR("grid");
  }
  if ((uint16_t)c.pages * inputsPerPage(c) > SLOT_COUNT) return PSTR("slots");
  if (c.indicator == IND_SCREEN) {
    if (!haveScreenTag) return PSTR("no screen");
    if (c.nScr == 0) c.indicator = IND_NONE;  // screen kind we cannot drive
  }

  // Pins: all legal, none twice. The I2C screens use the fixed pins 2 (SDA) and 3 (SCL).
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
      if (c.ledPin[k] == NONE) return PSTR("leds");
      TRY(claim(used, c.ledPin[k]));
    }
  if (c.indicator == IND_STRIP) {
    if (c.stripPin == NONE) return PSTR("strip");
    TRY(claim(used, c.stripPin));
  }
  bool i2c = false;
  for (uint8_t k = 0; k < c.nScr; k++) {
    if (c.scr[k].kind <= SCR_LCD_I2C) {
      i2c = true;
    } else {
      for (uint8_t j = 0; j < 6; j++) {
        if (c.scr[k].pin[j] == NONE) return PSTR("lcd pin");
        TRY(claim(used, c.scr[k].pin[j]));
      }
    }
  }
  if (i2c) {  // every I2C screen shares pins 2 (SDA) and 3 (SCL)
    TRY(claim(used, 2));
    TRY(claim(used, 3));
  }
  TRY(claim(used, c.buzPin));
  return NULL;
}
