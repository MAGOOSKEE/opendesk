// Runs firmware/promicro/display.h and splash.h on the PC against simulated screens: an HD44780 character LCD
// (4 bit parallel, or behind a PCF8574 backpack) and an SSD1306 / SH1106 OLED. Reads commands on stdin:
//   lcd <4|5> <cols> <rows>     oled <1|2|3>      text <row> <col> <text...>      bar <row> <col> <w> <pct>
//   clear      logo      notfound      rowaddr <cols> <row>      dump
// `dump` prints the character LCD as text (custom character 0, the bar block, shows as '#'), or the OLED as
// one line of '#' and '.' per pixel row, and ends with a line "end".
#include <iostream>
#include <sstream>
#include <string>
#include "Arduino_hw.h"
#include "../../config.h"
#include "../../display.h"
#include "../../splash.h"

#include "hw_models.h"

static Lcd lcd;
static Oled oled;
static int attached = 0;  // 1 LCD parallel, 2 LCD on I2C, 3 OLED
static uint8_t devAddr = 0;

// parallel wiring used by the test: rs, en, d4..d7
static const uint8_t PAR_PINS[6] = {4, 5, 6, 7, 8, 9};
static int pins[32];
static bool pcfEn = false;

void pinMode(uint8_t, uint8_t) {}
void delay(unsigned long) {}
void delayMicroseconds(unsigned int) {}
void digitalWrite(uint8_t pin, uint8_t v) {
  bool wasEn = pins[PAR_PINS[1]];
  pins[pin] = v;
  if (attached == 1 && pin == PAR_PINS[1] && wasEn && !v) {
    uint8_t nib = 0;
    for (int k = 0; k < 4; k++) nib |= (pins[PAR_PINS[2 + k]] & 1) << k;
    lcd.latch(pins[PAR_PINS[0]], nib);
  }
}

static int stage = 0;  // 0 idle, 1 address byte comes next, 2 control byte comes next (OLED), 3 data
static uint8_t control = 0;
static bool acked = false;

static void oledByte(uint8_t b) {
  Oled &o = oled;
  if (control == 0x00) {  // command stream
    if ((b & 0xF8) == 0xB0) o.page = b & 7;
    else if (b <= 0x0F) o.col = (o.col & 0xF0) | b;
    else if (b >= 0x10 && b <= 0x1F) o.col = (o.col & 0x0F) | ((b & 0x0F) << 4);
    // everything else (init sequence, contrast) does not matter for the picture
  } else if (control == 0x40) {
    if (o.col < 132) o.fb[o.page][o.col] = b;
    o.col++;
  }
}

void host_twcr_write(uint8_t v) {
  TWCR.v = v & ~_BV(TWINT);
  if (v & _BV(TWSTA)) {
    stage = 1;
    TWSR = 0x08;
    TWCR.v |= _BV(TWINT);
  } else if (v & _BV(TWSTO)) {
    stage = 0;
    TWCR.v &= ~_BV(TWSTO);
  } else if (v & _BV(TWINT)) {
    if (stage == 1) {  // address byte
      acked = (TWDR >> 1) == devAddr && attached >= 2;
      TWSR = acked ? 0x18 : 0x20;
      stage = attached == 3 ? 2 : 3;
    } else {
      if (stage == 2) {
        control = TWDR;
        stage = 3;
      } else if (attached == 3) {
        oledByte(TWDR);
      } else if (attached == 2) {  // PCF8574 backpack: bit 0 RS, bit 2 EN, bits 4..7 data
        uint8_t b = TWDR;
        bool en = b & 4;
        if (pcfEn && !en) lcd.latch(b & 1, b >> 4);
        pcfEn = en;
      }
      TWSR = acked ? 0x28 : 0x30;
    }
    TWCR.v |= _BV(TWINT);
  }
}

static Scr cfg;

static void dumpOled() {
  int h = cfg.rows * 8, off = (cfg.kind == SCR_SH1106) ? 2 : 0;
  for (int y = 0; y < h; y++) {
    std::string s;
    for (int x = 0; x < 128; x++) s += ((oled.fb[y / 8][x + off] >> (y % 8)) & 1) ? '#' : '.';
    std::cout << s << "\n";
  }
}

int main() {
  std::string line;
  while (std::getline(std::cin, line)) {
    std::istringstream in(line);
    std::string cmd;
    in >> cmd;
    if (cmd == "lcd") {
      int kind, cols, rows;
      in >> kind >> cols >> rows;
      memset(&cfg, 0, sizeof(cfg));
      cfg.kind = kind;
      cfg.cols = cols;
      cfg.rows = rows;
      cfg.addr = 0x27;
      memcpy(cfg.pin, PAR_PINS, 6);
      lcd.setGeometry(cols, rows);
      attached = kind == SCR_LCD_PAR ? 1 : 2;
      devAddr = 0x27;
      scrBegin(cfg);
      std::cout << (cfg.ok ? "begun" : "NOT begun") << (lcd.seenDisplayOn ? " display-on" : " display-off") << "\n";
    } else if (cmd == "oled") {
      int kind;
      in >> kind;
      memset(&cfg, 0, sizeof(cfg));
      cfg.kind = kind;
      cfg.cols = 16;
      cfg.rows = kind == SCR_SSD1306_32 ? 4 : 8;
      cfg.addr = 0x3C;
      oled = Oled();
      attached = 3;
      devAddr = 0x3C;
      scrBegin(cfg);
      std::cout << (cfg.ok ? "begun" : "NOT begun") << "\n";
    } else if (cmd == "text") {
      int r, c;
      in >> r >> c;
      std::string t;
      std::getline(in, t);
      if (!t.empty()) t.erase(0, 1);
      scrText(cfg, r, c, t.c_str(), t.size() > 40 ? 40 : t.size());
    } else if (cmd == "bar") {
      int r, c, w, p;
      in >> r >> c >> w >> p;
      scrBar(cfg, r, c, w, p);
    } else if (cmd == "clear") {
      scrClear(cfg);
    } else if (cmd == "logo") {
      splashLogo(cfg);
    } else if (cmd == "notfound") {
      splashNotFound(cfg);
    } else if (cmd == "rowaddr") {
      int cols, row;
      in >> cols >> row;
      printf("%d\n", lcdRowAddr(cols, row));
    } else if (cmd == "dump") {
      if (attached == 3) dumpOled();
      else for (int r = 0; r < lcd.rows; r++) std::cout << "|" << lcd.row(r) << "|\n";
      std::cout << "end\n";
    }
    std::cout.flush();
    fflush(stdout);
  }
}
