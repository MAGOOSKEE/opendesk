// WS2812 strip on a PIO state machine (the usual pico-sdk program: 800 kHz, 10 PIO cycles per bit). Runs on core 1.
// Shows pixel `lit` of `count` (or, with fill, pixels 0..lit), GRB order, in a dim teal scaled by `level`.
#pragma once
#include <Arduino.h>
#include "hardware/pio.h"
#include "hardware/clocks.h"

static PIO wsPio = NULL;
static int wsSm = -1;
static uint32_t wsLastUs = 0;

static const uint16_t WS_CODE[] = {
  0x6221,  // out x, 1      side 0 [2]
  0x1123,  // jmp !x, 3     side 1 [1]
  0x1400,  // jmp 0         side 1 [4]
  0xA442,  // nop           side 0 [4]
};

static bool wsBegin(uint8_t pin) {
  static pio_program_t prog;
  prog.instructions = WS_CODE;
  prog.length = 4;
  prog.origin = -1;
  uint offset = 0;
  uint sm = 0;
  if (!pio_claim_free_sm_and_add_program_for_gpio_range(&prog, &wsPio, &sm, &offset, pin, 1, true)) return false;
  wsSm = sm;
  pio_gpio_init(wsPio, pin);
  pio_sm_set_consecutive_pindirs(wsPio, sm, pin, 1, true);
  pio_sm_config c = pio_get_default_sm_config();
  sm_config_set_wrap(&c, offset, offset + 3);
  sm_config_set_sideset(&c, 1, false, false);
  sm_config_set_sideset_pins(&c, pin);
  sm_config_set_out_shift(&c, false, true, 24);
  sm_config_set_fifo_join(&c, PIO_FIFO_JOIN_TX);
  sm_config_set_clkdiv(&c, (float)clock_get_hz(clk_sys) / (800000.0f * 10.0f));
  pio_sm_init(wsPio, sm, offset, &c);
  pio_sm_set_enabled(wsPio, sm, true);
  return true;
}

// `fill`: light pixels 0..lit (a progress bar) instead of only pixel `lit`.
static void wsShow(uint8_t count, uint8_t lit, uint8_t level, uint8_t fill) {
  if (wsSm < 0) return;
  while ((uint32_t)(time_us_32() - wsLastUs) < 600) {}   // 280 us of low latches a frame; the FIFO may still be shifting out the last pixels
  uint8_t g = (uint16_t)0x40 * level / 255;
  uint8_t b = (uint16_t)0x30 * level / 255;
  for (uint8_t i = 0; i < count; i++) {
    bool on = fill ? (i <= lit) : (i == lit);
    pio_sm_put_blocking(wsPio, wsSm, ((uint32_t)(on ? g : 0) << 24) | ((uint32_t)(on ? b : 0) << 8));
  }
  wsLastUs = time_us_32();
}
