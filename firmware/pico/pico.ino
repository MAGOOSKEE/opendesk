// OpenDesk firmware, protocol v2, for the Raspberry Pi Pico (RP2040).
//
// One generic firmware: the pins, key layout, encoders, sliders, pages, screen and buzzer come from a device
// descriptor that the OpenDesk app writes over the serial port (CR/CW/CC/CZ). See docs/PROTOCOL-v2.md.
// It behaves like firmware/promicro (same protocol decisions, see SPEC-NOTES.md), with these differences:
//   - USB: HID NKRO keyboard + HID consumer control + CDC serial through Adafruit TinyUSB (arduino-pico).
//   - Core 0 scans inputs and talks USB. Core 1 does all screen and LED strip work, so drawing never stalls scanning.
//   - The descriptor and header live in the core's EEPROM emulation (1 flash sector), the 256 actions of 32 bytes in
//     8 KB of flash right below it. Both are held in RAM and written to flash lazily (see actFlush).
// Build: arduino-cli, FQBN rp2040:rp2040:rpipico:usbstack=tinyusb. See README.md.

#include <EEPROM.h>
#include <hardware/flash.h>
#include <hardware/gpio.h>
#include <hardware/pwm.h>
#include <hardware/clocks.h>
#include <hardware/sync.h>
#include <pico/time.h>
#include <pico/unique_id.h>
#include "config.h"
#include "hid.h"
#include "display.h"

#define DEBOUNCE_MS 5
#define SLIDER_DEADBAND 3
#define LINE_MAX 640          // spec: lines of up to 600 bytes
#define NAME_LEN 12

extern "C" uint8_t _EEPROM_start, _FS_start, _FS_end;

struct Slot {
  uint8_t type;      // 0 none, 1 key combo, 2 media key, 3 type text, 4 PC action, 5 page
  uint8_t mods;
  uint16_t code;
  uint8_t len;
  char text[SLOT_SIZE - 5];
};
static_assert(sizeof(Slot) == SLOT_SIZE, "slot size");

// One note of a buzzer sound (defined up here because arduino-cli generates function prototypes above the first function)
struct Note { uint16_t hz, ms; uint8_t duty; };

// ---- flash layout ----
//   EEPROM emulation sector (256 bytes used): 0 magic, 1 layout, 6 descriptor length (0 = none, use the built in
//   default), 7 CRC-8 of the descriptor, 16.. descriptor blob (reserved at the full 192 bytes).
//   Action area: 2 flash sectors (SLOT_COUNT * SLOT_SIZE = 8192 bytes) directly below the EEPROM sector, or at the
//   start of the filesystem region when the sketch was built with one.
#define EE_MAGIC 0xE3
#define EE_LAYOUT 1
#define EE_A_MAGIC 0
#define EE_A_LAYOUT 1
#define EE_A_DLEN 6
#define EE_A_DCRC 7
#define EE_A_DESC 16
#define ACT_BYTES (SLOT_COUNT * SLOT_SIZE)
#define ACT_SECTORS (ACT_BYTES / 4096)
#define ACT_FLUSH_IDLE_MS 300   // write dirty actions to flash this long after the last change

// ---- state ----

static Cfg cfg;
static uint8_t stage[DESC_MAX];   // descriptor staging buffer (CW writes here, CC commits it); also scratch at boot
static uint8_t descBlob[DESC_MAX];
static uint8_t descLen;           // length of the active descriptor
static bool descStored;           // false: the built in default is active
static uint32_t devId;
static volatile bool cfgReady = false;    // core 1 waits for this before touching cfg

static uint8_t actRam[ACT_BYTES] __attribute__((aligned(4)));   // Slot has a 16 bit field: the Cortex-M0+ needs it aligned
static const uint8_t *actFlash;
static uint8_t actDirty = 0;              // bit per 4 KB flash sector
static uint32_t actDirtyAt = 0;

static uint8_t page = 0;
static bool hostOwnsScreen = false;       // role 1: the host sent TC since the last page change
static uint8_t stripLevel = 255;
static char pageName[MAX_PAGES][NAME_LEN];

static uint8_t keyRaw[MAX_KEYS / 8], keyDown[MAX_KEYS / 8], keyAct[MAX_KEYS / 8];
static uint8_t keyStamp[MAX_KEYS];

static volatile int8_t encAcc[MAX_ENC];

static uint16_t slFilt[MAX_SLIDERS];      // smoothed value x16 (10 bit scale), 0xFFFF until the first sample
static int16_t slSent[MAX_SLIDERS];       // last value sent, -1 = none yet
static uint8_t slNext = 0, slReport = 0;
static uint8_t slSampleAt = 0;
static uint8_t slSendAt = 0;

