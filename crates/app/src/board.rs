//! Original board diagrams for the Devices page: where each pin sits on the Pro Micro and the Pico, so
//! pins can be picked by clicking the board instead of typing names.
//!
//! The pin positions and functions are facts taken from the boards' public pinouts; the drawing itself
//! is made by OpenDesk (see `BoardView` in ui/main.slint) and has the same license as the rest of the project.

use opendesk_device::descriptor::{Indicator, Keys, Screen, NONE};
use opendesk_device::{Chip, Descriptor};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardPin {
    /// Text printed next to the pin.
    pub label: String,
    /// What else the pin can do (shown small).
    pub alt: String,
    /// OpenDesk pin number, or -1 for power and other pins that cannot be used.
    pub pin: i32,
    pub left: bool,
    pub row: usize,
}

pub struct Board {
    pub title: &'static str,
    pub pins: Vec<BoardPin>,
    pub rows: usize,
}

/// How a pin is used by the setup being edited (colours in the diagram).
pub const ROLE_KEY: i32 = 1;
pub const ROLE_ENCODER: i32 = 2;
pub const ROLE_SLIDER: i32 = 3;
pub const ROLE_PAGE: i32 = 4;
pub const ROLE_SCREEN: i32 = 5;
pub const ROLE_BUZZER: i32 = 6;

fn pin(label: &str, alt: &str, pin: i32, left: bool, row: usize) -> BoardPin {
    BoardPin { label: label.to_string(), alt: alt.to_string(), pin, left, row }
}

fn pico_alt(n: u8) -> String {
    let bus = (n / 2) % 2;
    let mut s = format!("I2C{bus} {}", if n % 2 == 0 { "SDA" } else { "SCL" });
    if (26..=28).contains(&n) {
        s.push_str(&format!(", ADC{}", n - 26));
    }
    s
}

pub fn board(chip: Chip) -> Board {
    match chip {
        Chip::ProMicro => {
            // USB at the top. Left column top to bottom, then the right column.
            let left: [(&str, &str, i32); 12] = [
                ("TX0", "D1, UART TX", 1),
                ("RX1", "D0, UART RX", 0),
                ("GND", "", -1),
                ("GND", "", -1),
                ("2", "SDA", 2),
                ("3", "SCL, PWM", 3),
                ("4", "A6", 4),
                ("5", "PWM", 5),
                ("6", "A7, PWM", 6),
                ("7", "", 7),
                ("8", "A8", 8),
                ("9", "A9, PWM", 9),
            ];
            let right: [(&str, &str, i32); 12] = [
                ("RAW", "", -1),
                ("GND", "", -1),
                ("RST", "", -1),
                ("VCC", "", -1),
                ("A3", "D21", 21),
                ("A2", "D20", 20),
                ("A1", "D19", 19),
                ("A0", "D18", 18),
                ("15", "SCK", 15),
                ("14", "MISO", 14),
                ("16", "MOSI", 16),
                ("10", "A10, PWM", 10),
            ];
            let mut pins = Vec::new();
            for (i, (l, a, p)) in left.iter().enumerate() {
                pins.push(pin(l, a, *p, true, i));
            }
            for (i, (l, a, p)) in right.iter().enumerate() {
                pins.push(pin(l, a, *p, false, i));
            }
            Board { title: "Pro Micro", pins, rows: 12 }
        }
        Chip::Pico => {
            let left: [&str; 20] = [
                "GP0", "GP1", "GND", "GP2", "GP3", "GP4", "GP5", "GND", "GP6", "GP7", "GP8", "GP9", "GND", "GP10", "GP11", "GP12", "GP13",
                "GND", "GP14", "GP15",
            ];
            let right: [&str; 20] = [
                "VBUS", "VSYS", "GND", "3V3_EN", "3V3", "ADC_VREF", "GP28", "AGND", "GP27", "GP26", "RUN", "GP22", "GND", "GP21", "GP20",
                "GP19", "GP18", "GND", "GP17", "GP16",
            ];
            let mut pins = Vec::new();
            for (side_left, list) in [(true, left), (false, right)] {
                for (i, l) in list.iter().enumerate() {
                    let n = l.strip_prefix("GP").and_then(|x| x.parse::<u8>().ok());
                    match n {
                        Some(n) => pins.push(pin(l, &pico_alt(n), n as i32, side_left, i)),
                        None => pins.push(pin(l, "", -1, side_left, i)),
                    }
                }
            }
            Board { title: "Raspberry Pi Pico", pins, rows: 20 }
        }
    }
}

