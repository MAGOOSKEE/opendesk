// OpenDesk firmware, protocol v2, for the Pro Micro (ATmega32U4).
//
// One generic firmware: the pins, key layout, encoders, sliders, pages, screen and buzzer come from a device
// descriptor that the OpenDesk app writes over the serial port (CR/CW/CC/CZ). See docs/PROTOCOL-v2.md.
//
// USB: HID keyboard (NKRO) + HID consumer control + CDC serial (115200 baud, DTR high to receive events).
// Build: Arduino AVR core, board "Arduino Leonardo", library "HID-Project". See README.md.
//
// Files: config.h (EEPROM layout, descriptor parser, sound table), display.h + font.h (screens), splash.h + opendesk_logo.h
// (boot logo, "App not found"), sounds.h (buzzer sequencer), ws2812.h (LED strip).

#include <avr/wdt.h>
#include <avr/eeprom.h>
#include <avr/pgmspace.h>
#include "HID-Project.h"
#include "config.h"
#include "display.h"
#include "ws2812.h"
#include "splash.h"        // boot logo and "App not found" (uses opendesk_logo.h, a copy of firmware/common/opendesk_logo.h)

#define DEBOUNCE_MS 5
#define SLIDER_DEADBAND 3
#define LINE_MAX 100          // longest command line we accept (spec: hosts never send more than ~80)
#define NAME_LEN 12

// Disable the watchdog as early as possible: we use it to reboot, and it stays armed across the reset.
#ifdef __AVR__
void wdtEarly(void) __attribute__((naked, used, section(".init3")));
void wdtEarly(void) {
  MCUSR = 0;
  wdt_disable();
}
#endif

struct Slot {
  uint8_t type;      // 0 none, 1 key combo, 2 media key, 3 type text, 4 PC action, 5 page
  uint8_t mods;
  uint16_t code;
  uint8_t len;
  char text[SLOT_SIZE - 5];
};
static_assert(sizeof(Slot) == SLOT_SIZE, "slot size");

// ---- state ----

static Cfg cfg;
#include "sounds.h"      // the buzzer sequencer (needs the global `cfg`)
static uint8_t stage[DESC_MAX];   // descriptor staging buffer (CW writes here, CC commits it); also scratch at boot
static uint8_t descLen;           // length of the active descriptor
static bool descStored;           // false: the built in default is active
static uint32_t devId;

static uint8_t page = 0;
static bool hostOwnsScreen = false;     // role 1: the host sent TC on screen 0 since the last page change
static uint8_t selScr = 0;              // v2.2: the screen TC / TW / TB / TL address (TS); 0 after power up
static uint16_t splashT0;               // millis() when the boot logo went up
static uint16_t dtrLowT0;               // millis() when DTR was last seen high (or at boot)
static bool hostSeen = false;           // DTR has been high at least once since power up
static uint8_t stripLevel = 255;
static char pageName[MAX_PAGES][NAME_LEN];

static uint8_t keyRaw[MAX_KEYS / 8], keyDown[MAX_KEYS / 8], keyAct[MAX_KEYS / 8];
static uint8_t keyStamp[MAX_KEYS];

static volatile int8_t encAcc[MAX_ENC];

static uint16_t slFilt[MAX_SLIDERS];    // smoothed value x16, 0xFFFF until the first sample
static int16_t slSent[MAX_SLIDERS];     // last value sent, -1 = none yet
static uint8_t slNext = 0, slReport = 0;
static uint8_t slSampleAt = 0;
static uint8_t slSendAt = 0;

static bool wasDtr = false;
static bool txStuck = false;

static inline bool getBit(const uint8_t *a, uint8_t i) { return a[i >> 3] & (1 << (i & 7)); }
static inline void setBit(uint8_t *a, uint8_t i, bool v) {
  if (v) a[i >> 3] |= (1 << (i & 7)); else a[i >> 3] &= ~(1 << (i & 7));
}

static inline uint16_t slotAddr(uint16_t i) { return EE_A_SLOTS + i * SLOT_SIZE; }

// ---- serial output (never blocks for long when the host stops reading) ----

static char ob[48];
static uint8_t obn = 0;

static void sendRaw(const char *p, uint8_t n) {
  if (txStuck) {
    if (Serial.availableForWrite() < 32) return;
    txStuck = false;
  }
  uint8_t t0 = (uint8_t)millis();
  while (n) {
    int sp = Serial.availableForWrite();
    if (sp <= 0) {
      if ((uint8_t)((uint8_t)millis() - t0) > 20) { txStuck = true; return; }
      continue;
    }
    uint8_t k = n < sp ? n : sp;
    Serial.write((const uint8_t *)p, k);
    p += k;
    n -= k;
  }
}

