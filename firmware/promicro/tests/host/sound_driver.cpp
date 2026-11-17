// Runs firmware/promicro/sounds.h (the non blocking buzzer sequencer) against a fake clock, and prints what the
// buzzer output does over time. Commands on stdin:
//   pin <n> <flags>   buzzer pin and flags      play <id>      tone <hz> <ms>      stop      run <ms>
// Output lines: "<time ms> <state>" whenever the output changes; state is "off", "tone <hz>" (50 % square wave
// from tone()) or "pwm ch<1|2|3> <hz> <duty percent>" (a hardware PWM channel, reduced duty).
#include <iostream>
#include <sstream>
#include <string>
#include "Arduino_hw.h"
#include "../../config.h"
static Cfg cfg;
#include "../../sounds.h"

static unsigned long now_ms = 0;
static unsigned toneHz = 0;

unsigned long millis() { return now_ms; }
void tone(uint8_t, unsigned int hz) { toneHz = hz; }
void noTone(uint8_t) { toneHz = 0; }

static std::string state() {
  char b[64];
  if (TCCR3B) {
    unsigned top = ICR3;
    snprintf(b, sizeof b, "pwm ch3 %u %u", (unsigned)(2000000.0 / (top + 1) + 0.5), (unsigned)(OCR3A * 100.0 / (top + 1) + 0.5));
    return b;
  }
  if (TCCR1B) {
    unsigned top = ICR1, ocr = (TCCR1A & _BV(COM1A1)) ? OCR1A : OCR1B, ch = (TCCR1A & _BV(COM1A1)) ? 1 : 2;
    snprintf(b, sizeof b, "pwm ch%u %u %u", ch, (unsigned)(2000000.0 / (top + 1) + 0.5), (unsigned)(ocr * 100.0 / (top + 1) + 0.5));
    return b;
  }
  if (toneHz) {
    snprintf(b, sizeof b, "tone %u", toneHz);
    return b;
  }
  return "off";
}

static std::string last = "off";
static void note() {
  std::string s = state();
  if (s != last) {
    printf("%lu %s\n", now_ms, s.c_str());
    last = s;
  }
}

int main() {
  cfg.buzPin = NONE;
  std::string line;
  while (std::getline(std::cin, line)) {
    std::istringstream in(line);
    std::string cmd;
    in >> cmd;
    if (cmd == "pin") {
      int p, f;
      in >> p >> f;
      cfg.buzPin = p;
      cfg.buzFlags = f;
    } else if (cmd == "play") {
      int id;
      in >> id;
      soundPlay(id);
    } else if (cmd == "tone") {
      int hz, ms;
      in >> hz >> ms;
      soundTone(hz, ms);
    } else if (cmd == "stop") {
      soundPlay(0);
    } else if (cmd == "run") {
      int ms;
      in >> ms;
      for (int i = 0; i < ms; i++) {
        now_ms++;
        soundPoll();
        note();
      }
      continue;
    }
    note();
  }
}