static bool wasDtr = false;
static bool txStuck = false;

// Boot logo and "App not found" (v2.1), all decided on core 0; core 1 only draws what it is told, in order.
#define LOGO_MS 2000        // the logo stays this long after power up
#define APP_GONE_MS 3000    // role 2: the host has been away this long -> the message returns
static uint8_t bootPhase = 0;       // 0 no screen, 1 the logo is up, 2 normal operation
static uint32_t bootAt = 0;
static bool msgShown = false;       // "App not found" is on the screen
static uint32_t dtrLowAt = 0;       // when DTR last went low (or the start)

static inline bool getBit(const uint8_t *a, uint8_t i) { return a[i >> 3] & (1 << (i & 7)); }
static inline void setBit(uint8_t *a, uint8_t i, bool v) {
  if (v) a[i >> 3] |= (1 << (i & 7)); else a[i >> 3] &= ~(1 << (i & 7));
}

// ---- serial output (never blocks when the host stops reading) ----
// A line is built in `ob` and handed to the USB FIFO only if all of it fits; otherwise the whole line is dropped
// and we stay silent until the host has drained the FIFO again. No half lines, no waiting.

static char ob[256];
static uint16_t obn = 0;

static void oc(char c) { if (obn < sizeof(ob)) ob[obn++] = c; }
static void os(const char *s) { while (*s) oc(*s++); }
static void oeol() {
  oc('\n');
  int space = Serial.availableForWrite();
  if (txStuck && space >= 128) txStuck = false;
  if (!txStuck) {
    if (obn >= sizeof(ob) || space < (int)obn) txStuck = true;
    else { Serial.write((const uint8_t *)ob, obn); Serial.flush(); }
  }
  obn = 0;
}
static void onum(uint16_t v) {
  char t[5];
  uint8_t n = 0;
  do { t[n++] = '0' + v % 10; v /= 10; } while (v);
  while (n) oc(t[--n]);
}
static void osnum(int16_t v) { if (v < 0) { oc('-'); v = -v; } onum(v); }
static void ohex(uint8_t b) { oc("0123456789ABCDEF"[b >> 4]); oc("0123456789ABCDEF"[b & 15]); }
static void err(const char *why) { os("ERR "); os(why); oeol(); }
static void ok() { os("OK"); oeol(); }

static inline bool canSend() { return Serial.dtr() && !txStuck; }

// ---- events ----

static void emitK(uint8_t i, bool down) {
  if (!canSend()) return;
  os("K "); onum(i); os(down ? " 1" : " 0"); oeol();
}

static void emitR(uint8_t e, int8_t d) {
  if (!canSend()) return;
  os("R "); onum(e); oc(' '); osnum(d); oeol();
}

static void emitA(uint8_t i, uint16_t v) {
  if (!canSend()) return;
  os("A "); onum(i); oc(' '); onum(v); oeol();
}

static void emitP() {
  if (!canSend()) return;
  os("P "); onum(page); oeol();
}

// ---- storage ----

static inline Slot *slotAt(uint16_t i) { return (Slot *)(actRam + (uint32_t)i * SLOT_SIZE); }

static void actMark(uint16_t i) {
  actDirty |= 1 << ((i * SLOT_SIZE) / 4096);
  actDirtyAt = millis();
}

// Writes the dirty sectors of the action area to flash. Each sector takes about 60 ms with interrupts off and the
// other core parked (the core's own EEPROM.commit() does the same), so this is only done when the host has been quiet.
static void actFlush() {
  for (uint8_t s = 0; s < ACT_SECTORS; s++) {
    if (!(actDirty & (1 << s))) continue;
    actDirty &= ~(1 << s);
    if (!memcmp(actFlash + s * 4096, actRam + s * 4096, 4096)) continue;   // nothing really changed: spare the flash
    uint32_t off = (uint32_t)(actFlash - (const uint8_t *)XIP_BASE) + s * 4096;
    noInterrupts();
    rp2040.idleOtherCore();
    flash_range_erase(off, 4096);
    flash_range_program(off, actRam + s * 4096, 4096);
    rp2040.resumeOtherCore();
    interrupts();
  }
}

// The factory map: the first keys of page 0 send F13.., everything else is none.
static void factorySlots() {
  memset(actRam, 0, ACT_BYTES);
  for (uint8_t i = 0; i < cfg.nKeys && i < 12; i++) {
    Slot *s = slotAt(i);
    s->type = 1;
    s->code = 0x68 + i;
  }
  actDirty = (1 << ACT_SECTORS) - 1;
}

