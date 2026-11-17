// UI sounds and tones on the buzzer, played by a small non blocking sequencer (protocol v2.1 `BS`, and `BZ`).
// Needs a global `Cfg cfg` (for the buzzer pin) declared before it is included; see promicro.ino and
// tests/host/sound_driver.cpp, which runs this same code against a fake clock.
#pragma once
#include "config.h"

// ---- buzzer: a small non blocking sequencer ----
// A sound is one to three notes (config.h). soundPoll() runs every loop and moves on when a note is over, so key
// scanning and the serial port never wait for a beep. Plain notes use tone() (Timer3, 50 % duty). A *quiet* note
// uses a reduced (about 10 %) duty cycle when the buzzer pin has Timer1 or Timer3 PWM (pins 9, 10 and 5);
// elsewhere the same note is shortened to 20 ms.

static const Note *sndSeq;      // PROGMEM sequence being played, NULL for the custom (BZ) note
static Note sndCustom;
static uint8_t sndIdx, sndLen;
static bool sndOn = false;
static uint8_t sndPwm = 0;      // PWM channel running now: 1 = OC1A, 2 = OC1B, 3 = OC3A, 0 = tone() or silence
static uint16_t sndT0, sndMs;   // millis() at the start of the current note, and its length

static uint8_t pwmChannel(uint8_t pin) { return pin == 9 ? 1 : pin == 10 ? 2 : pin == 5 ? 3 : 0; }

static void soundOut(uint16_t hz, uint8_t quietPwm) {  // quietPwm: PWM channel, or 0 for a plain tone
  if (!hz) return;
  if (quietPwm) {
    uint16_t top = (uint16_t)(2000000UL / hz) - 1;  // prescaler 8
    uint16_t duty = top / 10;
    if (quietPwm == 3) {
      TCCR3A = _BV(COM3A1) | _BV(WGM31);
      TCCR3B = _BV(WGM33) | _BV(WGM32) | _BV(CS31);
      ICR3 = top; OCR3A = duty; TCNT3 = 0;
    } else {
      TCCR1A = _BV(quietPwm == 1 ? COM1A1 : COM1B1) | _BV(WGM11);
      TCCR1B = _BV(WGM13) | _BV(WGM12) | _BV(CS11);
      ICR1 = top;
      if (quietPwm == 1) OCR1A = duty; else OCR1B = duty;
      TCNT1 = 0;
    }
    sndPwm = quietPwm;
  } else {
    tone(cfg.buzPin, hz);
  }
}

static void soundSilence() {
  if (sndPwm == 3) { TCCR3A = 0; TCCR3B = 0; }
  else if (sndPwm) { TCCR1A = 0; TCCR1B = 0; }
  sndPwm = 0;
  noTone(cfg.buzPin);   // also drives the pin low
}

static void soundNote() {
  Note n;
  if (sndSeq) memcpy_P(&n, sndSeq + sndIdx, sizeof(Note)); else n = sndCustom;
  uint8_t ch = n.quiet ? pwmChannel(cfg.buzPin) : 0;
  if (n.quiet && !ch && n.ms > 20) n.ms = 20;
  soundSilence();
  soundOut(n.hz, ch);
  sndT0 = (uint16_t)millis();
  sndMs = n.ms;
}

static void soundStop() {
  if (cfg.buzPin == NONE) return;
  sndOn = false;
  soundSilence();
}

static void soundPlay(uint8_t id) {   // 1..SOUND_MAX, 0 = stop
  if (cfg.buzPin == NONE) return;
  if (id == 0 || id > SOUND_MAX) { soundStop(); return; }
  sndSeq = NOTES + pgm_read_byte(&SOUND_FIRST[id - 1]);
  sndLen = pgm_read_byte(&SOUND_LEN[id - 1]);
  sndIdx = 0;
  sndOn = true;
  soundNote();
}

static void soundTone(uint16_t hz, uint16_t ms) {   // BZ: one custom note, hz 0 = silence
  if (cfg.buzPin == NONE) return;
  if (hz == 0 || ms == 0) { soundStop(); return; }
  sndCustom.hz = hz < 31 ? 31 : hz > 8000 ? 8000 : hz;
  sndCustom.ms = ms > 2000 ? 2000 : ms;
  sndCustom.quiet = 0;
  sndSeq = NULL;
  sndLen = 1;
  sndIdx = 0;
  sndOn = true;
  soundNote();
}

static void soundPoll() {
  if (!sndOn || (uint16_t)((uint16_t)millis() - sndT0) < sndMs) return;
  if (++sndIdx < sndLen) { soundNote(); return; }
  soundStop();
}