static void oflush() { if (obn) { sendRaw(ob, obn); obn = 0; } }
static void oc(char c) { if (obn == sizeof(ob)) oflush(); ob[obn++] = c; }
static void osP(const char *p) { char c; while ((c = pgm_read_byte(p++))) oc(c); }
static void oeol() { oc('\n'); oflush(); Serial.flush(); }
static void onum(uint16_t v) {
  char t[5];
  uint8_t n = 0;
  do { t[n++] = '0' + v % 10; v /= 10; } while (v);
  while (n) oc(t[--n]);
}
static void osnum(int16_t v) { if (v < 0) { oc('-'); v = -v; } onum(v); }
static void ohex(uint8_t b) { oc("0123456789ABCDEF"[b >> 4]); oc("0123456789ABCDEF"[b & 15]); }
static void err(const char *why_P) { osP(PSTR("ERR ")); osP(why_P); oeol(); }
static void ok() { osP(PSTR("OK")); oeol(); }

static inline bool canSend() { return Serial.dtr() && !txStuck; }

// ---- events ----

static void emitK(uint8_t i, bool down) {
  if (!canSend()) return;
  osP(PSTR("K "));
  onum(i);
  osP(down ? PSTR(" 1") : PSTR(" 0"));
  oeol();
}

static void emitR(uint8_t e, int8_t d) {
  if (!canSend()) return;
  osP(PSTR("R "));
  onum(e);
  oc(' ');
  osnum(d);
  oeol();
}

static void emitA(uint8_t i, uint16_t v) {
  if (!canSend()) return;
  osP(PSTR("A "));
  onum(i);
  oc(' ');
  onum(v);
  oeol();
}

static void emitP() {
  if (!canSend()) return;
  osP(PSTR("P "));
  onum(page);
  oeol();
}

// ---- storage ----

static void zeroSlotHeader(uint16_t i) {
  for (uint8_t b = 0; b < 5; b++) eeprom_update_byte((uint8_t *)(slotAddr(i) + b), 0);
}

// The factory map: the first keys of page 0 send F13.., everything else is none.
// Only the 5 header bytes of a "none" slot are cleared (a full clear would take seconds of EEPROM writes).
static void factorySlots() {
  for (uint16_t i = 0; i < SLOT_COUNT; i++) zeroSlotHeader(i);
  for (uint8_t i = 0; i < cfg.nKeys && i < 12; i++) {
    uint16_t a = slotAddr(i);
    eeprom_update_byte((uint8_t *)a, 1);
    eeprom_update_byte((uint8_t *)(a + 2), 0x68 + i);
  }
}

// Turns a v1 firmware's 15 slots of 32 bytes into slots of SLOT_SIZE bytes, so an upgraded deck keeps its map.
// Done from the last slot to the first: slot i of the new layout never overlaps an old slot below i.
static void migrateV1() {
  for (int8_t i = 14; i >= 0; i--) {
    uint8_t s[32];
    eeprom_read_block(s, (const void *)(8 + 32 * i), 32);
    if (s[0] > 5) s[0] = 0;
    if (s[4] > SLOT_SIZE - 5) s[4] = SLOT_SIZE - 5;
    eeprom_update_block(s, (void *)slotAddr(i), SLOT_SIZE);
  }
  for (uint16_t i = 15; i < SLOT_COUNT; i++) zeroSlotHeader(i);
}

static uint32_t makeId() {
  // No unique id on the ATmega32U4: mix the noise of the floating analog inputs with timer jitter.
  uint32_t h = 0x811C9DC5UL ^ micros();
  for (uint8_t i = 0; i < 48; i++) {
    h ^= (uint32_t)analogRead(ANALOG_FIRST + (i & 3)) + ((uint32_t)i << 10);
    h = (h << 7) | (h >> 25);
    h *= 2654435761UL;
    h ^= micros();
    delayMicroseconds(13 + i);
  }
  if (h == 0 || h == 0xFFFFFFFFUL) h ^= 0xA5A5A5A5UL;
  return h;
}

static void bootConfig() {
  uint8_t magic = eeprom_read_byte((const uint8_t *)EE_A_MAGIC);
  bool formatted = magic == EE_MAGIC;
  uint8_t len = formatted ? eeprom_read_byte((const uint8_t *)EE_A_DLEN) : 0;
  bool good = false;
  if (len >= 4 && len <= DESC_MAX) {
    eeprom_read_block(stage, (const void *)EE_A_DESC, len);
    good = crc8(stage, len) == eeprom_read_byte((const uint8_t *)EE_A_DCRC) && parseDesc(stage, len, cfg) == NULL;
  }
  if (!good) {
    len = FACTORY_LEN;
    memcpy_P(stage, FACTORY_DESC, len);
    parseDesc(stage, len, cfg);
  }
  descStored = good;
  descLen = len;

  if (!formatted) {
    // First boot (or a v1 deck, or an unused chip): make the id, set up the slots, then the header last.
    uint32_t id = makeId();
    if (magic == EE_V1_MAGIC) migrateV1(); else factorySlots();
    eeprom_update_dword((uint32_t *)EE_A_ID, id);
    eeprom_update_byte((uint8_t *)EE_A_DLEN, 0);
    eeprom_update_byte((uint8_t *)EE_A_DCRC, 0);
    eeprom_update_byte((uint8_t *)EE_A_LAYOUT, EE_LAYOUT);
    eeprom_update_byte((uint8_t *)EE_A_MAGIC, EE_MAGIC);
  }
  devId = eeprom_read_dword((const uint32_t *)EE_A_ID);
}

// ---- screen as page indicator ----