// 32 bits from the chip's 64 bit unique id (the flash chip's), mixed so that every byte counts.
static uint32_t makeId() {
  pico_unique_board_id_t u;
  pico_get_unique_board_id(&u);
  uint32_t h = 0x811C9DC5UL;
  for (uint8_t i = 0; i < 8; i++) { h ^= u.id[i]; h *= 16777619UL; }
  if (h == 0 || h == 0xFFFFFFFFUL) h ^= 0xA5A5A5A5UL;
  return h;
}

static void bootConfig() {
  actFlash = (&_FS_end != &_FS_start) ? &_FS_start : (&_EEPROM_start - ACT_BYTES);
  EEPROM.begin(256);
  uint8_t magic = EEPROM.read(EE_A_MAGIC);
  bool formatted = magic == EE_MAGIC && EEPROM.read(EE_A_LAYOUT) == EE_LAYOUT;
  uint16_t len = formatted ? EEPROM.read(EE_A_DLEN) : 0;
  bool good = false;
  if (len >= 4 && len <= DESC_MAX) {
    for (uint16_t i = 0; i < len; i++) stage[i] = EEPROM.read(EE_A_DESC + i);
    good = crc8(stage, len) == EEPROM.read(EE_A_DCRC) && parseDesc(stage, len, cfg) == NULL;
  }
  if (!good) {
    len = FACTORY_LEN;
    memcpy(stage, FACTORY_DESC, len);
    parseDesc(stage, len, cfg);
  }
  descStored = good;
  descLen = len;
  memcpy(descBlob, stage, len);

  if (formatted) {
    memcpy(actRam, actFlash, ACT_BYTES);
  } else {
    // First boot (or an unused chip): the actions first, the header last, so an interrupted first boot repeats.
    factorySlots();
    actFlush();
    EEPROM.write(EE_A_DLEN, 0);
    EEPROM.write(EE_A_DCRC, 0);
    EEPROM.write(EE_A_LAYOUT, EE_LAYOUT);
    EEPROM.write(EE_A_MAGIC, EE_MAGIC);
    EEPROM.commit();
  }
  devId = makeId();
}

// ---- screen as page indicator ----

// The page indicator "screen" lives on screen 0 only (v2.2).
static bool autoDraw() { return (cfg.role & 1) && cfg.indicator == IND_SCREEN && cfg.nScr > 0; }

static void drawPage() {
  char t[41];
  uint8_t cols = cfg.scr[0].cols > 40 ? 40 : cfg.scr[0].cols;
  memset(t, ' ', cols);
  memcpy(t, "PAGE ", 5);
  t[5] = '1' + page;
  t[6] = '/';
  t[7] = '0' + cfg.pages;
  dqText(0, 0, 0, t, cols);
  memset(t, ' ', cols);
  for (uint8_t k = 0; k < NAME_LEN && k < cols && pageName[page][k]; k++) t[k] = pageName[page][k];
  dqText(0, 1, 0, t, cols);
}

// The page indicator. `fill` (v2.1) lights pages 0..current like a progress bar, otherwise only the current page.
static void showIndicator() {
  switch (cfg.indicator) {
    case IND_LEDS:
      for (uint8_t i = 0; i < cfg.pages; i++) {
        bool lit = cfg.ledFill ? (i <= page) : (i == page);
        digitalWrite(cfg.ledPin[i], lit ^ cfg.ledLow);
      }
      break;
    case IND_STRIP:
      dqStrip(page, stripLevel, cfg.stripFill);
      break;
    case IND_SCREEN:
      if (autoDraw() && bootPhase != 1) {   // while the logo is up, the end of the logo draws it
        msgShown = false;
        dqClear(0);
        drawPage();
      }
      break;
  }
}

// ---- buzzer ----
// A small sequencer on the RP2040's PWM: a sound is a list of notes (hz 0 = silence), started by playSound() and
// advanced from loop() by soundTick(), so nothing ever waits for a note to finish. Every GPIO can do PWM. `duty` is
// the share of the period the pin is high: 50 is the loudest square wave, a low duty is quieter on a passive buzzer.

static const Note SND_CLICK[]   = {{2000, 6, 50}};
static const Note SND_TICK[]    = {{1500, 4, 50}};
static const Note SND_CONFIRM[] = {{2200, 35, 10}};                       // the quiet one
static const Note SND_BACK[]    = {{1600, 25, 50}, {1100, 35, 50}};
static const Note SND_ERROR[]   = {{300, 80, 50}, {0, 50, 0}, {300, 80, 50}};
static const Note SND_BOOT[]    = {{1200, 50, 50}, {1800, 50, 50}, {2400, 50, 50}};

