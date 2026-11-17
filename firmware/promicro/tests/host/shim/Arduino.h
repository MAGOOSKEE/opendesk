// Host shim so firmware/promicro/config.h can be compiled and tested on a PC (see run_host_tests.py).
#pragma once
#include <stdint.h>
#include <string.h>
#include <stdio.h>
#define PROGMEM
#define PSTR(s) (s)
#define strcpy_P strcpy
#define memcpy_P memcpy
#define strlen_P strlen
#define pgm_read_byte(p) (*(const uint8_t *)(p))
#define E2END 1023