// The page indicator "screen" is always screen 0.
static bool autoDraw() { return (cfg.role & 1) && cfg.indicator == IND_SCREEN && cfg.nScr; }

static void drawPage() {
  char t[41];
  Scr &S = cfg.scr[0];
  uint8_t cols = S.cols;
  memset(t, ' ', cols);
  memcpy_P(t, PSTR("PAGE "), 5);
  t[5] = '1' + page;
  t[6] = '/';
  t[7] = '0' + cfg.pages;
  scrText(S, 0, 0, t, cols);
  memset(t, ' ', cols);
  for (uint8_t k = 0; k < NAME_LEN && k < cols && pageName[page][k]; k++) t[k] = pageName[page][k];
  scrText(S, 1, 0, t, cols);
}

static void showIndicator() {
  switch (cfg.indicator) {
    case IND_LEDS:
      for (uint8_t i = 0; i < cfg.pages; i++) digitalWrite(cfg.ledPin[i], (cfg.fill ? i <= page : i == page) ^ cfg.ledLow);
      break;
    case IND_STRIP:
      ws2812Show(cfg.stripPin, cfg.stripCount, page, cfg.fill, stripLevel);
      break;
    case IND_SCREEN:
      if (autoDraw() && cfg.scr[0].mode == SM_NORMAL) {  // while the logo or the message is up, the page is drawn when it leaves
        scrClear(cfg.scr[0]);
        drawPage();
      }
      break;
  }
}

// ---- boot logo and "App not found" (v2.1) ----
// The logo goes up at power on for about 2 s. After that, with no host (DTR low and never seen), the screen says
// "App not found". A deck (role 1) shows that only at power up, until a host has been seen once. A media display
// (role bit 2) also shows it whenever DTR has been low for more than 3 s, and drops it when the host returns.
// The message and the logo give way the moment the host draws something (TC, TW, TB) or DTR goes high.

static void enterNormal(uint8_t n) {
  Scr &S = cfg.scr[n];
  S.mode = SM_NORMAL;
  scrClear(S);
  if (n == 0) {
    hostOwnsScreen = false;
    if (autoDraw()) drawPage();
  }
}

static void leaveSplash(uint8_t n) { if (cfg.scr[n].mode != SM_NORMAL) enterNormal(n); }

// Every screen follows the same rules (v2.2), each with its own state.
static void splashPoll(bool dtr) {
  uint16_t now = (uint16_t)millis();
  if (dtr) { hostSeen = true; dtrLowT0 = now; }
  for (uint8_t n = 0; n < cfg.nScr; n++) {
    Scr &S = cfg.scr[n];
    switch (S.mode) {
      case SM_LOGO:
        if ((uint16_t)(now - splashT0) >= 2000) {
          if (dtr || hostSeen) enterNormal(n);
          else { S.mode = SM_MSG; splashNotFound(S); }
        }
        break;
      case SM_MSG:
        if (dtr) enterNormal(n);
        break;
      default:
        if (S.ok && (cfg.role & 2) && !dtr && (uint16_t)(now - dtrLowT0) > 3000) {
          S.mode = SM_MSG;
          splashNotFound(S);
        }
    }
  }
}

// ---- actions ----

static void setMods(uint8_t mods, bool down) {
  for (uint8_t b = 0; b < 4; b++) {
    if (mods & (1 << b)) {
      KeyboardKeycode k = (KeyboardKeycode)(0xE0 + b);  // HID modifier usages E0..E3 in bit order
      if (down) NKROKeyboard.add(k); else NKROKeyboard.remove(k);
    }
  }
}

static void releaseHeld();

static bool changePage(uint8_t n) {
  if (n >= cfg.pages || n == page) return false;
  releaseHeld();  // let go of everything pressed on the old page first
  page = n;
  hostOwnsScreen = false;
  showIndicator();
  if (cfg.buzFlags & 1) soundPlay(1);  // click
  return true;
}

static void pageAction(uint16_t code) {
  bool changed;
  if (code == 0) changed = changePage((page + 1) % cfg.pages);
  else if (code == 1) changed = changePage((page + cfg.pages - 1) % cfg.pages);
  else changed = (code - 2 < cfg.pages) && changePage(code - 2);
  if (changed) emitP();
}

// v2.3 `MU 1`: the app is testing the controls, so pressing and turning type nothing.
static bool muted = false;

static void runSlot(uint8_t input, bool down) {
  if (muted && down) return;
  uint16_t idx = (uint16_t)page * inputsPerPage(cfg) + input;
  if (idx >= SLOT_COUNT) return;
  Slot s;
  eeprom_read_block(&s, (const void *)slotAddr(idx), SLOT_SIZE);
  switch (s.type) {
    case 1:
      if (down) {
        setMods(s.mods, true);
        if (s.code && s.code < 0x100) NKROKeyboard.add((KeyboardKeycode)s.code);
      } else {
        if (s.code && s.code < 0x100) NKROKeyboard.remove((KeyboardKeycode)s.code);
        setMods(s.mods, false);
      }
      NKROKeyboard.send();
      break;
    case 2:
      if (down) Consumer.press((ConsumerKeycode)s.code); else Consumer.release((ConsumerKeycode)s.code);
      break;
    case 3:
      if (down) {
        uint8_t n = s.len > sizeof(s.text) ? sizeof(s.text) : s.len;
        for (uint8_t k = 0; k < n; k++)
          if ((uint8_t)s.text[k] >= 0x20 && (uint8_t)s.text[k] < 0x7F) NKROKeyboard.write((uint8_t)s.text[k]);
      }
      break;
    case 5:
      if (down) pageAction(s.code);
      break;
    default:
      break;  // none, or a PC action: the host sees the event
  }
}

