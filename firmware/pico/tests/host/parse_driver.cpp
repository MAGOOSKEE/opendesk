// Reads one descriptor per line (hex) on stdin and prints how config.h's parseDesc judges it.
#include "../../config.h"
#include <iostream>
#include <string>
#include <vector>

int main() {
  std::string line;
  while (std::getline(std::cin, line)) {
    std::vector<uint8_t> b;
    for (size_t i = 0; i + 1 < line.size(); i += 2) b.push_back((uint8_t)std::stoi(line.substr(i, 2), nullptr, 16));
    static Cfg c;
    const char *why = parseDesc(b.data(), (uint16_t)b.size(), c);
    if (why) {
      printf("ERR %s\n", why);
      continue;
    }
    printf("OK name=%s role=%u keys=%u grid=%ux%u matrix=%u diode=%u nGrid=%u nX=%u enc=%u sl=%u pages=%u ind=%u scr=%u:%u:%ux%u buz=%u i2c=%u/%u/%u tft=%ux%u/%u\n",
           c.name, c.role, c.nKeys, c.gridRows, c.gridCols, c.matrix, c.diode, c.nGrid, c.nX, c.nEnc, c.nSl, c.pages,
           c.indicator, c.scrKind, c.scrAddr, c.scrCols, c.scrRows, c.buzPin, c.scrBus, c.scrSda, c.scrScl, c.tftW, c.tftH, c.tftRot);
  }
}
