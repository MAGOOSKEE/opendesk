// OpenDesk firmware for a 15 key Pro Micro (ATmega32U4) macro pad.
//
// USB: HID keyboard (NKRO) + consumer control, plus the CDC serial port used by
// the OpenDesk desktop app to read and write the key map.
//
// Keys: 15 switches, each wired between a pin and GND (internal pull ups).
//
// Serial protocol, 115200 baud, one command per line:
//   H              -> "OK DECK 1 15"            hello: protocol version, key count
//   R <i>          -> "S <i> <64 hex>"          read slot i (0-based)
//   W <i> <64 hex> -> "OK <i>"                  write slot i to EEPROM
//   Z              -> "OK"                      restore default map
// Unsolicited while the port is open:
//   "K <i> 1" on press, "K <i> 0" on release.
//
// Slot layout (32 bytes):
//   [0] type  0 none, 1 key combo, 2 media key, 3 type text, 4 app (PC side action)
//   [1] mods  bit0 ctrl, bit1 shift, bit2 alt, bit3 win (left side)
//   [2..3] code, little endian: HID keyboard usage (type 1) or consumer usage (type 2)
//   [4] text length (type 3)
//   [5..31] text bytes, ASCII (type 3)
//
// Build: Arduino AVR core, board "Arduino Leonardo", library "HID-Project".

#include <EEPROM.h>
#include "HID-Project.h"

#define PROTO_VERSION 1
#define KEY_COUNT 15
#define SLOT_SIZE 32
#define EE_MAGIC_ADDR 0
#define EE_SLOTS_ADDR 8
#define EE_MAGIC 0xD3

// Keys 10-12 are wired to pins 16, 14, 15 (in that order) on this deck. Measured by pressing the keys in
// physical order and reading which index fired (crates/opendesk-device/examples/watch_keys.rs).
const uint8_t PINS[KEY_COUNT] = {2, 3, 4, 5, 6, 7, 8, 9, 10, 16, 14, 15, A0, A1, A2};
const uint8_t DEBOUNCE_MS = 5;

struct Slot {
  uint8_t type;
  uint8_t mods;
  uint16_t code;
  uint8_t len;
  char text[27];
};

static_assert(sizeof(Slot) == SLOT_SIZE, "slot must be 32 bytes");

bool pressed[KEY_COUNT];
bool raw[KEY_COUNT];
uint32_t changedAt[KEY_COUNT];

char line[110];
uint8_t lineLen = 0;

// ---- storage ----

void loadSlot(uint8_t i, Slot &s) {
  EEPROM.get(EE_SLOTS_ADDR + i * SLOT_SIZE, s);
  if (s.type > 4) s.type = 0;
  if (s.len > sizeof(s.text)) s.len = sizeof(s.text);
}

void saveSlot(uint8_t i, const Slot &s) {
  const uint8_t *p = (const uint8_t *)&s;
  for (uint8_t b = 0; b < SLOT_SIZE; b++) EEPROM.update(EE_SLOTS_ADDR + i * SLOT_SIZE + b, p[b]);
}

void writeDefaults() {
  for (uint8_t i = 0; i < KEY_COUNT; i++) {
    Slot s;
    memset(&s, 0, sizeof(s));
    if (i < 12) {            // F13..F24, free to bind in any app
      s.type = 1;
      s.code = 0x68 + i;
    } else {                 // media: play/pause, previous, next
      s.type = 2;
      s.code = (i == 12) ? 0x00CD : (i == 13) ? 0x00B6 : 0x00B5;
    }
    saveSlot(i, s);
  }
  EEPROM.update(EE_MAGIC_ADDR, EE_MAGIC);
}

// ---- key output ----

void setMods(uint8_t mods, bool down) {
  for (uint8_t b = 0; b < 4; b++) {
    if (mods & (1 << b)) {
      // HID modifier usages: ctrl 0xE0, shift 0xE1, alt 0xE2, win 0xE3 (same order as the bits)
      KeyboardKeycode k = (KeyboardKeycode)(0xE0 + b);
      if (down) NKROKeyboard.add(k); else NKROKeyboard.remove(k);
    }
  }
}

