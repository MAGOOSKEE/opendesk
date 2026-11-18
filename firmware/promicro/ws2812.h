// Tiny bit-banged WS2812 driver for a 16 MHz AVR. Sends one frame of `count` pixels (GRB order) in which
// only the current page's pixel is on, or every pixel up to it (fill mode). Interrupts are off for the frame, so the strip is limited to STRIP_MAX pixels
// (about 0.5 ms). Cycle budget per bit (st = 2 cycles, pin changes on the second):
//   bit 1: high 13 cycles (0.81 us), low 9 (0.56 us)     bit 0: high 6 cycles (0.375 us), low 17 (1.06 us)
#pragma once
#include <Arduino.h>

#ifdef __AVR__
static inline void ws2812Byte(volatile uint8_t *port, uint8_t hi, uint8_t lo, uint8_t b) {
  uint8_t cnt = 8;
  asm volatile(
    "1:\n\t"
    "st   %a[p], %[hi]\n\t"   // 2  pin high
    "nop\n\tnop\n\tnop\n\t"    // 3
    "sbrs %[b], 7\n\t"        // 1 (2 when the bit is set: skips the next store)
    "st   %a[p], %[lo]\n\t"   // 2  bit 0: pin low here
    "lsl  %[b]\n\t"           // 1
    "nop\n\tnop\n\tnop\n\tnop\n\tnop\n\t"         // 5
    "st   %a[p], %[lo]\n\t"   // 2  bit 1: pin low here
    "nop\n\tnop\n\tnop\n\tnop\n\t"                // 4
    "dec  %[c]\n\t"           // 1
    "brne 1b\n\t"             // 2 (1 on the last bit)
    : [c] "+r"(cnt), [b] "+r"(b)
    : [p] "e"(port), [hi] "r"(hi), [lo] "r"(lo)
    : "memory");
}

// Pixel i is on when i == page (single mode) or i <= page (fill mode: a progress bar).
static void ws2812Show(uint8_t pin, uint8_t count, uint8_t page, bool fill, uint8_t level) {
  uint8_t bit = digitalPinToBitMask(pin);
  volatile uint8_t *port = portOutputRegister(digitalPinToPort(pin));
  uint8_t sreg = SREG;
  cli();
  uint8_t hi = *port | bit;
  uint8_t lo = *port & ~bit;
  // Lit colour, scaled by `level`: a dim teal.
  uint8_t g = (uint16_t)0x40 * level / 255;
  uint8_t r = 0;
  uint8_t bl = (uint16_t)0x30 * level / 255;
  for (uint8_t i = 0; i < count; i++) {
    bool on = fill ? (i <= page) : (i == page);
    ws2812Byte(port, hi, lo, on ? g : 0);
    ws2812Byte(port, hi, lo, on ? r : 0);
    ws2812Byte(port, hi, lo, on ? bl : 0);
  }
  *port = lo;
  SREG = sreg;
  // The strip latches after 50+ us of low; the caller never sends frames back to back.
}
#else
// Host tests (tests/host/firmware_driver.cpp): the frame is reported, not sent.
void host_ws2812(uint8_t pin, uint8_t count, uint8_t page, bool fill, uint8_t level);
static void ws2812Show(uint8_t pin, uint8_t count, uint8_t page, bool fill, uint8_t level) { host_ws2812(pin, count, page, fill, level); }
#endif
