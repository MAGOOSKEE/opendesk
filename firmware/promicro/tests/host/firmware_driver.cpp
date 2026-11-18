// Compiles the real sketch (promicro.ino) for the PC and runs it against simulated hardware: a serial port, an
// EEPROM kept in a file between "power ups", pins, a fake clock, and I2C screens (OLED or HD44780 behind a PCF8574).
//
//   firmware_driver <eeprom file> [<hex addr>:oled:<height> | <hex addr>:lcd:<cols>:<rows>]...
//
// Commands on stdin (the sketch only runs during `run`):
//   tx <line>        send a line to the serial port         dtr 0|1         set the DTR line
//   run <ms>         run loop() once per millisecond        in <pin> <0|1>  level of an input pin (0 = pressed)
//   analog <pin> <v> value of an analog input               pins <n>...     print the level the sketch drives on pins
//   dump <hex addr>  print the screen at that address, ends with "end"       mark <text>   print "## <text>"
// Output: "< line" for every line the sketch sends, "HID ..." for keyboard and media output, "STRIP ..." for a
// WS2812 frame, "REBOOT" when the sketch reboots itself (the process then ends; the EEPROM is saved).
#include "Arduino_fw.h"
#include <iostream>
#include <sstream>
#include <map>
#include "hw_models.h"
#include "../../promicro.ino"

static std::string eepromFile;

void pinMode(uint8_t, uint8_t) {}
void digitalWrite(uint8_t pin, uint8_t v) { g_pin_out[pin & 31] = v; }
void delay(unsigned long ms) { g_ms += ms; }
void delayMicroseconds(unsigned int) {}
unsigned long millis() { return g_ms; }
void tone(uint8_t, unsigned int hz) { printf("BUZ tone %u\n", hz); }
void noTone(uint8_t) { printf("BUZ off\n"); }
void host_ws2812(uint8_t pin, uint8_t count, uint8_t page, bool fill, uint8_t level) {
  printf("STRIP pin=%u count=%u page=%u fill=%u level=%u\n", pin, count, page, fill, level);
}

void host_reboot() {
  FILE *f = fopen(eepromFile.c_str(), "wb");
  if (f) { fwrite(g_eeprom, 1, sizeof(g_eeprom), f); fclose(f); }
  printf("REBOOT\n");
  fflush(stdout);
  exit(0);
}

// ---- simulated I2C devices ----
struct Dev {
  uint8_t addr = 0;
  bool oled = false;
  int height = 64;
  Oled o;
  Lcd l;
  bool pcfEn = false;
};
static std::map<int, Dev> devs;
static Dev *cur = nullptr;
static int twiStage = 0;  // 1 address byte next, 2 control byte next (OLED), 3 data
static uint8_t control = 0;
static bool acked = false;

void host_twcr_write(uint8_t v) {
  TWCR.v = v & ~_BV(TWINT);
  if (v & _BV(TWSTA)) {
    twiStage = 1;
    TWSR = 0x08;
    TWCR.v |= _BV(TWINT);
  } else if (v & _BV(TWSTO)) {
    twiStage = 0;
    TWCR.v &= ~_BV(TWSTO);
  } else if (v & _BV(TWINT)) {
    if (twiStage == 1) {
      auto it = devs.find(TWDR >> 1);
      cur = it == devs.end() ? nullptr : &it->second;
      acked = cur != nullptr;
      TWSR = acked ? 0x18 : 0x20;
      twiStage = (acked && cur->oled) ? 2 : 3;
    } else {
      if (twiStage == 2) {
        control = TWDR;
        twiStage = 3;
      } else if (acked && cur->oled) {
        uint8_t b = TWDR;
        Oled &o = cur->o;
        if (control == 0x00) {
          if ((b & 0xF8) == 0xB0) o.page = b & 7;
          else if (b <= 0x0F) o.col = (o.col & 0xF0) | b;
          else if (b >= 0x10 && b <= 0x1F) o.col = (o.col & 0x0F) | ((b & 0x0F) << 4);
        } else if (control == 0x40) {
          if (o.col < 132) o.fb[o.page][o.col] = b;
          o.col++;
        }
      } else if (acked) {
        uint8_t b = TWDR;
        bool en = b & 4;
        if (cur->pcfEn && !en) cur->l.latch(b & 1, b >> 4);
        cur->pcfEn = en;
      }
      TWSR = acked ? 0x28 : 0x30;
    }
    TWCR.v |= _BV(TWINT);
  }
}

static void dump(int addr) {
  auto it = devs.find(addr);
  if (it == devs.end()) { printf("no device\nend\n"); return; }
  Dev &d = it->second;
  if (d.oled) {
    for (int y = 0; y < d.height; y++) {
      std::string s;
      for (int x = 0; x < 128; x++) s += ((d.o.fb[y / 8][x] >> (y % 8)) & 1) ? '#' : '.';
      printf("%s\n", s.c_str());
    }
  } else {
    for (int r = 0; r < d.l.rows; r++) printf("|%s|\n", d.l.row(r).c_str());
  }
  printf("end\n");
}

int main(int argc, char **argv) {
  eepromFile = argc > 1 ? argv[1] : "eeprom.bin";
  memset(g_eeprom, 0xFF, sizeof(g_eeprom));  // a blank chip
  if (FILE *f = fopen(eepromFile.c_str(), "rb")) {
    size_t n = fread(g_eeprom, 1, sizeof(g_eeprom), f);
    (void)n;
    fclose(f);
  }
  for (int i = 2; i < argc; i++) {  // I2C devices
    std::string a = argv[i];
    std::vector<std::string> t;
    std::stringstream ss(a);
    for (std::string x; std::getline(ss, x, ':');) t.push_back(x);
    Dev d;
    d.addr = (uint8_t)std::stoi(t[0], nullptr, 16);
    if (t[1] == "oled") { d.oled = true; d.height = std::stoi(t[2]); }
    else d.l.setGeometry(std::stoi(t[2]), std::stoi(t[3]));
    devs[d.addr] = d;
  }
  for (int i = 0; i < 32; i++) { g_pin_in[i] = 1; g_analog[i] = 512; }

  setup();

  std::string line;
  while (std::getline(std::cin, line)) {
    std::istringstream in(line);
    std::string cmd;
    in >> cmd;
    if (cmd == "tx") {
      std::string t;
      std::getline(in, t);
      if (!t.empty()) t.erase(0, 1);
      for (char c : t) Serial.rx.push_back((uint8_t)c);
      Serial.rx.push_back('\n');
    } else if (cmd == "dtr") {
      int v;
      in >> v;
      Serial.dtrv = v != 0;
    } else if (cmd == "run") {
      int ms;
      in >> ms;
      for (int i = 0; i < ms; i++) { g_ms++; loop(); }
    } else if (cmd == "in") {
      int p, v;
      in >> p >> v;
      g_pin_in[p & 31] = v;
    } else if (cmd == "analog") {
      int p, v;
      in >> p >> v;
      g_analog[p & 31] = v;
    } else if (cmd == "pins") {
      int p;
      printf("PINS");
      while (in >> p) printf(" %d=%d", p, g_pin_out[p & 31]);
      printf("\n");
    } else if (cmd == "dump") {
      std::string a;
      in >> a;
      dump(std::stoi(a, nullptr, 16));
    } else if (cmd == "mark") {
      std::string t;
      std::getline(in, t);
      printf("##%s\n", t.c_str());
    }
    fflush(stdout);
  }
  return 0;
}