static void releaseHeld() {
  for (uint8_t k = 0; k < cfg.nKeys; k++)
    if (getBit(keyAct, k)) {
      setBit(keyAct, k, false);
      runSlot(k, false);
    }
}

static void onKey(uint8_t i, bool down) {
  emitK(i, down);
  if (down) {
    setBit(keyAct, i, true);
    runSlot(i, true);
  } else if (getBit(keyAct, i)) {
    setBit(keyAct, i, false);
    runSlot(i, false);
  }
}

static void onRotate(uint8_t e, int8_t d) {
  emitR(e, d);
  uint8_t input = cfg.nKeys + 2 * e + (d < 0 ? 1 : 0);
  for (uint8_t n = d < 0 ? -d : d; n; n--) {  // one press and release per detent
    runSlot(input, true);
    delay(2);
    runSlot(input, false);
  }
}

// ---- keys ----

static void keyStep(uint8_t i, bool down, uint8_t now8) {
  if (down != getBit(keyRaw, i)) {
    setBit(keyRaw, i, down);
    keyStamp[i] = now8;
  } else if (down != getBit(keyDown, i) && (uint8_t)(now8 - keyStamp[i]) >= DEBOUNCE_MS) {
    setBit(keyDown, i, down);
    onKey(i, down);
  }
}

// Matrix scan: one line is driven low at a time and the other side is read with pull ups. With the diode
// anode on the row (mode 2) the columns are driven and the rows read; otherwise rows are driven.
static void scanMatrix(const KeyGroup &g, uint8_t *down) {
  bool colsDriven = g.diode == 2;
  uint8_t nd = colsDriven ? g.nCols : g.nRows;
  uint8_t nr = colsDriven ? g.nRows : g.nCols;
  const uint8_t *pins = cfg.kpin + g.start;
  const uint8_t *dp = colsDriven ? pins + g.nRows : pins;
  const uint8_t *rp = colsDriven ? pins : pins + g.nRows;
  for (uint8_t d = 0; d < nd; d++) {
    pinMode(dp[d], OUTPUT);
    digitalWrite(dp[d], LOW);
    delayMicroseconds(8);
    for (uint8_t r = 0; r < nr; r++)
      if (digitalRead(rp[r]) == LOW) {
        uint8_t idx = colsDriven ? r * g.nCols + d : d * g.nCols + r;
        setBit(down, g.first + idx, true);
      }
    pinMode(dp[d], INPUT);  // back to high impedance
  }
}

static void scanKeys() {
  static uint8_t lastMs = 0;
  uint8_t now8 = (uint8_t)millis();
  bool tick = now8 != lastMs;  // matrices are scanned once a millisecond
  uint8_t down[MAX_KEYS / 8];
  if (tick) {
    lastMs = now8;
    memset(down, 0, sizeof(down));
  }
  for (uint8_t n = 0; n < cfg.nGroups; n++) {
    const KeyGroup &g = cfg.grp[n];
    if (g.matrix) {
      if (!tick) continue;
      scanMatrix(g, down);
      for (uint8_t k = 0; k < g.n; k++) keyStep(g.first + k, getBit(down, g.first + k), now8);
    } else {
      for (uint8_t k = 0; k < g.n; k++)
        if (cfg.kpin[g.start + k] != NONE) keyStep(g.first + k, digitalRead(cfg.kpin[g.start + k]) == LOW, now8);
    }
  }
  for (uint8_t x = 0; x < cfg.nX; x++) keyStep(cfg.nGrid + x, digitalRead(cfg.xpin[x]) == LOW, now8);
}

// ---- encoders ----
// Sampled at ~1 kHz from the Timer0 compare interrupt, so a slow screen write or typed text can never make
// us miss a step. Decoder: every valid transition of the A/B Gray code counts +1 or -1; when the pins come
// to rest (11, or 11 and 00 in half step mode) the net count is judged: a full detent (at least 3 of 4
// counts, or 2 of 2) fires exactly one step, anything less (contact bounce, back and forth jitter) fires
// nothing, and the count restarts, so it resyncs at every detent and can never drift or double count.
// A lost sample (a jump of two positions) is assumed to continue in the last direction.
// Clockwise is A leading B: 11 -> 01 -> 00 -> 10 -> 11 with pins read as (A << 1) | B.

static const uint8_t PROGMEM ENC_POS[4] = {2, 1, 3, 0};  // pin state -> position along the clockwise cycle
static const uint8_t PROGMEM ENC_AT[4] = {3, 1, 0, 2};   // position -> pin state

