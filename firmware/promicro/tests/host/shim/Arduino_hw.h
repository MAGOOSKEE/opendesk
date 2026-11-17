// The part of the Arduino API that display.h touches (pins, delays, the TWI registers), for the host tests of
// the screen code. display_driver.cpp defines the hooks and simulates the screens behind them.
#pragma once
#include "Arduino.h"
#define _BV(b) (1 << (b))
#define TWINT 7
#define TWSTA 5
#define TWSTO 4
#define TWEN 2
#define INPUT 0
#define OUTPUT 1
#define INPUT_PULLUP 2
#define HIGH 1
#define LOW 0

void host_twcr_write(uint8_t v);
struct TwcrReg {
  uint8_t v = 0;
  TwcrReg &operator=(uint8_t x) { host_twcr_write(x); return *this; }
  operator uint8_t() const { return v; }
};
static TwcrReg TWCR;
static volatile uint8_t TWSR, TWDR, TWBR;

void pinMode(uint8_t pin, uint8_t mode);
void digitalWrite(uint8_t pin, uint8_t v);
void delay(unsigned long ms);
void delayMicroseconds(unsigned int us);

// Timer registers and tone() for the buzzer sequencer (sounds.h)
#define COM1A1 7
#define COM1B1 5
#define WGM11 1
#define WGM13 4
#define WGM12 3
#define CS11 1
#define COM3A1 7
#define WGM31 1
#define WGM33 4
#define WGM32 3
#define CS31 1
static volatile uint8_t TCCR1A, TCCR1B, TCCR3A, TCCR3B;
static volatile uint16_t ICR1, OCR1A, OCR1B, TCNT1, ICR3, OCR3A, TCNT3;
void tone(uint8_t pin, unsigned int hz);
void noTone(uint8_t pin);
unsigned long millis();
