// Reads one descriptor per line (hex) on stdin and prints how config.h's parseDesc judges it.
// With the argument "sounds" it prints the UI sound table instead (id, then hz:ms:quiet per note).
#include <iostream>
#include <string>
#include <vector>
#include "../../config.h"

int main(int argc, char **argv) {
  if (argc > 1 && std::string(argv[1]) == "sounds") {
    for (int id = 1; id <= SOUND_MAX; id++) {
      printf("%d", id);
      for (int k = 0; k < SOUND_LEN[id - 1]; k++) {
        const Note &n = NOTES[SOUND_FIRST[id - 1] + k];
        printf(" %u:%u:%u", n.hz, n.ms, n.quiet);
      }
      printf("\n");
    }
    return 0;
  }
  std::string line;
  while (std::getline(std::cin, line)) {
    std::vector<uint8_t> b;
    for (size_t i = 0; i + 1 < line.size(); i += 2) b.push_back((uint8_t)std::stoi(line.substr(i, 2), nullptr, 16));
    static Cfg c;
    const char *why = parseDesc(b.data(), (uint8_t)b.size(), c);
    if (why) {
      printf("ERR %s\n", why);
      continue;
    }
    printf("OK name=%s role=%u keys=%u grid=%ux%u matrix=%u diode=%u nGrid=%u nX=%u enc=%u sl=%u pages=%u ind=%u scr=%u:%u:%ux%u buz=%u fill=%u buzf=%u strip=%u nscr=%u scr1=%u:%u:%ux%u\n",
           c.name, c.role, c.nKeys, c.gridRows, c.gridCols, c.grp[0].matrix, c.grp[0].diode, c.nGrid, c.nX, c.nEnc, c.nSl, c.pages,
           c.indicator, c.scr[0].kind, c.scr[0].addr, c.scr[0].cols, c.scr[0].rows, c.buzPin, c.fill, c.buzFlags,
           c.stripCount, c.nScr, c.scr[1].kind, c.scr[1].addr, c.scr[1].cols, c.scr[1].rows);
  }
}
