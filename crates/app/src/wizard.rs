//! The setup wizard's model: a form of text fields and choices that converts to and from a device
//! descriptor, so a custom deck can be described in the app and written to the board.

use opendesk_device::descriptor::{Buzzer, Encoder, Indicator, Keys, Screen, Slider, NONE, ROLE_DECK};
use opendesk_device::{Chip, Descriptor};

/// Which part of the form a field belongs to (also the order they are shown in).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Device,
    Keys,
    Encoders,
    Sliders,
    Pages,
    Screen,
    Buzzer,
}

pub const SECTIONS: [Section; 7] =
    [Section::Device, Section::Keys, Section::Encoders, Section::Sliders, Section::Pages, Section::Screen, Section::Buzzer];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Id {
    Name,
    Rows,
    Cols,
    KeyPins,
    MatrixRows,
    MatrixCols,
    Enc(usize),
    Sliders,
    LedPins,
    StripPin,
    StripCount,
    Scr(usize),
    BuzzerPin,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub id: Id,
    pub label: String,
    pub value: String,
    pub hint: &'static str,
}

/// Screen kinds offered by the wizard, in dropdown order after "None".
pub const SCREEN_KINDS: [(u8, &str); 8] = [
    (1, "OLED SSD1306 128x64 (I2C)"),
    (2, "OLED SSD1306 128x32 (I2C)"),
    (3, "OLED SH1106 128x64 (I2C)"),
    (4, "LCD HD44780 with I2C backpack"),
    (5, "LCD HD44780 parallel"),
    (6, "TFT ST7789 (SPI)"),
    (7, "TFT ILI9341 (SPI)"),
    (8, "TFT ST7735 (SPI)"),
];

#[derive(Clone, Debug)]
pub struct Form {
    pub chip: Chip,
    pub name: String,
    pub role: u8,
    pub matrix: bool,
    pub rows: String,
    pub cols: String,
    pub key_pins: String,
    pub matrix_rows: String,
    pub matrix_cols: String,
    pub diode: u8,
    pub enc: [String; 4],
    pub enc_reverse: bool,
    pub enc_half: bool,
    pub sliders: String,
    pub slider_invert: bool,
    pub pages: u8,
    pub indicator: u8,
    pub led_pins: String,
    pub led_low: bool,
    pub strip_pin: String,
    pub strip_count: String,
    pub screen: Option<u8>,
    pub scr: [String; 8],
    pub buzzer_pin: String,
    pub buzzer_beep: bool,
}

// ---- pins ----

pub fn parse_pin(chip: Chip, s: &str) -> Result<u8, String> {
    let t = s.trim().to_uppercase();
    if t.is_empty() || t == "-" || t == "NONE" {
        return Ok(NONE);
    }
    let bad = || format!("'{}' is not a pin name (examples: {}).", s.trim(), if chip == Chip::Pico { "GP4, 4" } else { "A0, 9" });
    match chip {
        Chip::ProMicro => {
            if let Some(n) = t.strip_prefix('A') {
                let n: u8 = n.parse().map_err(|_| bad())?;
                return if n <= 3 { Ok(18 + n) } else { Err(format!("A{n} is not available on a Pro Micro (A0 to A3).")) };
            }
            t.parse().map_err(|_| bad())
        }
        Chip::Pico => t.strip_prefix("GP").unwrap_or(&t).parse().map_err(|_| bad()),
    }
}

pub fn pin_text(chip: Chip, pin: u8) -> String {
    if pin == NONE {
        String::new()
    } else {
        chip.pin_name(pin)
    }
}

fn parse_pins(chip: Chip, s: &str) -> Result<Vec<u8>, String> {
    s.split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .map(|p| parse_pin(chip, p))
        .collect()
}

fn pins_text(chip: Chip, pins: &[u8]) -> String {
    pins.iter().map(|&p| pin_text(chip, p)).collect::<Vec<_>>().join(", ")
}

