// Host test driver for the parts of the firmware that need no hardware. Reads one command per line on stdin:
//   <hex>                         a descriptor: prints how config.h's parseDesc judges it
//   ROW <cols> <row>              HD44780 DDRAM address of a row (layout.h)
//   CLIP <cols> <rows> <row> <col> <n>   how many characters of a text fit
//   BAR <w> <pct>                 filled cells of a character LCD bar
//   NOAPP <cols> <rows> <graphic> the "App not found" layout
//   COLS64 / COLS32               the logo bitmaps as SSD1306 page bytes (hex), and the lit pixel counts
#include "../../config.h"
#include "../../layout.h"
#include "../../opendesk_logo.h"
#include <iostream>
#include <string>
#include <vector>

static bool starts(const std::string &s, const char *p) { return s.rfind(p, 0) == 0; }

static void cols(const char *name, const uint8_t *bmp, uint8_t w, uint8_t h) {
  unsigned lit = 0;
  for (unsigned i = 0; i < (unsigned)w * h / 8; i++)
    for (uint8_t b = bmp[i]; b; b &= b - 1) lit++;
  printf("%s lit=%u ", name, lit);
  for (uint8_t p = 0; p < h / 8; p++)
    for (uint8_t x = 0; x < w; x++) printf("%02X", bmpColByte(bmp, w, x, p));
  printf("\n");
}

int main() {
  std::string line;
  while (std::getline(std::cin, line)) {
    if (starts(line, "ROW ")) {
      unsigned c, r;
      sscanf(line.c_str() + 4, "%u %u", &c, &r);
      printf("ROW 0x%02X\n", lcdRowAddr(c, r));
      continue;
    }
    if (starts(line, "CLIP ")) {
      unsigned c, rs, r, col, n;
      sscanf(line.c_str() + 5, "%u %u %u %u %u", &c, &rs, &r, &col, &n);
      printf("CLIP %u\n", clipLen(c, rs, r, col, n));
      continue;
    }
    if (starts(line, "BAR ")) {
      unsigned w, pct;
      sscanf(line.c_str() + 4, "%u %u", &w, &pct);
      printf("BAR %u\n", barFilledCells(w, pct));
      continue;
    }
    if (starts(line, "NOAPP ")) {
      unsigned c, r, g;
      sscanf(line.c_str() + 6, "%u %u %u", &c, &r, &g);
      NoApp m = noAppLayout(c, r, g != 0);
      printf("NOAPP n=%u sign=%d text=%u", m.n, m.signRow, m.textRow);
      for (uint8_t i = 0; i < m.n; i++) printf("|%s", m.line[i]);
      printf("\n");
      continue;
    }
    if (starts(line, "COLS64")) { cols("COLS64", OD_LOGO_64, OD_LOGO_64_W, OD_LOGO_64_H); continue; }
    if (starts(line, "COLS32")) { cols("COLS32", OD_LOGO_32, OD_LOGO_32_W, OD_LOGO_32_H); continue; }
    if (starts(line, "COLSWARN")) { cols("COLSWARN", OD_WARN_16, OD_WARN_W, OD_WARN_H); continue; }

    std::vector<uint8_t> b;
    for (size_t i = 0; i + 1 < line.size(); i += 2) b.push_back((uint8_t)std::stoi(line.substr(i, 2), nullptr, 16));
    static Cfg c;
    const char *why = parseDesc(b.data(), (uint16_t)b.size(), c);
    if (why) {
      printf("ERR %s\n", why);
      continue;
    }
    printf("OK name=%s role=%u keys=%u grid=%ux%u matrix=%u diode=%u nGrid=%u nX=%u enc=%u sl=%u pages=%u ind=%u scr=%u:%u:%ux%u buz=%u i2c=%u/%u/%u tft=%ux%u/%u ledlow=%u ledfill=%u stripfill=%u buzf=%u\n",
           c.name, c.role, c.nKeys, c.gridRows, c.gridCols, c.matrix, c.diode, c.nGrid, c.nX, c.nEnc, c.nSl, c.pages,
           c.indicator, c.scrKind, c.scrAddr, c.scrCols, c.scrRows, c.buzPin, c.scrBus, c.scrSda, c.scrScl, c.tftW, c.tftH, c.tftRot,
           c.ledLow, c.ledFill, c.stripFill, c.buzFlags);
  }
}