void onPress(uint8_t i) {
  Slot s;
  loadSlot(i, s);
  switch (s.type) {
    case 1:
      setMods(s.mods, true);
      if (s.code) NKROKeyboard.add((KeyboardKeycode)s.code);
      NKROKeyboard.send();
      break;
    case 2:
      Consumer.press((ConsumerKeycode)s.code);
      break;
    case 3:
      for (uint8_t c = 0; c < s.len; c++) NKROKeyboard.write((uint8_t)s.text[c]);
      break;
    default:
      break;  // none, or app action handled by the PC
  }
}

void onRelease(uint8_t i) {
  Slot s;
  loadSlot(i, s);
  switch (s.type) {
    case 1:
      if (s.code) NKROKeyboard.remove((KeyboardKeycode)s.code);
      setMods(s.mods, false);
      NKROKeyboard.send();
      break;
    case 2:
      Consumer.release((ConsumerKeycode)s.code);
      break;
    default:
      break;
  }
}

void emit(uint8_t i, bool down) {
  if (!Serial) return;  // nobody has the port open
  Serial.print(F("K "));
  Serial.print(i);
  Serial.println(down ? F(" 1") : F(" 0"));
}

// ---- serial protocol ----

int hexVal(char c) {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'a' && c <= 'f') return c - 'a' + 10;
  if (c >= 'A' && c <= 'F') return c - 'A' + 10;
  return -1;
}

void handleLine(char *l) {
  char cmd = l[0];
  if (cmd == 'H') {
    Serial.print(F("OK DECK "));
    Serial.print(PROTO_VERSION);
    Serial.print(' ');
    Serial.println(KEY_COUNT);
  } else if (cmd == 'R') {
    int i = atoi(l + 1);
    if (i < 0 || i >= KEY_COUNT) { Serial.println(F("ERR index")); return; }
    Slot s;
    EEPROM.get(EE_SLOTS_ADDR + i * SLOT_SIZE, s);
    const uint8_t *p = (const uint8_t *)&s;
    Serial.print(F("S "));
    Serial.print(i);
    Serial.print(' ');
    for (uint8_t b = 0; b < SLOT_SIZE; b++) {
      if (p[b] < 16) Serial.print('0');
      Serial.print(p[b], HEX);
    }
    Serial.println();
  } else if (cmd == 'W') {
    char *sp = strchr(l + 2, ' ');
    if (!sp) { Serial.println(F("ERR format")); return; }
    *sp = 0;
    int i = atoi(l + 1);
    char *hex = sp + 1;
    if (i < 0 || i >= KEY_COUNT || strlen(hex) != SLOT_SIZE * 2) { Serial.println(F("ERR format")); return; }
    Slot s;
    uint8_t *p = (uint8_t *)&s;
    for (uint8_t b = 0; b < SLOT_SIZE; b++) {
      int hi = hexVal(hex[b * 2]), lo = hexVal(hex[b * 2 + 1]);
      if (hi < 0 || lo < 0) { Serial.println(F("ERR hex")); return; }
      p[b] = (hi << 4) | lo;
    }
    saveSlot(i, s);
    Serial.print(F("OK "));
    Serial.println(i);
  } else if (cmd == 'Z') {
    writeDefaults();
    Serial.println(F("OK"));
  } else {
    Serial.println(F("ERR unknown"));
  }
}

void pollSerial() {
  while (Serial.available()) {
    char c = Serial.read();
    if (c == '\r') continue;
    if (c == '\n') {
      line[lineLen] = 0;
      if (lineLen) handleLine(line);
      lineLen = 0;
    } else if (lineLen < sizeof(line) - 1) {
      line[lineLen++] = c;
    } else {
      lineLen = 0;  // overlong line, drop it
    }
  }
}

// ---- main ----

void setup() {
  for (uint8_t i = 0; i < KEY_COUNT; i++) pinMode(PINS[i], INPUT_PULLUP);
  if (EEPROM.read(EE_MAGIC_ADDR) != EE_MAGIC) writeDefaults();
  Serial.begin(115200);
  NKROKeyboard.begin();
  Consumer.begin();
}

void loop() {
  uint32_t now = millis();
  for (uint8_t i = 0; i < KEY_COUNT; i++) {
    bool down = digitalRead(PINS[i]) == LOW;
    if (down != raw[i]) {
      raw[i] = down;
      changedAt[i] = now;
    } else if (down != pressed[i] && (uint32_t)(now - changedAt[i]) >= DEBOUNCE_MS) {
      pressed[i] = down;
      if (down) onPress(i); else onRelease(i);
      emit(i, down);
    }
  }
  pollSerial();
}