fn num(s: &str, what: &str) -> Result<u32, String> {
    s.trim().parse().map_err(|_| format!("{what} must be a number."))
}

/// I2C addresses are always written in hex: `3C`, `27` and `0x3C` all mean what the datasheet means.
fn hex_or_dec(s: &str, what: &str) -> Result<u8, String> {
    let t = s.trim();
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    u8::from_str_radix(t, 16).map_err(|_| format!("{what} must be a hex address like 3C."))
}

impl Form {
    pub fn from_descriptor(d: &Descriptor, chip: Chip) -> Form {
        let mut f = Form {
            chip,
            name: d.name.clone(),
            role: d.role,
            matrix: false,
            rows: d.grid.0.to_string(),
            cols: d.grid.1.to_string(),
            key_pins: String::new(),
            matrix_rows: String::new(),
            matrix_cols: String::new(),
            diode: 1,
            enc: Default::default(),
            enc_reverse: d.encoders.first().is_some_and(|e| e.reverse),
            enc_half: d.encoders.first().is_some_and(|e| e.half_steps),
            sliders: pins_text(chip, &d.sliders.iter().map(|s| s.pin).collect::<Vec<_>>()),
            slider_invert: d.sliders.first().is_some_and(|s| s.invert),
            pages: d.pages,
            indicator: 0,
            led_pins: String::new(),
            led_low: false,
            strip_pin: String::new(),
            strip_count: "8".into(),
            screen: None,
            scr: Default::default(),
            buzzer_pin: d.buzzer.map_or(String::new(), |b| pin_text(chip, b.pin)),
            buzzer_beep: d.buzzer.is_some_and(|b| b.beep_on_page),
        };
        match &d.keys {
            Keys::Direct(p) => f.key_pins = pins_text(chip, p),
            Keys::Matrix { diode, rows, cols } => {
                f.matrix = true;
                f.diode = *diode;
                f.matrix_rows = pins_text(chip, rows);
                f.matrix_cols = pins_text(chip, cols);
            }
        }
        for (i, e) in d.encoders.iter().take(4).enumerate() {
            f.enc[i] = if e.button == NONE {
                format!("{}, {}", pin_text(chip, e.a), pin_text(chip, e.b))
            } else {
                format!("{}, {}, {}", pin_text(chip, e.a), pin_text(chip, e.b), pin_text(chip, e.button))
            };
        }
        match &d.indicator {
            Indicator::None => {}
            Indicator::Leds { pins, active_low } => {
                f.indicator = 1;
                f.led_pins = pins_text(chip, pins);
                f.led_low = *active_low;
            }
            Indicator::Strip { pin, count } => {
                f.indicator = 2;
                f.strip_pin = pin_text(chip, *pin);
                f.strip_count = count.to_string();
            }
            Indicator::Screen => f.indicator = 3,
        }
        if let Some(s) = &d.screen {
            f.set_screen(Some(s.kind()));
            f.scr = screen_values(chip, s);
        }
        f
    }

    /// Chooses a screen kind and fills in sensible defaults for its parameters.
    pub fn set_screen(&mut self, kind: Option<u8>) {
        self.screen = kind;
        let c = self.chip;
        let (sda, scl) = c.default_i2c();
        let p = |n: u8| pin_text(c, n);
        let pico = c == Chip::Pico;
        let v: Vec<String> = match kind {
            Some(1..=3) => vec!["3C".into(), p(sda), p(scl)],
            Some(4) => vec!["27".into(), "16".into(), "2".into(), p(sda), p(scl)],
            Some(5) => vec!["16".into(), "2".into(), String::new(), String::new(), String::new(), String::new(), String::new(), String::new()],
            Some(6) => vec!["240".into(), "240".into(), if pico { p(17) } else { String::new() }, if pico { p(16) } else { String::new() }, if pico { p(20) } else { String::new() }, if pico { p(21) } else { String::new() }, "0".into()],
            Some(7) => vec!["240".into(), "320".into(), if pico { p(17) } else { String::new() }, if pico { p(16) } else { String::new() }, if pico { p(20) } else { String::new() }, if pico { p(21) } else { String::new() }, "0".into()],
            Some(8) => vec!["128".into(), "160".into(), if pico { p(17) } else { String::new() }, if pico { p(16) } else { String::new() }, if pico { p(20) } else { String::new() }, if pico { p(21) } else { String::new() }, "0".into()],
            _ => vec![],
        };
        self.scr = Default::default();
        for (i, x) in v.into_iter().enumerate() {
            self.scr[i] = x;
        }
    }