static const Note *sqNotes = NULL;
static uint8_t sqLen = 0, sqIdx = 0;
static uint32_t sqEndUs = 0;
static Note sqCustom;

static void buzSilence() {
  gpio_set_function(cfg.buzPin, GPIO_FUNC_SIO);
  gpio_set_dir(cfg.buzPin, GPIO_OUT);
  gpio_put(cfg.buzPin, 0);
}

static void buzNote(const Note &n) {
  if (n.hz == 0) { buzSilence(); return; }
  uint16_t hz = n.hz < 31 ? 31 : (n.hz > 20000 ? 20000 : n.hz);
  uint32_t clk = clock_get_hz(clk_sys);
  float div = (float)clk / ((float)hz * 65536.0f);   // the 16 bit counter fits every note from 31 Hz up
  if (div < 1.0f) div = 1.0f;
  uint32_t wrap = (uint32_t)((float)clk / (div * hz));
  wrap = wrap > 65536 ? 65535 : wrap - 1;
  uint slice = pwm_gpio_to_slice_num(cfg.buzPin);
  pwm_set_clkdiv(slice, div);
  pwm_set_wrap(slice, wrap);
  pwm_set_gpio_level(cfg.buzPin, (uint32_t)wrap * n.duty / 100);
  gpio_set_function(cfg.buzPin, GPIO_FUNC_PWM);
  pwm_set_enabled(slice, true);
}

static void soundStep() {
  buzNote(sqNotes[sqIdx]);
  sqEndUs = time_us_32() + (uint32_t)sqNotes[sqIdx].ms * 1000;
}

static void soundStop() {
  if (!sqLen) return;
  sqLen = 0;
  buzSilence();
}

static void soundStart(const Note *notes, uint8_t len) {
  if (cfg.buzPin == NONE) return;
  sqNotes = notes;
  sqLen = len;
  sqIdx = 0;
  soundStep();
}

// UI sound `id` (BS): 1 click, 2 tick, 3 confirm, 4 back, 5 error, 6 boot; 0 stops.
static void playSound(uint8_t id) {
  switch (id) {
    case 0: soundStop(); break;
    case 1: soundStart(SND_CLICK, 1); break;
    case 2: soundStart(SND_TICK, 1); break;
    case 3: soundStart(SND_CONFIRM, 1); break;
    case 4: soundStart(SND_BACK, 2); break;
    case 5: soundStart(SND_ERROR, 3); break;
    case 6: soundStart(SND_BOOT, 3); break;
  }
}

static void soundTick() {
  if (!sqLen || (int32_t)(time_us_32() - sqEndUs) < 0) return;
  if (++sqIdx >= sqLen) soundStop();
  else soundStep();
}

// BZ: one custom tone at full volume (50 percent duty), 2000 ms at most; ms 0 stops whatever is playing.
static void beep(uint16_t hz, uint16_t ms) {
  if (cfg.buzPin == NONE) return;
  if (ms == 0) { soundStop(); return; }
  sqCustom.hz = hz;
  sqCustom.ms = ms > 2000 ? 2000 : ms;
  sqCustom.duty = 50;
  soundStart(&sqCustom, 1);
}

// ---- actions ----

static void setMods(uint8_t mods, bool down) {
  for (uint8_t b = 0; b < 4; b++)
    if (mods & (1 << b)) kbSet(0xE0 + b, down);   // slot bits 0..3: Ctrl, Shift, Alt, Win = HID modifiers E0..E3
}

static void releaseHeld();

