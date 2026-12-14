// OpenDesk setup firmware: finds out what is wired to what, so the app can learn a home built deck by having each
// control pressed, turned or moved. The app installs it for the length of the setup and then puts the normal firmware
// back. It types nothing and stores nothing, so the board's own setup and keys are there afterwards.
//
// One sketch for the Pro Micro (ATmega32U4) and the Raspberry Pi Pico. Serial, 115200 baud, DTR high.
//
//   H                     OK OPENDESK 2 ... setup=1
//   PB 0                  stop, and forget which pins are analog
//   PB 1                  listen only: pins pulled to ground, and analog pins that move
//   PB 2                  also look for pins joined to each other (a key in a matrix), never driving a pin whose
//                         analog reading has moved since PB 0: move the sliders first
//
//   Q <a> 255             pin a is now connected to ground
//   Q <a> <b>             pin a, driven low, now pulls pin b low (a matrix key; with a diode, only one way round)
//   N <pin>               the reading of an analog pin moved
//
// A connection is reported once it has been seen twice running, and again only after it has been broken.

#if defined(ARDUINO_ARCH_RP2040)
#include <hardware/adc.h>
#include <hardware/gpio.h>
#include <pico/unique_id.h>
#define FW_NAME "pico-setup-1"
#define CHIP_NAME "rp2040"
#define PINS 0x1C7FFFFFUL  // GP0 to GP22 and GP26 to GP28
#define SLOTS 29
#define MOVED 600          // of 4095
#else
#include <avr/eeprom.h>
#define FW_NAME "promicro-setup-1"
#define CHIP_NAME "atmega32u4"
#define PINS 0x003DC7FFUL  // 0 to 10, 14 to 16 and A0 to A3 (18 to 21)
#define SLOTS 22
#define MOVED 150          // of 1023
#define EE_A_ID 2          // where the normal firmware keeps the board's id
#endif

static uint32_t boardId;
static uint8_t mode = 0;
static bool quiet = false;
static uint32_t analogSeen = 0;                        // pins whose reading has moved: never driven
static uint32_t lastLow[SLOTS + 1], seenLow[SLOTS + 1];  // by driven pin; the extra one is ground
static uint16_t base[SLOTS];

static inline uint32_t bit32(uint8_t p) { return 1UL << p; }

#if defined(ARDUINO_ARCH_RP2040)
static uint32_t makeId() {
  pico_unique_board_id_t u;
  pico_get_unique_board_id(&u);
  uint32_t h = 0x811C9DC5UL;
  for (uint8_t i = 0; i < 8; i++) { h ^= u.id[i]; h *= 16777619UL; }
  if (h == 0 || h == 0xFFFFFFFFUL) h ^= 0xA5A5A5A5UL;
  return h;
}

static bool isAnalog(uint8_t p) { return p >= 26 && p <= 28; }

// Reading switches the pull up off; it is put back so that an unconnected pin reads steadily high.
static uint16_t readAnalog(uint8_t p) {
  analogRead(p);  // sets the pin up for the ADC and selects it
  gpio_pull_up(p);
  delayMicroseconds(30);
  uint16_t v = adc_read();
  pinMode(p, INPUT_PULLUP);
  return v;
}
#else
static uint32_t makeId() { return eeprom_read_dword((const uint32_t *)EE_A_ID); }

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

static bool isAnalog(uint8_t p) { return (p >= 18 && p <= 21) || adcPin(p) != p; }

static uint16_t readAnalog(uint8_t p) {
  analogRead(adcPin(p));  // throw away: lets the ADC input settle after a mux change
  return analogRead(adcPin(p));
}
#endif

// Not `if (Serial)`: on the Pro Micro that pauses for 10 ms each time it is asked.
static bool listening() { return Serial.dtr(); }

// The pins that are low now, leaving out `not_these`.
static uint32_t lowPins(uint32_t not_these) {
  uint32_t low = 0;
  for (uint8_t p = 0; p < SLOTS; p++)
    if ((PINS & ~not_these & bit32(p)) && !digitalRead(p)) low |= bit32(p);
  return low;
}