    pub fn to_descriptor(&self) -> Result<Descriptor, String> {
        let c = self.chip;
        let keys;
        let grid;
        if self.matrix {
            let rows = parse_pins(c, &self.matrix_rows)?;
            let cols = parse_pins(c, &self.matrix_cols)?;
            grid = (rows.len() as u8, cols.len() as u8);
            keys = Keys::Matrix { diode: self.diode, rows, cols };
        } else {
            let pins = parse_pins(c, &self.key_pins)?;
            let n = pins.len();
            let (r, cc) = match (self.rows.trim().is_empty(), self.cols.trim().is_empty()) {
                (true, true) => (n.div_ceil(5).max(1), n.min(5).max(1)),
                _ => (num(&self.rows, "Rows")? as usize, num(&self.cols, "Columns")? as usize),
            };
            grid = (r.min(255) as u8, cc.min(255) as u8);
            keys = Keys::Direct(pins);
        }
        let mut encoders = Vec::new();
        for (i, e) in self.enc.iter().enumerate() {
            let pins = parse_pins(c, e)?;
            match pins.len() {
                0 => {}
                2 | 3 => encoders.push(Encoder {
                    a: pins[0],
                    b: pins[1],
                    button: pins.get(2).copied().unwrap_or(NONE),
                    reverse: self.enc_reverse,
                    half_steps: self.enc_half,
                }),
                _ => return Err(format!("Encoder {} needs pins A, B and optionally the button.", i + 1)),
            }
        }
        let sliders = parse_pins(c, &self.sliders)?.into_iter().map(|pin| Slider { pin, invert: self.slider_invert }).collect();
        let indicator = match self.indicator {
            1 => Indicator::Leds { pins: parse_pins(c, &self.led_pins)?, active_low: self.led_low },
            2 => Indicator::Strip { pin: parse_pin(c, &self.strip_pin)?, count: num(&self.strip_count, "The pixel count")?.min(255) as u8 },
            3 => Indicator::Screen,
            _ => Indicator::None,
        };
        let screen = match self.screen {
            None => None,
            Some(k) => Some(self.build_screen(k)?),
        };
        let buzzer = if self.buzzer_pin.trim().is_empty() {
            None
        } else {
            Some(Buzzer { pin: parse_pin(c, &self.buzzer_pin)?, beep_on_page: self.buzzer_beep })
        };
        Ok(Descriptor {
            name: self.name.trim().to_string(),
            role: if self.role == 0 { ROLE_DECK } else { self.role },
            grid,
            keys,
            encoders,
            sliders,
            pages: self.pages.max(1),
            indicator,
            screen,
            buzzer,
        })
    }