static uint8_t encPrev[MAX_ENC];
static int8_t encCnt[MAX_ENC];
static int8_t encDir[MAX_ENC];

static void encMove(uint8_t e, uint8_t pins, int8_t dir) {
  encPrev[e] = pins;
  encCnt[e] += dir;
  encDir[e] = dir;
  bool half = cfg.encFlags[e] & 2;
  if (pins == 3 || (half && pins == 0)) {  // at rest: judge the detent
    int8_t c = encCnt[e];
    encCnt[e] = 0;
    int8_t need = half ? 2 : 3;
    if (c >= need || c <= -need) {
      bool cw = (c > 0) != ((cfg.encFlags[e] & 1) != 0);
      encAcc[e] += cw ? 1 : -1;
    }
  }
}

static inline uint8_t encPins(uint8_t e) { return (digitalRead(cfg.encA[e]) << 1) | digitalRead(cfg.encB[e]); }

ISR(TIMER0_COMPA_vect) {
  for (uint8_t e = 0; e < cfg.nEnc; e++) {
    uint8_t cur = encPins(e), prev = encPrev[e];
    if (cur == prev) continue;
    uint8_t pc = pgm_read_byte(&ENC_POS[cur]), pp = pgm_read_byte(&ENC_POS[prev]);
    uint8_t d = (pc - pp) & 3;
    if (d == 2) {
      if (encDir[e]) {
        encMove(e, pgm_read_byte(&ENC_AT[(pp + (encDir[e] > 0 ? 1 : 3)) & 3]), encDir[e]);
        encMove(e, cur, encDir[e]);
      } else {  // direction unknown: just take the new position
        encPrev[e] = cur;
        encCnt[e] = 0;
      }
    } else {
      encMove(e, cur, d == 1 ? 1 : -1);
    }
  }
}

static void pollEncoders() {
  for (uint8_t e = 0; e < cfg.nEnc; e++) {
    noInterrupts();
    int8_t d = encAcc[e];
    encAcc[e] = 0;
    interrupts();
    if (d) onRotate(e, d);
  }
}

// ---- sliders ----

static uint16_t sliderValue(uint8_t i) {
  uint16_t v = (slFilt[i] + 8) >> 4;
  if (v > 1023) v = 1023;
  if (cfg.slFlags[i] & 1) v = 1023 - v;
  if (v < 3) v = 0;            // snap the ends so 0 and 1023 are reachable
  else if (v > 1020) v = 1023;
  return v;
}

// analogRead() wants A6..A10 for the digital pins that double as analog inputs.
static uint8_t adcPin(uint8_t p) {
  switch (p) {
    case 4: return A6;
    case 6: return A7;
    case 8: return A8;
    case 9: return A9;
    case 10: return A10;
    default: return p;
  }
}

static void pollSliders() {
  if (!cfg.nSl) return;
  uint8_t now8 = (uint8_t)millis();
  if ((uint8_t)(now8 - slSampleAt) >= 4) {
    slSampleAt = now8;
    uint8_t i = slNext;
    slNext = (slNext + 1) % cfg.nSl;
    uint8_t ch = adcPin(cfg.slPin[i]);
    analogRead(ch);                                   // throw away: lets the ADC input settle after a mux change
    uint16_t raw = analogRead(ch);
    if (slFilt[i] == 0xFFFF) slFilt[i] = raw << 4;
    else slFilt[i] += ((int16_t)(raw << 4) - (int16_t)slFilt[i]) >> 2;   // low pass, 1/4 per sample
  }
  if (!canSend() || (uint8_t)(now8 - slSendAt) < 20) return;  // at most 50 events a second in total
  for (uint8_t k = 0; k < cfg.nSl; k++) {
    uint8_t i = (slReport + k) % cfg.nSl;
    if (slFilt[i] == 0xFFFF) continue;
    uint16_t v = sliderValue(i);
    int16_t d = (int16_t)v - slSent[i];
    bool edge = (v == 0 || v == 1023) && slSent[i] != (int16_t)v;
    if (slSent[i] < 0 || d >= SLIDER_DEADBAND || d <= -SLIDER_DEADBAND || edge) {
      slSent[i] = v;
      slReport = (i + 1) % cfg.nSl;
      slSendAt = now8;
      emitA(i, v);
      break;
    }
  }
}

static void onConnect() {
  txStuck = false;
  for (uint8_t i = 0; i < MAX_SLIDERS; i++) slSent[i] = -1;  // report every slider once
  emitP();
}

// ---- commands ----

static void reboot() {
  Serial.flush();
  delay(50);
  USBDevice.detach();
  wdt_enable(WDTO_15MS);
  for (;;) {}
}

static char *nextTok(char *&p) {
  while (*p == ' ') p++;
  if (!*p) return NULL;
  char *t = p;
  while (*p && *p != ' ') p++;
  if (*p) *p++ = 0;
  return t;
}

static bool parseU(const char *s, uint16_t &v) {
  if (!s || !*s) return false;
  uint32_t r = 0;
  for (; *s; s++) {
    if (*s < '0' || *s > '9') return false;
    r = r * 10 + (*s - '0');
    if (r > 65535) return false;
  }
  v = r;
  return true;
}

