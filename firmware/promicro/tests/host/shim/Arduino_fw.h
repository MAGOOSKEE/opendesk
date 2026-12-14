// Enough of the Arduino AVR core, HID-Project, EEPROM and the watchdog to compile the whole sketch
// (promicro.ino) on a PC and run it against simulated hardware: see firmware_driver.cpp. Single translation unit.
#pragma once
#include <deque>
#include <string>
#include <vector>
#include <stdio.h>
#include <stdlib.h>
#include "Arduino_hw.h"

#define strcmp_P strcmp
#define ISR(v) static void v()
#define TIMER0_COMPA_vect timer0_compa
#define WDTO_15MS 0
static volatile uint8_t OCR0A, TIMSK0, MCUSR;
#define OCIE0A 1
static inline void noInterrupts() {}
static inline void interrupts() {}

// ---- time, pins ----
static unsigned long g_ms = 0;
static int g_analog[32];
static int g_pin_in[32];    // what an input pin reads (1 = pulled up, 0 = switch pressed)
static int g_pin_out[32];   // what the sketch last wrote
static inline unsigned long micros() { return g_ms * 1000UL; }
// The analog channel names of the digital pins that double as analog inputs: as in the Leonardo core.
#define A6 24
#define A7 25
#define A8 26
#define A9 27
#define A10 28
static inline int analogRead(uint8_t pin) { return g_analog[pin & 31]; }
static inline int digitalRead(uint8_t pin) { return g_pin_in[pin & 31]; }

// ---- EEPROM ----
static uint8_t g_eeprom[1024];
static inline uint8_t eeprom_read_byte(const uint8_t *a) { return g_eeprom[(size_t)a]; }
static inline void eeprom_update_byte(uint8_t *a, uint8_t v) { g_eeprom[(size_t)a] = v; }
static inline void eeprom_read_block(void *d, const void *a, size_t n) { memcpy(d, g_eeprom + (size_t)a, n); }
static inline void eeprom_update_block(const void *s, void *a, size_t n) { memcpy(g_eeprom + (size_t)a, s, n); }
static inline uint32_t eeprom_read_dword(const uint32_t *a) { uint32_t v; memcpy(&v, g_eeprom + (size_t)a, 4); return v; }
static inline void eeprom_update_dword(uint32_t *a, uint32_t v) { memcpy(g_eeprom + (size_t)a, &v, 4); }

// ---- watchdog: the sketch reboots by enabling it; the driver saves the EEPROM and ends the process ----
[[noreturn]] void host_reboot();
static inline void wdt_enable(int) { host_reboot(); }
static inline void wdt_disable() {}

// ---- USB: serial and HID ----
struct SerialT {
  std::deque<uint8_t> rx;
  std::string line;
  bool dtrv = false;
  void begin(unsigned long) {}
  int available() { return (int)rx.size(); }
  int read() { int c = rx.front(); rx.pop_front(); return c; }
  int availableForWrite() { return 64; }
  void flush() {}
  bool dtr() { return dtrv; }
  size_t write(const uint8_t *p, size_t n) {
    for (size_t i = 0; i < n; i++) {
      if (p[i] == '\n') { printf("< %s\n", line.c_str()); line.clear(); } else line += (char)p[i];
    }
    return n;
  }
};
static SerialT Serial;

typedef uint16_t KeyboardKeycode;
typedef uint16_t ConsumerKeycode;
struct KbdT {
  void begin() {}
  void add(KeyboardKeycode k) { printf("HID add %u\n", k); }
  void remove(KeyboardKeycode k) { printf("HID remove %u\n", k); }
  void send() {}
  void write(uint8_t c) { printf("HID write %c\n", c); }
};
struct ConsT {
  void begin() {}
  void press(ConsumerKeycode k) { printf("HID media press %u\n", k); }
  void release(ConsumerKeycode k) { printf("HID media release %u\n", k); }
};
struct UsbT { void detach() {} };
static KbdT NKROKeyboard;
static ConsT Consumer;
static UsbT USBDevice;