static void note(uint8_t slot, uint32_t now) {
  uint32_t fresh = now & lastLow[slot] & ~seenLow[slot];
  seenLow[slot] = (seenLow[slot] | fresh) & (now | lastLow[slot]);
  lastLow[slot] = now;
  if (quiet || !listening()) return;
  for (uint8_t p = 0; p < SLOTS; p++) {
    if (!(fresh & bit32(p))) continue;
    Serial.print("Q ");
    Serial.print(slot == SLOTS ? p : slot);
    Serial.print(' ');
    Serial.print(slot == SLOTS ? 255 : p);
    Serial.print('\n');
  }
}

// Ground first, then (in mode 2) each line in turn driven low to see what follows it.
static void scan() {
  uint32_t grounded = lowPins(0);
  note(SLOTS, grounded);
  if (mode != 2) return;
  for (uint8_t i = 0; i < SLOTS; i++) {
    if (!(PINS & ~analogSeen & ~grounded & bit32(i))) continue;
    pinMode(i, OUTPUT);
    digitalWrite(i, LOW);
    delayMicroseconds(6);
    uint32_t low = lowPins(grounded | bit32(i));
    pinMode(i, INPUT_PULLUP);
    delayMicroseconds(6);  // let the pull up charge the line again
    note(i, low);
  }
}

static void readAll(bool report) {
  for (uint8_t p = 0; p < SLOTS; p++) {
    if (!(PINS & bit32(p)) || !isAnalog(p)) continue;
    uint16_t v = readAnalog(p);
    if (report) {
      if ((v > base[p] ? v - base[p] : base[p] - v) <= MOVED) continue;
      analogSeen |= bit32(p);
      if (listening()) {
        Serial.print("N ");
        Serial.print(p);
        Serial.print('\n');
      }
    }
    base[p] = v;
  }
}

// What is connected already (a knob resting on a contact, a slider at its end) is noted and not reported.
static void start(uint8_t m) {
  mode = m;
  for (uint8_t p = 0; p < SLOTS; p++)
    if (PINS & bit32(p)) pinMode(p, INPUT_PULLUP);
  if (!mode) {
    analogSeen = 0;
    return;
  }
  delay(3);
  for (uint8_t i = 0; i <= SLOTS; i++) lastLow[i] = seenLow[i] = 0;
  readAll(false);
  quiet = true;
  scan();
  scan();
  quiet = false;
}

static void handle(const char *l) {
  if (!strcmp(l, "H")) {
    char id[9];
    for (uint8_t i = 0; i < 8; i++) id[i] = "0123456789ABCDEF"[(boardId >> (28 - 4 * i)) & 15];
    id[8] = 0;
    Serial.print("OK OPENDESK 2 id=");
    Serial.print(id);
    // `keys` and `slot` are only there so the hello reads like a deck's.
    Serial.print(" name=Setup fw=" FW_NAME " keys=1 pages=1 enc=0 sliders=0 slot=24 slots=0 role=1 chip=" CHIP_NAME " setup=1\n");
  } else if (!strncmp(l, "PB ", 3) && l[3] >= '0' && l[3] <= '2' && !l[4]) {
    start(l[3] - '0');
    Serial.print("OK\n");
  } else {
    Serial.print("ERR unknown\n");
  }
}

static char line[16];
static uint8_t len = 0;

void setup() {
  boardId = makeId();
  start(0);
  Serial.begin(115200);
}

void loop() {
  while (Serial.available()) {
    char c = Serial.read();
    if (c == '\r') continue;
    if (c == '\n') {
      line[len] = 0;
      if (len) handle(line);
      len = 0;
    } else if (len < sizeof(line) - 1) {
      line[len++] = c;
    }
  }
  if (mode && !Serial.dtr()) start(0);
  if (!mode) return;
  static unsigned long last = 0;
  static uint8_t tick = 0;
  if (millis() - last < 3) return;
  last = millis();
  scan();
  if (++tick % 8 == 0) readAll(true);
}