    fn build_screen(&self, kind: u8) -> Result<Screen, String> {
        let c = self.chip;
        let s = &self.scr;
        let pin = |i: usize| parse_pin(c, &s[i]);
        Ok(match kind {
            1..=3 => Screen::Oled { kind, addr: hex_or_dec(&s[0], "The address")?, sda: pin(1)?, scl: pin(2)? },
            4 => Screen::CharI2c {
                addr: hex_or_dec(&s[0], "The address")?,
                cols: num(&s[1], "Columns")? as u8,
                rows: num(&s[2], "Rows")? as u8,
                sda: pin(3)?,
                scl: pin(4)?,
            },
            5 => Screen::CharParallel {
                cols: num(&s[0], "Columns")? as u8,
                rows: num(&s[1], "Rows")? as u8,
                rs: pin(2)?,
                en: pin(3)?,
                data: [pin(4)?, pin(5)?, pin(6)?, pin(7)?],
            },
            6..=8 => Screen::Tft {
                kind,
                width: num(&s[0], "Width")? as u16,
                height: num(&s[1], "Height")? as u16,
                cs: pin(2)?,
                dc: pin(3)?,
                rst: pin(4)?,
                backlight: pin(5)?,
                rotation: num(&s[6], "Rotation")?.min(3) as u8,
            },
            _ => return Err("Unknown screen type.".into()),
        })
    }

    // ---- fields shown in the window ----

    pub fn fields(&self, section: Section) -> Vec<Field> {
        let f = |id, label: &str, value: &str, hint| Field { id, label: label.to_string(), value: value.to_string(), hint };
        match section {
            Section::Device => vec![f(Id::Name, "Name", &self.name, "Up to 20 characters")],
            Section::Keys => {
                if self.matrix {
                    vec![
                        f(Id::MatrixRows, "Row pins", &self.matrix_rows, "In order, for example 4, 5, 6"),
                        f(Id::MatrixCols, "Column pins", &self.matrix_cols, "In order, for example 7, 8, 9, 10"),
                    ]
                } else {
                    vec![
                        f(Id::KeyPins, "Key pins, in key order", &self.key_pins, "Each key goes from its pin to GND"),
                        f(Id::Rows, "Rows", &self.rows, "Blank: picked for you"),
                        f(Id::Cols, "Columns", &self.cols, "Blank: picked for you"),
                    ]
                }
            }
            Section::Encoders => (0..4)
                .map(|i| f(Id::Enc(i), &format!("Encoder {}", i + 1), &self.enc[i], "A, B and button pins; leave empty if unused"))
                .collect(),
            Section::Sliders => vec![f(Id::Sliders, "Slider pins", &self.sliders, "Analog pins, for example A0, A1")],
            Section::Pages => match self.indicator {
                1 => vec![f(Id::LedPins, "LED pins, one per page", &self.led_pins, "For example 18, 19, 20")],
                2 => vec![
                    f(Id::StripPin, "LED strip data pin", &self.strip_pin, ""),
                    f(Id::StripCount, "Pixels", &self.strip_count, "At least one per page"),
                ],
                _ => vec![],
            },
            Section::Screen => {
                let labels: &[&str] = match self.screen {
                    Some(1..=3) => &["I2C address", "SDA pin", "SCL pin"],
                    Some(4) => &["I2C address", "Columns", "Rows", "SDA pin", "SCL pin"],
                    Some(5) => &["Columns", "Rows", "RS pin", "EN pin", "D4 pin", "D5 pin", "D6 pin", "D7 pin"],
                    Some(6..=8) => &["Width", "Height", "CS pin", "DC pin", "Reset pin", "Backlight pin", "Rotation (0 to 3)"],
                    _ => &[],
                };
                labels.iter().enumerate().map(|(i, l)| f(Id::Scr(i), l, &self.scr[i], "")).collect()
            }
            Section::Buzzer => vec![f(Id::BuzzerPin, "Buzzer pin", &self.buzzer_pin, "Leave empty if there is none")],
        }
    }