static int hexVal(char c) {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'A' && c <= 'F') return c - 'A' + 10;
  if (c >= 'a' && c <= 'f') return c - 'a' + 10;
  return -1;
}

// Decodes `hex` into out[]; returns the byte count, or -1 for odd length or a non hex character.
static int hexDecode(const char *hex, uint8_t *out, uint8_t max) {
  uint8_t n = strlen(hex);
  if (n & 1 || n / 2 > max) return -1;
  for (uint8_t i = 0; i < n / 2; i++) {
    int hi = hexVal(hex[2 * i]), lo = hexVal(hex[2 * i + 1]);
    if (hi < 0 || lo < 0) return -1;
    out[i] = (hi << 4) | lo;
  }
  return n / 2;
}

static void cmdHello() {
  osP(PSTR("OK OPENDESK 2 id="));
  ohex(devId >> 24); ohex(devId >> 16); ohex(devId >> 8); ohex(devId);
  osP(PSTR(" name="));
  for (const char *n = cfg.name; *n; n++) oc(*n == ' ' ? '_' : *n);
  osP(PSTR(" fw=" FW_NAME " keys="));
  onum(cfg.nKeys);
  osP(PSTR(" pages="));
  onum(cfg.pages);
  osP(PSTR(" enc="));
  onum(cfg.nEnc);
  osP(PSTR(" sliders="));
  onum(cfg.nSl);
  osP(PSTR(" slot="));
  onum(SLOT_SIZE);
  osP(PSTR(" slots="));
  onum(SLOT_COUNT);
  osP(PSTR(" role="));
  onum(cfg.role);
  osP(PSTR(" cols="));
  onum(cfg.nScr ? cfg.scr[0].cols : 0);
  osP(PSTR(" rows="));
  onum(cfg.nScr ? cfg.scr[0].rows : 0);
  osP(PSTR(" screens=" SCREENS_TOKEN " chip=atmega32u4 groups=4 mute=1 flip=1"));
  if (cfg.buzPin != NONE) osP(PSTR(" sounds=1"));      // BS is understood
  if (cfg.model) {                      // v2.5: nothing is said by a board not set up as a model
    static const char MODELS[5][9] PROGMEM = {"classic", "live", "livelite", "mix", "nano"};
    osP(PSTR(" model="));
    osP(MODELS[cfg.model - 1]);
    osP(PSTR("-m"));
    if (cfg.custom) osP(PSTR(" custom=1"));
  }
  if (cfg.nScr) osP(PSTR(" boot=1"));   // logo and "App not found"
  osP(PSTR(" nscr="));                  // v2.2: how many screens, and the size of each
  onum(cfg.nScr);
  for (uint8_t k = 0; k < cfg.nScr; k++) {
    osP(k ? PSTR(",") : PSTR(" scr="));
    onum(cfg.scr[k].cols);
    oc('x');
    onum(cfg.scr[k].rows);
  }
  oeol();
}

static void cmdReadSlot(char *p) {
  uint16_t i;
  if (!parseU(nextTok(p), i) || i >= SLOT_COUNT) { err(PSTR("index")); return; }
  uint8_t s[SLOT_SIZE];
  eeprom_read_block(s, (const void *)slotAddr(i), SLOT_SIZE);
  osP(PSTR("S "));
  onum(i);
  oc(' ');
  for (uint8_t b = 0; b < SLOT_SIZE; b++) ohex(s[b]);
  oeol();
}

static void cmdWriteSlot(char *p) {
  uint16_t i;
  char *ti = nextTok(p);
  char *hex = nextTok(p);
  if (!parseU(ti, i) || i >= SLOT_COUNT) { err(PSTR("index")); return; }
  if (!hex || strlen(hex) != 2 * SLOT_SIZE) { err(PSTR("format")); return; }
  uint8_t s[SLOT_SIZE];
  if (hexDecode(hex, s, SLOT_SIZE) != SLOT_SIZE) { err(PSTR("hex")); return; }
  eeprom_update_block(s, (void *)slotAddr(i), SLOT_SIZE);
  osP(PSTR("OK "));
  onum(i);
  oeol();
}

static void cmdDescRead(char *p) {
  uint16_t off, len;
  if (!parseU(nextTok(p), off) || !parseU(nextTok(p), len)) { err(PSTR("format")); return; }
  if (len > 32) len = 32;
  osP(PSTR("C "));
  onum(off);
  oc(' ');
  for (uint16_t a = off; a < off + len && a < descLen; a++)
    ohex(descStored ? eeprom_read_byte((const uint8_t *)(EE_A_DESC + a)) : pgm_read_byte(&FACTORY_DESC[a]));
  oeol();
}

static void cmdDescWrite(char *p) {
  uint16_t off;
  char *to = nextTok(p);
  char *hex = nextTok(p);
  if (!parseU(to, off) || !hex) { err(PSTR("format")); return; }
  uint8_t tmp[32];
  int n = hexDecode(hex, tmp, 32);
  if (n < 0) { err(PSTR("hex")); return; }
  if (off + n > DESC_MAX) { err(PSTR("range")); return; }
  memcpy(stage + off, tmp, n);
  ok();
}

