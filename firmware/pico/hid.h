// USB HID for the Pico: one NKRO keyboard report (modifiers + a 224 bit key bitmap) and one consumer control report,
// next to the CDC serial port (Adafruit TinyUSB). Reports go through a small queue that is drained from loop(), so
// nothing here ever waits for the host: if the host does not poll, the queue coalesces to the latest state.
#pragma once
#include <Adafruit_TinyUSB.h>

#define USB_VID_OD 0x2E8A   // Raspberry Pi's vendor id, as the app's KNOWN_VIDS expects
#define USB_PID_OD 0xDE5C   // TEST product id, not allocated: see README.md before shipping anything with it
#define RID_KBD 1
#define RID_CONS 2
#define KB_MAP_BYTES 28     // bitmap of keyboard usages 0x00..0xDF
#define CONS_N 4            // consumer usages held at once

static const uint8_t HID_DESC[] = {
  // Keyboard, report id 1: 1 byte of modifiers, then 224 key bits (any number of keys at once)
  0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, RID_KBD,
  0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02,
  0x05, 0x07, 0x19, 0x00, 0x29, 0xDF, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0xE0, 0x81, 0x02,
  0xC0,
  // Consumer control, report id 2: four 16 bit usages
  0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x85, RID_CONS,
  0x15, 0x00, 0x26, 0xFF, 0x03, 0x19, 0x00, 0x2A, 0xFF, 0x03, 0x75, 0x10, 0x95, CONS_N, 0x81, 0x00,
  0xC0,
};

static Adafruit_USBD_HID usbHid;

// ---- state and report queue ----

struct HidRep {
  uint8_t id, len;
  uint8_t d[1 + KB_MAP_BYTES];
};
#define REP_N 64
static HidRep repQ[REP_N];
static uint8_t repHead = 0, repTail = 0;     // core 0 only

static uint8_t kbMods = 0;
static uint8_t kbMap[KB_MAP_BYTES];
static uint16_t consUse[CONS_N];
static bool hidResync = true;                // send the full state once the host is there

static inline uint8_t repCount() { return (repHead - repTail) & (REP_N - 1); }

static void repPush(const HidRep &r) {
  uint8_t next = (repHead + 1) & (REP_N - 1);
  if (next == repTail) {                     // full: reports are snapshots, so the newest one replaces the previous
    repQ[(repHead - 1) & (REP_N - 1)] = r;
    return;
  }
  repQ[repHead] = r;
  repHead = next;
}

static void kbCommit() {
  HidRep r;
  r.id = RID_KBD;
  r.len = 1 + KB_MAP_BYTES;
  r.d[0] = kbMods;
  memcpy(r.d + 1, kbMap, KB_MAP_BYTES);
  repPush(r);
}

static void consCommit() {
  HidRep r;
  r.id = RID_CONS;
  r.len = 2 * CONS_N;
  for (uint8_t i = 0; i < CONS_N; i++) { r.d[2 * i] = consUse[i] & 0xFF; r.d[2 * i + 1] = consUse[i] >> 8; }
  repPush(r);
}

// Press or release a keyboard usage (0xE0..0xE7 are the modifier keys). Call kbCommit() when done changing.
static void kbSet(uint16_t usage, bool down) {
  if (usage >= 0xE0 && usage <= 0xE7) {
    if (down) kbMods |= 1 << (usage - 0xE0); else kbMods &= ~(1 << (usage - 0xE0));
  } else if (usage > 0 && usage < 0xE0) {
    if (down) kbMap[usage >> 3] |= 1 << (usage & 7); else kbMap[usage >> 3] &= ~(1 << (usage & 7));
  }
}

static void consSet(uint16_t usage, bool down) {
  if (!usage || usage > 0x3FF) return;
  if (down) {
    for (uint8_t i = 0; i < CONS_N; i++) if (consUse[i] == usage) return;
    for (uint8_t i = 0; i < CONS_N; i++) if (!consUse[i]) { consUse[i] = usage; break; }
  } else {
    for (uint8_t i = 0; i < CONS_N; i++) if (consUse[i] == usage) consUse[i] = 0;
  }
  consCommit();
}