/// Which pins the setup uses and for what.
pub fn roles(d: &Descriptor, chip: Chip) -> HashMap<u8, i32> {
    let mut m = HashMap::new();
    let mut put = |pin: u8, role: i32| {
        if pin != NONE {
            m.insert(pin, role);
        }
    };
    match &d.keys {
        Keys::Direct(p) => p.iter().for_each(|&x| put(x, ROLE_KEY)),
        Keys::Matrix { rows, cols, .. } => rows.iter().chain(cols.iter()).for_each(|&x| put(x, ROLE_KEY)),
    }
    for e in &d.encoders {
        put(e.a, ROLE_ENCODER);
        put(e.b, ROLE_ENCODER);
        put(e.button, ROLE_ENCODER);
    }
    d.sliders.iter().for_each(|s| put(s.pin, ROLE_SLIDER));
    match &d.indicator {
        Indicator::Leds { pins, .. } => pins.iter().for_each(|&x| put(x, ROLE_PAGE)),
        Indicator::Strip { pin, .. } => put(*pin, ROLE_PAGE),
        _ => {}
    }
    match &d.screen {
        Some(Screen::Oled { sda, scl, .. }) | Some(Screen::CharI2c { sda, scl, .. }) => {
            let (a, b) = if chip == Chip::ProMicro {
                chip.fixed_i2c().unwrap_or((*sda, *scl))
            } else if *sda == NONE && *scl == NONE {
                chip.default_i2c()
            } else {
                (*sda, *scl)
            };
            put(a, ROLE_SCREEN);
            put(b, ROLE_SCREEN);
        }
        Some(Screen::CharParallel { rs, en, data, .. }) => {
            put(*rs, ROLE_SCREEN);
            put(*en, ROLE_SCREEN);
            data.iter().for_each(|&x| put(x, ROLE_SCREEN));
        }
        Some(Screen::Tft { cs, dc, rst, backlight, .. }) => {
            chip.spi_pins().into_iter().for_each(|x| put(x, ROLE_SCREEN));
            put(*cs, ROLE_SCREEN);
            put(*dc, ROLE_SCREEN);
            put(*rst, ROLE_SCREEN);
            put(*backlight, ROLE_SCREEN);
        }
        _ => {}
    }
    if let Some(b) = &d.buzzer {
        put(b.pin, ROLE_BUZZER);
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_usable_pin_is_on_the_board_exactly_once() {
        for chip in [Chip::ProMicro, Chip::Pico] {
            let b = board(chip);
            let mut on_board: Vec<u8> = b.pins.iter().filter(|p| p.pin >= 0).map(|p| p.pin as u8).collect();
            on_board.sort();
            let mut usable = chip.pins();
            usable.sort();
            assert_eq!(on_board, usable, "{chip:?}");
        }
    }

    #[test]
    fn layouts_are_complete_and_ordered() {
        let pm = board(Chip::ProMicro);
        assert_eq!((pm.pins.len(), pm.rows), (24, 12));
        let pico = board(Chip::Pico);
        assert_eq!((pico.pins.len(), pico.rows), (40, 20));
        // No two pins share a spot.
        for b in [&pm, &pico] {
            let mut spots: Vec<(bool, usize)> = b.pins.iter().map(|p| (p.left, p.row)).collect();
            spots.sort();
            spots.dedup();
            assert_eq!(spots.len(), b.pins.len());
        }
    }

    #[test]
    fn labels_match_the_chip_pin_names() {
        for chip in [Chip::ProMicro, Chip::Pico] {
            for p in board(chip).pins.iter().filter(|p| p.pin >= 0) {
                if chip == Chip::Pico {
                    assert_eq!(p.label, chip.pin_name(p.pin as u8));
                }
            }
        }
        let pico = board(Chip::Pico);
        let gp4 = pico.pins.iter().find(|p| p.pin == 4).unwrap();
        assert_eq!(gp4.alt, "I2C0 SDA");
        let gp27 = pico.pins.iter().find(|p| p.pin == 27).unwrap();
        assert!(gp27.alt.contains("ADC1"));
    }

    #[test]
    fn roles_cover_every_kind_of_use() {
        let mut d = Descriptor::factory_promicro();
        d.encoders = vec![opendesk_device::descriptor::Encoder { a: 11, b: 12, button: 13, reverse: false, half_steps: false }];
        d.buzzer = Some(opendesk_device::descriptor::Buzzer { pin: 21, beep_on_page: false, sounds: false });
        let r = roles(&d, Chip::Pico);
        assert_eq!(r[&2], ROLE_KEY);
        assert_eq!(r[&11], ROLE_ENCODER);
        assert_eq!(r[&21], ROLE_BUZZER);
        assert!(!r.contains_key(&NONE));
    }
}