static void cmdDescCommit(char *p) {
  uint16_t len, crc;
  if (!parseU(nextTok(p), len) || !parseU(nextTok(p), crc) || crc > 255) { err(PSTR("format")); return; }
  if (len < 4 || len > DESC_MAX) { err(PSTR("length")); return; }
  if (crc8(stage, len) != crc) { err(PSTR("crc")); return; }
  Cfg check;
  const char *why = parseDesc(stage, len, check);
  if (why) { err(why); return; }
  // Store: mark it invalid while the blob is written, valid again at the end. A power cut in between
  // leaves the built in default active, never a half written descriptor.
  eeprom_update_byte((uint8_t *)EE_A_DLEN, 0);
  eeprom_update_block(stage, (void *)EE_A_DESC, len);
  eeprom_update_byte((uint8_t *)EE_A_DCRC, crc);
  eeprom_update_byte((uint8_t *)EE_A_DLEN, len);
  ok();
  reboot();
}

static bool needScreen() {
  if (cfg.scr[selScr].kind == SCR_NONE) { err(PSTR("noscreen")); return false; }
  return true;
}

// Role 1: the firmware owns the screen until the host sends TC.
static bool screenIsHostsToDraw() { return selScr != 0 || !autoDraw() || hostOwnsScreen; }

static void cmdText(char *cmd, char *p) {
  uint16_t a, b, c, d;
  Scr &S = cfg.scr[selScr];
  switch (cmd[1]) {
    case 'S':  // v2.2: choose the screen that TC, TW, TB and TL address
      if (!parseU(nextTok(p), a) || a >= cfg.nScr) { err(PSTR("range")); return; }
      selScr = a;
      ok();
      return;
    case 'C':
      if (!needScreen()) return;
      leaveSplash(selScr);
      scrClear(S);
      if (selScr == 0) hostOwnsScreen = true;
      ok();
      return;
    case 'W': {
      if (!needScreen()) return;
      if (!parseU(nextTok(p), a) || !parseU(nextTok(p), b)) { err(PSTR("format")); return; }
      if (a >= S.rows || b >= S.cols) { err(PSTR("range")); return; }
      uint8_t n = strlen(p);
      if (n > 40) n = 40;
      leaveSplash(selScr);
      if (screenIsHostsToDraw()) scrText(S, a, b, p, n);
      ok();
      return;
    }
    case 'B':
      if (!needScreen()) return;
      if (!parseU(nextTok(p), a) || !parseU(nextTok(p), b) || !parseU(nextTok(p), c) || !parseU(nextTok(p), d)) { err(PSTR("format")); return; }
      if (a >= S.rows || b >= S.cols) { err(PSTR("range")); return; }
      leaveSplash(selScr);
      if (screenIsHostsToDraw()) scrBar(S, a, b, c > 255 ? 255 : c, d > 100 ? 100 : d);
      ok();
      return;
    case 'N': {
      if (!parseU(nextTok(p), a) || a >= cfg.pages) { err(PSTR("range")); return; }
      memset(pageName[a], 0, NAME_LEN);
      for (uint8_t k = 0, o = 0; p[k] && o < NAME_LEN; k++)
        if ((uint8_t)p[k] >= 0x20 && (uint8_t)p[k] < 0x7F) pageName[a][o++] = p[k];
      if (a == page && autoDraw() && !hostOwnsScreen && cfg.scr[0].mode == SM_NORMAL) drawPage();
      ok();
      return;
    }
    case 'L':
      if (!parseU(nextTok(p), a) || a > 255) { err(PSTR("format")); return; }
      if (S.kind == SCR_NONE && !(selScr == 0 && cfg.indicator == IND_STRIP)) { err(PSTR("noscreen")); return; }
      if (selScr == 0) {  // the strip belongs to screen 0
        stripLevel = a;
        if (cfg.indicator == IND_STRIP) showIndicator();
      }
      scrLevel(S, a);
      ok();
      return;
  }
  err(PSTR("unknown"));
}