// Sends at most one queued report per call, only when the endpoint is free.
static void hidTick() {
  if (!TinyUSBDevice.mounted()) {
    repTail = repHead;
    hidResync = true;
    return;
  }
  if (hidResync) {
    hidResync = false;
    kbCommit();
    consCommit();
  }
  if (repTail != repHead && usbHid.ready()) {
    const HidRep &r = repQ[repTail];
    if (usbHid.sendReport(r.id, r.d, r.len)) repTail = (repTail + 1) & (REP_N - 1);
  }
}

// ---- typing text (US layout) ----
// Returns the usage for an ASCII character and says whether Shift is needed.
static uint8_t asciiUsage(char c, bool &shift) {
  shift = false;
  if (c >= 'a' && c <= 'z') return 0x04 + (c - 'a');
  if (c >= 'A' && c <= 'Z') { shift = true; return 0x04 + (c - 'A'); }
  if (c >= '1' && c <= '9') return 0x1E + (c - '1');
  if (c == '0') return 0x27;
  static const char shifted[] = "!@#$%^&*()";
  for (uint8_t i = 0; i < 10; i++)
    if (c == shifted[i]) { shift = true; return i == 9 ? 0x27 : 0x1E + i; }
  switch (c) {
    case ' ': return 0x2C;
    case '-': return 0x2D;
    case '_': shift = true; return 0x2D;
    case '=': return 0x2E;
    case '+': shift = true; return 0x2E;
    case '[': return 0x2F;
    case '{': shift = true; return 0x2F;
    case ']': return 0x30;
    case '}': shift = true; return 0x30;
    case '\\': return 0x31;
    case '|': shift = true; return 0x31;
    case ';': return 0x33;
    case ':': shift = true; return 0x33;
    case '\'': return 0x34;
    case '"': shift = true; return 0x34;
    case '`': return 0x35;
    case '~': shift = true; return 0x35;
    case ',': return 0x36;
    case '<': shift = true; return 0x36;
    case '.': return 0x37;
    case '>': shift = true; return 0x37;
    case '/': return 0x38;
    case '?': shift = true; return 0x38;
  }
  return 0;
}

#define TYPE_Q 256
static char typeQ[TYPE_Q];
static uint16_t typeHead = 0, typeTail = 0;

static void typeText(const char *s, uint8_t n) {
  for (uint8_t i = 0; i < n; i++) {
    uint16_t next = (typeHead + 1) % TYPE_Q;
    if (next == typeTail) return;            // full: drop the rest
    typeQ[typeHead] = s[i];
    typeHead = next;
  }
}

// Types one queued character (press + release) whenever the report queue has drained.
static void typeTick() {
  if (typeHead == typeTail || repCount() > 2) return;
  char c = typeQ[typeTail];
  typeTail = (typeTail + 1) % TYPE_Q;
  bool shift;
  uint8_t u = asciiUsage(c, shift);
  if (!u) return;
  uint8_t savedMods = kbMods;
  if (shift) kbMods |= 2;
  kbSet(u, true);
  kbCommit();
  kbSet(u, false);
  kbMods = savedMods;
  kbCommit();
}

static void usbBegin() {
  TinyUSBDevice.detach();                    // the core already started USB; come back with our own identity
  TinyUSBDevice.setID(USB_VID_OD, USB_PID_OD);
  TinyUSBDevice.setManufacturerDescriptor("OpenDesk");
  TinyUSBDevice.setProductDescriptor("OpenDesk");
  usbHid.setPollInterval(1);
  usbHid.setReportDescriptor(HID_DESC, sizeof(HID_DESC));
  usbHid.begin();
  delay(50);
  TinyUSBDevice.attach();
}