    pub fn set(&mut self, id: Id, v: &str) {
        let v = v.to_string();
        match id {
            Id::Name => self.name = v,
            Id::Rows => self.rows = v,
            Id::Cols => self.cols = v,
            Id::KeyPins => self.key_pins = v,
            Id::MatrixRows => self.matrix_rows = v,
            Id::MatrixCols => self.matrix_cols = v,
            Id::Enc(i) => self.enc[i.min(3)] = v,
            Id::Sliders => self.sliders = v,
            Id::LedPins => self.led_pins = v,
            Id::StripPin => self.strip_pin = v,
            Id::StripCount => self.strip_count = v,
            Id::Scr(i) => self.scr[i.min(7)] = v,
            Id::BuzzerPin => self.buzzer_pin = v,
        }
    }
}

fn screen_values(chip: Chip, s: &Screen) -> [String; 8] {
    let p = |n: u8| pin_text(chip, n);
    let mut out: [String; 8] = Default::default();
    let v: Vec<String> = match s {
        Screen::Oled { addr, sda, scl, .. } => vec![format!("{addr:02X}"), p(*sda), p(*scl)],
        Screen::CharI2c { addr, cols, rows, sda, scl } => vec![format!("{addr:02X}"), cols.to_string(), rows.to_string(), p(*sda), p(*scl)],
        Screen::CharParallel { cols, rows, rs, en, data } => {
            vec![cols.to_string(), rows.to_string(), p(*rs), p(*en), p(data[0]), p(data[1]), p(data[2]), p(data[3])]
        }
        Screen::Tft { width, height, cs, dc, rst, backlight, rotation, .. } => {
            vec![width.to_string(), height.to_string(), p(*cs), p(*dc), p(*rst), p(*backlight), rotation.to_string()]
        }
        Screen::Other { .. } => vec![],
    };
    for (i, x) in v.into_iter().enumerate().take(8) {
        out[i] = x;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rich(chip: Chip) -> Descriptor {
        let a = |n: u8| if chip == Chip::ProMicro && n >= 100 { n - 82 } else { n };
        Descriptor {
            name: "Studio".into(),
            role: 3,
            grid: (2, 3),
            keys: Keys::Matrix { diode: 2, rows: vec![4, 5], cols: vec![6, 7, 8] },
            encoders: vec![
                Encoder { a: 9, b: 10, button: 14, reverse: true, half_steps: false },
                Encoder { a: 15, b: 16, button: NONE, reverse: true, half_steps: false },
            ],
            sliders: vec![Slider { pin: a(100), invert: true }],
            pages: 3,
            indicator: Indicator::Leds { pins: vec![0, 1, 21], active_low: true },
            screen: None,
            buzzer: Some(Buzzer { pin: 11, beep_on_page: true }),
        }
    }

    #[test]
    fn descriptor_round_trips_through_the_form() {
        for chip in [Chip::ProMicro, Chip::Pico] {
            let mut d = rich(chip);
            if chip == Chip::Pico {
                d.sliders = vec![Slider { pin: 26, invert: true }];
            }
            let back = Form::from_descriptor(&d, chip).to_descriptor().unwrap();
            assert_eq!(back, d, "{chip:?}");
        }
    }

    #[test]
    fn screens_round_trip() {
        let screens = [
            Screen::Oled { kind: 1, addr: 0x3C, sda: 2, scl: 3 },
            Screen::CharI2c { addr: 0x27, cols: 16, rows: 2, sda: 2, scl: 3 },
            Screen::CharParallel { cols: 20, rows: 4, rs: 4, en: 5, data: [6, 7, 8, 9] },
        ];
        for s in screens {
            let mut d = rich(Chip::ProMicro);
            d.screen = Some(s.clone());
            let back = Form::from_descriptor(&d, Chip::ProMicro).to_descriptor().unwrap();
            assert_eq!(back.screen, Some(s));
        }
        let tft = Screen::Tft { kind: 6, width: 240, height: 240, cs: 17, dc: 16, rst: 20, backlight: 21, rotation: 1 };
        let mut d = rich(Chip::Pico);
        d.sliders = vec![];
        d.screen = Some(tft.clone());
        assert_eq!(Form::from_descriptor(&d, Chip::Pico).to_descriptor().unwrap().screen, Some(tft));
    }

    #[test]
    fn pin_names() {
        assert_eq!(parse_pin(Chip::ProMicro, "a0"), Ok(18));
        assert_eq!(parse_pin(Chip::ProMicro, " A3 "), Ok(21));
        assert!(parse_pin(Chip::ProMicro, "A4").is_err());
        assert_eq!(parse_pin(Chip::ProMicro, "10"), Ok(10));
        assert_eq!(parse_pin(Chip::Pico, "GP22"), Ok(22));
        assert_eq!(parse_pin(Chip::Pico, "7"), Ok(7));
        assert_eq!(parse_pin(Chip::Pico, ""), Ok(NONE));
        assert!(parse_pin(Chip::Pico, "banana").is_err());
        assert_eq!(pin_text(Chip::ProMicro, 19), "A1");
        assert_eq!(pin_text(Chip::Pico, 4), "GP4");
    }

    #[test]
    fn typing_a_deck_from_scratch() {
        let mut f = Form::from_descriptor(&Descriptor::factory_promicro(), Chip::ProMicro);
        f.set(Id::Name, "My deck");
        f.set(Id::KeyPins, "2, 3, 4, 5, 6, 7");
        f.set(Id::Rows, "2");
        f.set(Id::Cols, "3");
        f.set(Id::Enc(0), "8, 9, 10");
        f.set(Id::Sliders, "A0, A1");
        let d = f.to_descriptor().unwrap();
        assert_eq!(d.name, "My deck");
        assert_eq!(d.grid, (2, 3));
        assert_eq!(d.key_count(), 7);
        assert_eq!(d.sliders.len(), 2);
        assert!(d.check(Chip::ProMicro, Some(34)).is_empty());
    }

    #[test]
    fn blank_grid_is_picked_automatically() {
        let mut f = Form::from_descriptor(&Descriptor::factory_promicro(), Chip::ProMicro);
        f.set(Id::KeyPins, "2,3,4,5,6,7,8");
        f.set(Id::Rows, "");
        f.set(Id::Cols, "");
        assert_eq!(f.to_descriptor().unwrap().grid, (2, 5));
    }

    #[test]
    fn bad_input_gives_a_readable_error() {
        let mut f = Form::from_descriptor(&Descriptor::factory_promicro(), Chip::ProMicro);
        f.set(Id::KeyPins, "2, x");
        assert!(f.to_descriptor().unwrap_err().contains("not a pin name"));
        f.set(Id::KeyPins, "2, 3");
        f.set(Id::Rows, "two");
        assert!(f.to_descriptor().unwrap_err().contains("Rows"));
        f.set(Id::Rows, "1");
        f.set(Id::Cols, "2");
        f.set(Id::Enc(1), "5");
        assert!(f.to_descriptor().unwrap_err().contains("Encoder 2"));
    }

    #[test]
    fn choosing_a_screen_fills_defaults() {
        let mut f = Form::from_descriptor(&Descriptor::factory_promicro(), Chip::Pico);
        f.set_screen(Some(1));
        let fields = f.fields(Section::Screen);
        assert_eq!(fields.len(), 3);
        assert_eq!(fields[0].value, "3C");
        assert_eq!(fields[1].value, "GP4");
        assert_eq!(fields[2].value, "GP5");
        f.set_screen(Some(5));
        assert_eq!(f.fields(Section::Screen).len(), 8);
        f.set_screen(None);
        assert!(f.fields(Section::Screen).is_empty());
    }

    #[test]
    fn address_formats() {
        assert_eq!(hex_or_dec("3C", "a"), Ok(0x3C));
        assert_eq!(hex_or_dec("0x3d", "a"), Ok(0x3D));
        assert_eq!(hex_or_dec("27", "a"), Ok(0x27)); // always hex, like the datasheets
        assert!(hex_or_dec("zz", "a").is_err());
    }
}