static void handle(char *l) {
  char *p = l;
  char *cmd = nextTok(p);
  if (!cmd) return;
  if (!strcmp_P(cmd, PSTR("H"))) {
    cmdHello();
  } else if (!strcmp_P(cmd, PSTR("R"))) {
    cmdReadSlot(p);
  } else if (!strcmp_P(cmd, PSTR("W"))) {
    cmdWriteSlot(p);
  } else if (!strcmp_P(cmd, PSTR("Z"))) {
    factorySlots();
    ok();
  } else if (!strcmp_P(cmd, PSTR("PG"))) {
    osP(PSTR("P "));
    onum(page);
    oeol();
  } else if (!strcmp_P(cmd, PSTR("PS"))) {
    uint16_t n;
    if (!parseU(nextTok(p), n) || n >= cfg.pages) { err(PSTR("range")); return; }
    changePage(n);
    osP(PSTR("P "));
    onum(page);
    oeol();
  } else if (!strcmp_P(cmd, PSTR("CR"))) {
    cmdDescRead(p);
  } else if (!strcmp_P(cmd, PSTR("CW"))) {
    cmdDescWrite(p);
  } else if (!strcmp_P(cmd, PSTR("CC"))) {
    cmdDescCommit(p);
  } else if (!strcmp_P(cmd, PSTR("CZ"))) {
    eeprom_update_byte((uint8_t *)EE_A_DLEN, 0);
    ok();
    reboot();
  } else if (!strcmp_P(cmd, PSTR("BZ"))) {
    uint16_t hz, ms;
    if (cfg.buzPin == NONE) { err(PSTR("nobuzzer")); return; }
    if (!parseU(nextTok(p), hz) || !parseU(nextTok(p), ms)) { err(PSTR("format")); return; }
    soundTone(hz, ms);
    ok();
  } else if (!strcmp_P(cmd, PSTR("MU"))) {
    uint16_t on;
    if (!parseU(nextTok(p), on)) { err(PSTR("range")); return; }
    if (on) releaseHeld();
    muted = on != 0;
    ok();
  } else if (!strcmp_P(cmd, PSTR("BS"))) {
    uint16_t id;
    if (cfg.buzPin == NONE) { err(PSTR("nobuzzer")); return; }
    if (!parseU(nextTok(p), id) || id > SOUND_MAX) { err(PSTR("range")); return; }
    if (id && !(cfg.buzFlags & 2)) { err(PSTR("sounds")); return; }   // UI sounds are off; BS 0 (stop) still works
    soundPlay(id);
    ok();
  } else if (cmd[0] == 'T' && cmd[1] && !cmd[2]) {
    cmdText(cmd, p);
  } else {
    err(PSTR("unknown"));
  }
}

static char line[LINE_MAX];
static uint8_t lineLen = 0;
static bool lineTooLong = false;

static void pollSerial() {
  while (Serial.available()) {
    char c = Serial.read();
    if (c == '\r') continue;
    if (c == '\n') {
      line[lineLen] = 0;
      if (lineTooLong) err(PSTR("long"));
      else if (lineLen) handle(line);
      lineLen = 0;
      lineTooLong = false;
    } else if (lineLen < sizeof(line) - 1) {
      line[lineLen++] = c;
    } else {
      lineTooLong = true;
    }
  }
}

// ---- main ----

static void initPins() {
  for (uint8_t n = 0; n < cfg.nGroups; n++) {
    const KeyGroup &g = cfg.grp[n];
    if (g.matrix) {
      bool colsDriven = g.diode == 2;
      for (uint8_t k = 0; k < g.nRows + g.nCols; k++) {
        bool isRow = k < g.nRows;
        bool driven = isRow != colsDriven;  // rows are driven unless mode 2
        pinMode(cfg.kpin[g.start + k], driven ? INPUT : INPUT_PULLUP);
      }
    } else {
      for (uint8_t k = 0; k < g.n; k++)
        if (cfg.kpin[g.start + k] != NONE) pinMode(cfg.kpin[g.start + k], INPUT_PULLUP);
    }
  }
  for (uint8_t x = 0; x < cfg.nX; x++) pinMode(cfg.xpin[x], INPUT_PULLUP);
  for (uint8_t e = 0; e < cfg.nEnc; e++) {
    pinMode(cfg.encA[e], INPUT_PULLUP);
    pinMode(cfg.encB[e], INPUT_PULLUP);
    encPrev[e] = encPins(e);
  }
  for (uint8_t s = 0; s < cfg.nSl; s++) {
    pinMode(cfg.slPin[s], INPUT);
    slFilt[s] = 0xFFFF;
    slSent[s] = -1;
  }
  if (cfg.indicator == IND_LEDS)
    for (uint8_t i = 0; i < cfg.pages; i++) pinMode(cfg.ledPin[i], OUTPUT);
  if (cfg.indicator == IND_STRIP) {
    pinMode(cfg.stripPin, OUTPUT);
    digitalWrite(cfg.stripPin, LOW);
  }
  if (cfg.buzPin != NONE) {
    pinMode(cfg.buzPin, OUTPUT);
    digitalWrite(cfg.buzPin, LOW);
  }
}

void setup() {
  bootConfig();
  initPins();
  Serial.begin(115200);
  NKROKeyboard.begin();
  Consumer.begin();

  dtrLowT0 = (uint16_t)millis();
  bool logo = false;
  for (uint8_t n = 0; n < cfg.nScr; n++) {
    Scr &S = cfg.scr[n];
    scrBegin(S);
    if (S.ok) {
      splashLogo(S);
      S.mode = SM_LOGO;
      logo = true;
    }
  }
  if (logo) {
    splashT0 = (uint16_t)millis();
    if (cfg.buzFlags & 2) soundPlay(6);  // boot sound with the logo
  }
  showIndicator();

  if (cfg.nEnc) {
    OCR0A = 0x80;                 // Timer0 counts 0..255 about every 1.02 ms; this adds a compare interrupt halfway
    TIMSK0 |= _BV(OCIE0A);
  }
}

void loop() {
  scanKeys();
  pollEncoders();
  pollSliders();
  pollSerial();
  soundPoll();

  bool dtr = Serial.dtr();
  if (dtr && !wasDtr) onConnect();
  wasDtr = dtr;
  if (!dtr) muted = false;
  splashPoll(dtr);
}