static bool changePage(uint8_t n) {
  if (n >= cfg.pages || n == page) return false;
  releaseHeld();  // let go of everything pressed on the old page first
  page = n;
  hostOwnsScreen = false;
  showIndicator();
  if (cfg.buzFlags & 1) playSound(1);   // click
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
  const Slot &s = *slotAt(idx);
  switch (s.type) {
    case 1:
      if (down) {
        setMods(s.mods, true);
        if (s.code) kbSet(s.code, true);
      } else {
        if (s.code) kbSet(s.code, false);
        setMods(s.mods, false);
      }
      kbCommit();
      break;
    case 2:
      consSet(s.code, down);
      break;
    case 3:
      if (down) {
        uint8_t n = s.len > sizeof(s.text) ? sizeof(s.text) : s.len;
        typeText(s.text, n);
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
  for (uint8_t n = d < 0 ? -d : d; n; n--) {  // one press and release per detent (queued, never waits)
    runSlot(input, true);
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
// Sampled at 1 kHz from a hardware timer interrupt, so a flash write, a long command or typed text can never make
// us miss a step. Decoder: every valid transition of the A/B Gray code counts +1 or -1; when the pins come
// to rest (11, or 11 and 00 in half step mode) the net count is judged: a full detent (at least 3 of 4
// counts, or 2 of 2) fires exactly one step, anything less (contact bounce, back and forth jitter) fires
// nothing, and the count restarts, so it resyncs at every detent and can never drift or double count.
// A lost sample (a jump of two positions) is assumed to continue in the last direction.
// Clockwise is A leading B: 11 -> 01 -> 00 -> 10 -> 11 with pins read as (A << 1) | B.

static const uint8_t ENC_POS[4] = {2, 1, 3, 0};  // pin state -> position along the clockwise cycle
static const uint8_t ENC_AT[4] = {3, 1, 0, 2};   // position -> pin state

static uint8_t encPrev[MAX_ENC];
static int8_t encCnt[MAX_ENC];
static int8_t encDir[MAX_ENC];
static struct repeating_timer encTimer;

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

static bool encTick(struct repeating_timer *) {
  uint32_t all = gpio_get_all();
  for (uint8_t e = 0; e < cfg.nEnc; e++) {
    uint8_t cur = (((all >> cfg.encA[e]) & 1) << 1) | ((all >> cfg.encB[e]) & 1), prev = encPrev[e];
    if (cur == prev) continue;
    uint8_t pc = ENC_POS[cur], pp = ENC_POS[prev];
    uint8_t d = (pc - pp) & 3;
    if (d == 2) {
      if (encDir[e]) {
        encMove(e, ENC_AT[(pp + (encDir[e] > 0 ? 1 : 3)) & 3], encDir[e]);
        encMove(e, cur, encDir[e]);
      } else {  // direction unknown: just take the new position
        encPrev[e] = cur;
        encCnt[e] = 0;
      }
    } else {
      encMove(e, cur, d == 1 ? 1 : -1);
    }
  }
  return true;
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

static void pollSliders() {
  if (!cfg.nSl) return;
  uint8_t now8 = (uint8_t)millis();
  if ((uint8_t)(now8 - slSampleAt) >= 4) {
    slSampleAt = now8;
    uint8_t i = slNext;
    slNext = (slNext + 1) % cfg.nSl;
    analogRead(cfg.slPin[i]);                         // throw away: lets the ADC input settle after a mux change
    uint16_t raw = analogRead(cfg.slPin[i]) >> 2;     // 12 bit read, 10 bit result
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

// ---- boot logo and "App not found" ----

static void showNoApp() {
  dqNoApp();
  msgShown = true;
  hostOwnsScreen = false;
}

// A host appeared (DTR high) or drew on the screen: the message goes, the normal content (or the page) takes over.
static void hideNoApp() {
  if (!msgShown) return;
  msgShown = false;
  dqClearAll();     // the message is on every screen
  showIndicator();
}

static void bootTick(bool dtr) {
  if (bootPhase == 0) return;
  uint32_t now = millis();
  if (bootPhase == 1) {
    if (now - bootAt < LOGO_MS) return;
    bootPhase = 2;                                    // core 1 holds queued drawing back until its own logo timer ends
    if (!dtr) showNoApp(); else showIndicator();
  } else if (!dtr && !msgShown && (cfg.role & 2) && now - dtrLowAt > APP_GONE_MS) {
    showNoApp();                                      // media display: never freeze on old information
  }
}

static void onConnect() {
  txStuck = false;
  for (uint8_t i = 0; i < MAX_SLIDERS; i++) slSent[i] = -1;  // report every slider once
  hideNoApp();
  emitP();
}

// ---- commands ----

static void reboot() {
  Serial.flush();
  for (uint8_t i = 0; i < 12; i++) { yield(); delay(5); }   // let the USB stack send the reply
  TinyUSBDevice.detach();
  delay(30);
  rp2040.reboot();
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
  size_t n = strlen(hex);
  if (n & 1 || n / 2 > max) return -1;
  for (size_t i = 0; i < n / 2; i++) {
    int hi = hexVal(hex[2 * i]), lo = hexVal(hex[2 * i + 1]);
    if (hi < 0 || lo < 0) return -1;
    out[i] = (hi << 4) | lo;
  }
  return n / 2;
}

static void cmdHello() {
  os("OK OPENDESK 2 id=");
  ohex(devId >> 24); ohex(devId >> 16); ohex(devId >> 8); ohex(devId);
  os(" name=");
  for (const char *n = cfg.name; *n; n++) oc(*n == ' ' ? '_' : *n);
  os(" fw=" FW_NAME " keys=");
  onum(cfg.nKeys);
  os(" pages=");
  onum(cfg.pages);
  os(" enc=");
  onum(cfg.nEnc);
  os(" sliders=");
  onum(cfg.nSl);
  os(" slot=");
  onum(SLOT_SIZE);
  os(" slots=");
  onum(SLOT_COUNT);
  os(" role=");
  onum(cfg.role);
  os(" cols=");
  onum(cfg.nScr ? cfg.scr[0].cols : 0);
  os(" rows=");
  onum(cfg.nScr ? cfg.scr[0].rows : 0);
  os(" screens=" SCREENS_TOKEN " chip=" CHIP_NAME);
  os(" groups=4 mute=1 flip=1");
  if (cfg.buzPin != NONE) os(" sounds=1");
  if (cfg.model) {  // v2.5: nothing is said by a board not set up as a model
    static const char *const MODELS[5] = {"classic", "live", "livelite", "mix", "nano"};
    os(" model=");
    os(MODELS[cfg.model - 1]);
    os("-p");
    if (cfg.custom) os(" custom=1");
  }
  if (cfg.nScr) os(" boot=1");
  os(" nscr=");
  onum(cfg.nScr);
  if (cfg.nScr) {
    os(" scr=");
    for (uint8_t i = 0; i < cfg.nScr; i++) {
      if (i) oc(',');
      onum(cfg.scr[i].cols);
      oc('x');
      onum(cfg.scr[i].rows);
    }
  }
  oeol();
}

static void cmdReadSlot(char *p) {
  uint16_t i;
  if (!parseU(nextTok(p), i) || i >= SLOT_COUNT) { err("index"); return; }
  os("S ");
  onum(i);
  oc(' ');
  for (uint8_t b = 0; b < SLOT_SIZE; b++) ohex(actRam[(uint32_t)i * SLOT_SIZE + b]);
  oeol();
}

static void cmdWriteSlot(char *p) {
  uint16_t i;
  char *ti = nextTok(p);
  char *hex = nextTok(p);
  if (!parseU(ti, i) || i >= SLOT_COUNT) { err("index"); return; }
  if (!hex || strlen(hex) != 2 * SLOT_SIZE) { err("format"); return; }
  uint8_t s[SLOT_SIZE];
  if (hexDecode(hex, s, SLOT_SIZE) != SLOT_SIZE) { err("hex"); return; }
  memcpy(actRam + (uint32_t)i * SLOT_SIZE, s, SLOT_SIZE);
  actMark(i);
  os("OK ");
  onum(i);
  oeol();
}

static void cmdDescRead(char *p) {
  uint16_t off, len;
  if (!parseU(nextTok(p), off) || !parseU(nextTok(p), len)) { err("format"); return; }
  if (len > 32) len = 32;
  os("C ");
  onum(off);
  oc(' ');
  for (uint16_t a = off; a < (uint32_t)off + len && a < descLen; a++) ohex(descBlob[a]);
  oeol();
}

static void cmdDescWrite(char *p) {
  uint16_t off;
  char *to = nextTok(p);
  char *hex = nextTok(p);
  if (!parseU(to, off) || !hex) { err("format"); return; }
  uint8_t tmp[32];
  int n = hexDecode(hex, tmp, 32);
  if (n < 0) { err("hex"); return; }
  if (off + n > DESC_MAX) { err("range"); return; }
  memcpy(stage + off, tmp, n);
  ok();
}

static void cmdDescCommit(char *p) {
  uint16_t len, crc;
  if (!parseU(nextTok(p), len) || !parseU(nextTok(p), crc) || crc > 255) { err("format"); return; }
  if (len < 4 || len > DESC_MAX) { err("length"); return; }
  if (crc8(stage, len) != crc) { err("crc"); return; }
  static Cfg check;
  const char *why = parseDesc(stage, len, check);
  if (why) { err(why); return; }
  // Store: the length is zeroed while the blob is staged in the EEPROM image, and the whole sector is written in
  // one commit, so a power cut leaves either the old descriptor, none (the built in default) or the new one.
  actFlush();
  EEPROM.write(EE_A_DLEN, 0);
  for (uint16_t i = 0; i < len; i++) EEPROM.write(EE_A_DESC + i, stage[i]);
  EEPROM.write(EE_A_DCRC, crc);
  EEPROM.write(EE_A_DLEN, len);
  EEPROM.commit();
  ok();
  reboot();
}

static uint8_t selScr = 0;   // TS: the screen TC, TW, TB and TL address (0 after power up and after CC, which reboots)

static bool needScreen() {
  if (cfg.nScr == 0) { err("noscreen"); return false; }
  return true;
}

// Role 1: the firmware owns screen 0 (the page indicator) until the host sends TC for it. Other screens are the host's.
static bool screenIsHostsToDraw() { return selScr != 0 || !autoDraw() || hostOwnsScreen; }

// A host command that draws is proof the host is there, whatever DTR says: "App not found" goes (from every screen),
// and the role 2 "host away" timer starts again.
static void hostDrew() {
  dtrLowAt = millis();
  if (msgShown) { msgShown = false; dqClearAll(); }
}

static void cmdText(char *cmd, char *p) {
  uint16_t a, b, c, d;
  switch (cmd[1]) {
    case 'S':   // TS <n>: choose the screen for the commands that follow (v2.2)
      if (!needScreen()) return;
      if (!parseU(nextTok(p), a)) { err("format"); return; }
      if (a >= cfg.nScr) { err("range"); return; }
      selScr = a;
      ok();
      return;
    case 'C':
      if (!needScreen()) return;
      hostDrew();
      dqClear(selScr);
      if (selScr == 0) hostOwnsScreen = true;
      ok();
      return;
    case 'W': {
      if (!needScreen()) return;
      if (!parseU(nextTok(p), a) || !parseU(nextTok(p), b)) { err("format"); return; }
      if (a >= cfg.scr[selScr].rows || b >= cfg.scr[selScr].cols) { err("range"); return; }
      size_t n = strlen(p);
      if (n > 40) n = 40;
      if (screenIsHostsToDraw()) { hostDrew(); dqText(selScr, a, b, p, n); }
      ok();
      return;
    }
    case 'B':
      if (!needScreen()) return;
      if (!parseU(nextTok(p), a) || !parseU(nextTok(p), b) || !parseU(nextTok(p), c) || !parseU(nextTok(p), d)) { err("format"); return; }
      if (a >= cfg.scr[selScr].rows || b >= cfg.scr[selScr].cols) { err("range"); return; }
      if (screenIsHostsToDraw()) { hostDrew(); dqBar(selScr, a, b, c > 255 ? 255 : c, d > 100 ? 100 : d); }
      ok();
      return;
    case 'N': {
      if (!parseU(nextTok(p), a) || a >= cfg.pages) { err("range"); return; }
      memset(pageName[a], 0, NAME_LEN);
      for (uint8_t k = 0, o = 0; p[k] && o < NAME_LEN; k++)
        if ((uint8_t)p[k] >= 0x20 && (uint8_t)p[k] < 0x7F) pageName[a][o++] = p[k];
      if (a == page && autoDraw() && !hostOwnsScreen) drawPage();
      ok();
      return;
    }
    case 'L':
      if (!parseU(nextTok(p), a) || a > 255) { err("format"); return; }
      if (cfg.nScr == 0 && cfg.indicator != IND_STRIP) { err("noscreen"); return; }
      stripLevel = a;
      if (cfg.indicator == IND_STRIP) showIndicator();
      if (cfg.nScr) dqLevel(selScr, a);
      ok();
      return;
  }
  err("unknown");
}

static void handle(char *l) {
  char *p = l;
  char *cmd = nextTok(p);
  if (!cmd) return;
  if (!strcmp(cmd, "H")) {
    cmdHello();
  } else if (!strcmp(cmd, "R")) {
    cmdReadSlot(p);
  } else if (!strcmp(cmd, "W")) {
    cmdWriteSlot(p);
  } else if (!strcmp(cmd, "Z")) {
    factorySlots();
    actFlush();
    ok();
  } else if (!strcmp(cmd, "PG")) {
    os("P ");
    onum(page);
    oeol();
  } else if (!strcmp(cmd, "PS")) {
    uint16_t n;
    if (!parseU(nextTok(p), n) || n >= cfg.pages) { err("range"); return; }
    changePage(n);
    os("P ");
    onum(page);
    oeol();
  } else if (!strcmp(cmd, "CR")) {
    cmdDescRead(p);
  } else if (!strcmp(cmd, "CW")) {
    cmdDescWrite(p);
  } else if (!strcmp(cmd, "CC")) {
    cmdDescCommit(p);
  } else if (!strcmp(cmd, "CZ")) {
    actFlush();
    EEPROM.write(EE_A_DLEN, 0);
    EEPROM.commit();
    ok();
    reboot();
  } else if (!strcmp(cmd, "BZ")) {
    uint16_t hz, ms;
    if (cfg.buzPin == NONE) { err("nobuzzer"); return; }
    if (!parseU(nextTok(p), hz) || !parseU(nextTok(p), ms)) { err("format"); return; }
    beep(hz, ms);
    ok();
  } else if (!strcmp(cmd, "MU")) {
    uint16_t on;
    if (!parseU(nextTok(p), on)) { err("range"); return; }
    if (on) releaseHeld();
    muted = on != 0;
    ok();
  } else if (!strcmp(cmd, "BS")) {
    uint16_t id;
    if (cfg.buzPin == NONE) { err("nobuzzer"); return; }
    if (!(cfg.buzFlags & 2)) { err("sounds"); return; }   // UI sounds are off in the buzzer flags
    if (!parseU(nextTok(p), id)) { err("format"); return; }
    if (id > 6) { err("range"); return; }
    playSound(id);
    ok();
  } else if (cmd[0] == 'T' && cmd[1] && !cmd[2]) {
    cmdText(cmd, p);
  } else {
    err("unknown");
  }
}

static char line[LINE_MAX];
static uint16_t lineLen = 0;
static bool lineTooLong = false;

static void pollSerial() {
  int budget = 512;   // never spend more than a few hundred bytes per loop pass
  while (budget-- && Serial.available() > 0) {
    int ci = Serial.read();
    if (ci < 0) break;
    char c = ci;
    if (c == '\r') continue;
    if (c == '\n') {
      line[lineLen] = 0;
      if (lineTooLong) err("long");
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
  }
  delayMicroseconds(100);   // let the pull ups settle before the first samples
  for (uint8_t e = 0; e < cfg.nEnc; e++)
    encPrev[e] = (digitalRead(cfg.encA[e]) << 1) | digitalRead(cfg.encB[e]);
  for (uint8_t s = 0; s < cfg.nSl; s++) {
    pinMode(cfg.slPin[s], INPUT);
    slFilt[s] = 0xFFFF;
    slSent[s] = -1;
  }
  if (cfg.indicator == IND_LEDS)
    for (uint8_t i = 0; i < cfg.pages; i++) pinMode(cfg.ledPin[i], OUTPUT);
  if (cfg.buzPin != NONE) {
    pinMode(cfg.buzPin, OUTPUT);
    digitalWrite(cfg.buzPin, LOW);
  }
}

void setup() {
  bootConfig();
  cfgReady = true;              // releases core 1 (screen and strip setup)
  analogReadResolution(12);
  initPins();
  Serial.begin(115200);         // the baud rate is ignored; the core already started USB
  usbBegin();
  dtrLowAt = bootAt = millis();
  if (cfg.nScr) {
    bootPhase = 1;                // the logo (drawn by core 1 as soon as the screen is up), then the page or the message
    if (cfg.buzFlags & 2) playSound(6);
  }
  showIndicator();
  if (cfg.nEnc) add_repeating_timer_us(-1000, encTick, NULL, &encTimer);
}

void loop() {
  // The host's DTR edge first: a command that arrives in the same burst as the connection must see its effects.
  bool dtr = Serial.dtr();
  if (dtr != wasDtr) {
    wasDtr = dtr;
    if (dtr) onConnect(); else { dtrLowAt = millis(); muted = false; }
  }
  scanKeys();
  pollEncoders();
  pollSliders();
  pollSerial();
  hidTick();
  typeTick();
  soundTick();
  bootTick(dtr);
  if (actDirty && millis() - actDirtyAt > ACT_FLUSH_IDLE_MS) actFlush();
}

// Core 1: screens and the LED strip. Nothing here is ever waited for by core 0.
static bool logoUp = false;       // the boot logo is on the screen
static uint32_t logoUntil = 0;

void setup1() {
  while (!cfgReady) delay(1);
  if (cfg.nScr) {
    scrBegin(cfg);
    if (scrLogoAll(cfg)) {     // the logo on every screen that answered
      logoUntil = millis() + LOGO_MS;
      logoUp = true;
    }
  }
  if (cfg.indicator == IND_STRIP) wsBegin(cfg.stripPin);
}

void loop1() {
  if (logoUp) {
    // Everything queued meanwhile waits behind the logo, in order, except the LED strip. When the logo time is up the
    // screen is cleared and the queue (the page, the message, or what a host drew) runs.
    if ((int32_t)(millis() - logoUntil) < 0) {
      DispOp o;
      if (dqPeekOp() == OP_STRIP && dqPop(o)) dispRun(cfg, o);
      else sleep_us(500);
      return;
    }
    logoUp = false;
    DispOp clr;
    clr.op = OP_CLEARALL;
    dispRun(cfg, clr);
  }
  DispOp o;
  if (dqPop(o)) dispRun(cfg, o);
  else sleep_us(200);
}
