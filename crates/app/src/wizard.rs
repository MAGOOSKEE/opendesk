//! The setup wizard's model: a form of text fields and choices that converts to and from a device
//! descriptor, so a custom deck can be described in the app and written to the board.

use opendesk_device::descriptor::{Buzzer, Encoder, Indicator, Keys, Screen, Slider, NONE, ROLE_DECK, ROLE_DISPLAY};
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

/// Section numbers above this are button groups after the first: `GROUP_SECTION + group`.
pub const GROUP_SECTION: usize = 20;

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
    /// A pin list of a button group after the first: the group (1 and up), and 0 keys, 1 matrix rows, 2 columns.
    Group(usize, usize),
    /// A field of another screen: which one (0 is the second screen of the device) and the field.
    XScr(usize, usize),
    BuzzerPin,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub id: Id,
    pub label: String,
    pub value: String,
    pub hint: &'static str,
}

/// A screen the wizard offers by name: a kind plus, for character LCDs, the size it comes in.
pub struct ScreenChoice {
    pub label: &'static str,
    pub kind: u8,
    pub cols: u8,
    pub rows: u8,
}

/// The screens in the dropdown, after "No screen". The WH2004A is a standard HD44780 20x4 character LCD.
pub const SCREEN_CHOICES: [ScreenChoice; 10] = [
    ScreenChoice { label: "OLED SSD1306 128x64 (I2C)", kind: 1, cols: 0, rows: 0 },
    ScreenChoice { label: "OLED SSD1306 128x32 (I2C)", kind: 2, cols: 0, rows: 0 },
    ScreenChoice { label: "OLED SH1106 128x64 (I2C)", kind: 3, cols: 0, rows: 0 },
    ScreenChoice { label: "LCD 16x2 with I2C backpack", kind: 4, cols: 16, rows: 2 },
    ScreenChoice { label: "LCD 20x4 with I2C backpack", kind: 4, cols: 20, rows: 4 },
    ScreenChoice { label: "LCD 16x2, parallel", kind: 5, cols: 16, rows: 2 },
    ScreenChoice { label: "LCD 20x4 WH2004A, parallel", kind: 5, cols: 20, rows: 4 },
    ScreenChoice { label: "TFT ST7789 (SPI)", kind: 6, cols: 0, rows: 0 },
    ScreenChoice { label: "TFT ILI9341 (SPI)", kind: 7, cols: 0, rows: 0 },
    ScreenChoice { label: "TFT ST7735 (SPI)", kind: 8, cols: 0, rows: 0 },
];

/// Which choice the form's screen is: the same kind and, for a character LCD, the same size.
pub fn choice_index(f: &Form) -> Option<usize> {
    choice_index_of(f.screen, &f.scr)
}

/// The same for any screen of the form: its kind and its parameter fields.
pub fn choice_index_of(kind: Option<u8>, scr: &[String; 8]) -> Option<usize> {
    let kind = kind?;
    let (cols, rows): (u8, u8) = match kind {
        4 => (scr[1].trim().parse().unwrap_or(0), scr[2].trim().parse().unwrap_or(0)),
        5 => (scr[0].trim().parse().unwrap_or(0), scr[1].trim().parse().unwrap_or(0)),
        _ => (0, 0),
    };
    SCREEN_CHOICES
        .iter()
        .position(|c| c.kind == kind && c.cols == cols && c.rows == rows)
        .or_else(|| SCREEN_CHOICES.iter().position(|c| c.kind == kind))
}

/// One more screen of a device: its kind and parameter fields, like the first screen has in `Form`.
#[derive(Clone, Debug, Default)]
pub struct ScreenSlot {
    pub kind: Option<u8>,
    pub scr: [String; 8],
}

/// A button group after the first: the same fields the first group has in `Form`.
#[derive(Clone, Debug, Default)]
pub struct KeyGroup {
    pub matrix: bool,
    pub diode: u8,
    pub rows: String,
    pub cols: String,
    pub key_pins: String,
    pub matrix_rows: String,
    pub matrix_cols: String,
}

#[derive(Clone, Debug)]
pub struct Form {
    pub more: Vec<KeyGroup>,
    /// Places chosen for the keys; used when there is one for every key.
    pub layout: Vec<(u8, u8)>,
    /// The model the setup was made from; kept through edits.
    pub model: Option<opendesk_device::descriptor::ModelTag>,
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
    pub enc: [String; 8],
    pub enc_reverse: bool,
    pub enc_half: bool,
    pub sliders: String,
    pub slider_invert: bool,
    pub pages: u8,
    pub indicator: u8,
    pub led_pins: String,
    pub led_low: bool,
    /// Pages light every LED up to the current one (a progress bar) instead of only the current one.
    pub led_fill: bool,
    pub strip_pin: String,
    pub strip_count: String,
    pub screen: Option<u8>,
    pub scr: [String; 8],
    /// Screens after the first (v2.2).
    pub extra: Vec<ScreenSlot>,
    pub buzzer_pin: String,
    pub buzzer_beep: bool,
    /// The buzzer plays the UI sounds the app asks for (menus, confirm, back).
    pub buzzer_sounds: bool,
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
            more: Vec::new(),
            layout: d.layout.clone(),
            model: d.model,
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
            led_fill: false,
            strip_pin: String::new(),
            strip_count: "8".into(),
            screen: None,
            scr: Default::default(),
            extra: Vec::new(),
            buzzer_pin: d.buzzer.map_or(String::new(), |b| pin_text(chip, b.pin)),
            buzzer_beep: d.buzzer.is_some_and(|b| b.beep_on_page),
            buzzer_sounds: d.buzzer.is_some_and(|b| b.sounds),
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
        for g in &d.more_keys {
            f.more.push(match g {
                Keys::Direct(p) => KeyGroup { diode: 1, key_pins: pins_text(chip, p), rows: "1".into(), cols: p.len().to_string(), ..KeyGroup::default() },
                Keys::Matrix { diode, rows, cols } => KeyGroup { matrix: true, diode: *diode, matrix_rows: pins_text(chip, rows), matrix_cols: pins_text(chip, cols), ..KeyGroup::default() },
            });
        }
        if !d.layout.is_empty() || !d.more_keys.is_empty() {
            let places = d.positions();
            let mut from = 0;
            for (g, group) in d.groups().enumerate() {
                let n = group.len();
                let cols: std::collections::BTreeSet<u8> = places.iter().skip(from).take(n).map(|p| p.1).collect();
                let across = cols.len().max(1);
                let shape = (n.div_ceil(across).to_string(), across.to_string());
                match g.checked_sub(1) {
                    None if matches!(group, Keys::Direct(_)) => (f.rows, f.cols) = shape,
                    Some(k) if matches!(group, Keys::Direct(_)) => (f.more[k].rows, f.more[k].cols) = shape,
                    _ => {}
                }
                from += n;
            }
        }
        for (i, e) in d.encoders.iter().take(8).enumerate() {
            f.enc[i] = if e.button == NONE {
                format!("{}, {}", pin_text(chip, e.a), pin_text(chip, e.b))
            } else {
                format!("{}, {}, {}", pin_text(chip, e.a), pin_text(chip, e.b), pin_text(chip, e.button))
            };
        }
        match &d.indicator {
            Indicator::None => {}
            Indicator::Leds { pins, active_low, fill } => {
                f.indicator = 1;
                f.led_pins = pins_text(chip, pins);
                f.led_low = *active_low;
                f.led_fill = *fill;
            }
            Indicator::Strip { pin, count, fill } => {
                f.indicator = 2;
                f.strip_pin = pin_text(chip, *pin);
                f.strip_count = count.to_string();
                f.led_fill = *fill;
            }
            Indicator::Screen => f.indicator = 3,
        }
        if let Some(s) = &d.screen {
            f.set_screen(Some(s.kind()));
            f.scr = screen_values(chip, s);
        }
        for s in &d.more_screens {
            f.extra.push(ScreenSlot { kind: Some(s.kind()), scr: screen_values(chip, s) });
        }
        f
    }

    /// Adds a screen after the existing ones (an OLED to start with); false when the board cannot drive another.
    pub fn add_screen(&mut self) -> bool {
        if self.screen.is_none() || 1 + self.extra.len() >= self.chip.max_screens() {
            return false;
        }
        let mut slot = ScreenSlot::default();
        slot.kind = Some(1);
        slot.scr = default_scr(self.chip, Some(1));
        // The first free address, so two OLEDs on one bus do not start out clashing.
        slot.scr[0] = "3D".into();
        self.extra.push(slot);
        true
    }

    pub fn remove_screen(&mut self, k: usize) {
        if k < self.extra.len() {
            self.extra.remove(k);
        }
    }

    /// Chooses a named kind of screen for another screen of the device.
    pub fn set_extra_choice(&mut self, k: usize, c: Option<&ScreenChoice>) {
        let Some(slot) = self.extra.get_mut(k) else { return };
        match c {
            None => slot.kind = None,
            Some(c) => {
                slot.kind = Some(c.kind);
                slot.scr = default_scr(self.chip, Some(c.kind));
                match c.kind {
                    4 => {
                        slot.scr[1] = c.cols.to_string();
                        slot.scr[2] = c.rows.to_string();
                    }
                    5 => {
                        slot.scr[0] = c.cols.to_string();
                        slot.scr[1] = c.rows.to_string();
                    }
                    _ => {}
                }
            }
        }
    }

    /// The fields of another screen.
    pub fn extra_fields(&self, k: usize) -> Vec<Field> {
        let Some(slot) = self.extra.get(k) else { return vec![] };
        screen_labels(slot.kind).iter().enumerate().map(|(i, l)| Field { id: Id::XScr(k, i), label: l.to_string(), value: slot.scr[i].clone(), hint: "" }).collect()
    }

    /// The fields of the section with this number in the window: 0 to 6 are the `SECTIONS`, 7 and up the other screens.
    pub fn fields_at(&self, section: usize) -> Vec<Field> {
        if section > GROUP_SECTION {
            return self.group_fields(section - GROUP_SECTION);
        }
        match SECTIONS.get(section) {
            Some(s) => self.fields(*s),
            None => self.extra_fields(section.saturating_sub(SECTIONS.len())),
        }
    }

    /// The pin lists of button group `g` (1 and up).
    fn group_fields(&self, g: usize) -> Vec<Field> {
        let Some(group) = g.checked_sub(1).and_then(|k| self.more.get(k)) else { return vec![] };
        let f = |which, label: &str, value: &str| Field { id: Id::Group(g, which), label: label.to_string(), value: value.to_string(), hint: "" };
        if group.matrix {
            vec![f(1, "Row pins", &group.matrix_rows), f(2, "Column pins", &group.matrix_cols)]
        } else {
            vec![f(0, "Key pins", &group.key_pins)]
        }
    }

    /// Every box that takes pins, with the guided step it belongs to: (step, section, index, label, value).
    pub fn pin_targets(&self) -> Vec<(i32, usize, usize, String, String)> {
        let mut out = Vec::new();
        let mut add = |step: i32, section: usize, prefix: &str, fields: Vec<Field>| {
            for (i, f) in fields.into_iter().enumerate() {
                let takes_pins = matches!(f.id, Id::KeyPins | Id::MatrixRows | Id::MatrixCols | Id::Sliders | Id::LedPins | Id::Enc(_) | Id::Group(..) | Id::StripPin | Id::BuzzerPin)
                    || (matches!(f.id, Id::Scr(_) | Id::XScr(..)) && f.label.ends_with("pin"));
                if takes_pins {
                    out.push((step, section, i, format!("{prefix}{}", f.label.split(',').next().unwrap_or("")), f.value));
                }
            }
        };
        if self.role != ROLE_DISPLAY {
            let first = if self.more.is_empty() { "" } else { "Group 1: " };
            add(2, 1, first, self.fields(Section::Keys));
            for g in 1..=self.more.len() {
                add(2, GROUP_SECTION + g, &format!("Group {}: ", g + 1), self.group_fields(g));
            }
        }
        add(3, 2, "", self.fields(Section::Encoders).into_iter().take((self.encoder_count() + 1).min(8)).collect());
        add(4, 3, "", self.fields(Section::Sliders));
        add(0, 4, "", self.fields(Section::Pages));
        add(5, 5, "Screen: ", self.fields(Section::Screen));
        for k in 0..self.extra.len() {
            add(5, 7 + k, &format!("Screen {}: ", k + 2), self.extra_fields(k));
        }
        add(0, 6, "", self.fields(Section::Buzzer));
        out
    }

    /// A pin was clicked for one box: take it out if the box has it, otherwise put it there and nowhere else.
    pub fn click_pin(&mut self, section: usize, index: usize, pin: u8) -> bool {
        let Some(target) = self.fields_at(section).get(index).cloned() else { return false };
        let name = pin_text(self.chip, pin);
        let split = |s: &str| s.split([',', ';']).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect::<Vec<_>>();
        let has = |v: &str, chip: Chip| split(v).iter().any(|x| parse_pin(chip, x) == Ok(pin));
        let is_list = matches!(target.id, Id::KeyPins | Id::MatrixRows | Id::MatrixCols | Id::Sliders | Id::LedPins | Id::Enc(_) | Id::Group(..));
        let mine = has(&target.value, self.chip);
        if !mine {
            // A pin does one job: it leaves whatever had it.
            let others: Vec<(usize, usize)> = self.pin_targets().iter().map(|t| (t.1, t.2)).filter(|&at| at != (section, index)).collect();
            for (s, i) in others {
                if let Some(f) = self.fields_at(s).get(i).cloned() {
                    if has(&f.value, self.chip) {
                        let kept: Vec<String> = split(&f.value).into_iter().filter(|x| parse_pin(self.chip, x) != Ok(pin)).collect();
                        self.set(f.id, &kept.join(", "));
                    }
                }
            }
        }
        let mut items = split(&self.fields_at(section)[index].value);
        if mine {
            items.retain(|x| parse_pin(self.chip, x) != Ok(pin));
        } else if is_list {
            items.push(name);
        } else {
            items = vec![name];
        }
        self.set(target.id, &items.join(", "));
        true
    }

    /// Turns a screen: 0 is the first screen, 1 and up the others.
    pub fn set_orientation(&mut self, screen: usize, v: usize) {
        let (kind, scr) = match screen.checked_sub(1) {
            None => (self.screen, &mut self.scr),
            Some(k) => match self.extra.get_mut(k) {
                Some(slot) => (slot.kind, &mut slot.scr),
                None => return,
            },
        };
        if let Some(i) = orientation_at(kind) {
            scr[i] = v.min(orientations(kind).len() - 1).to_string();
        }
    }

    /// Chooses a named screen: its kind and, for a character LCD, its size.
    pub fn set_screen_choice(&mut self, c: &ScreenChoice) {
        self.set_screen(Some(c.kind));
        match c.kind {
            4 => {
                self.scr[1] = c.cols.to_string();
                self.scr[2] = c.rows.to_string();
            }
            5 => {
                self.scr[0] = c.cols.to_string();
                self.scr[1] = c.rows.to_string();
            }
            _ => {}
        }
    }

    /// Chooses a screen kind and fills in sensible defaults for its parameters.
    pub fn set_screen(&mut self, kind: Option<u8>) {
        self.screen = kind;
        self.scr = default_scr(self.chip, kind);
    }

    // ---- the guided setup: add and remove inputs without typing pin numbers ----

    fn used_pins(&self) -> Vec<u8> {
        let mut lists = vec![&self.key_pins, &self.matrix_rows, &self.matrix_cols, &self.sliders, &self.led_pins, &self.strip_pin, &self.buzzer_pin];
        lists.extend(self.enc.iter());
        for g in &self.more {
            lists.extend([&g.key_pins, &g.matrix_rows, &g.matrix_cols]);
        }
        let mut used: Vec<u8> = lists.iter().filter_map(|s| parse_pins(self.chip, s).ok()).flatten().collect();
        // A screen's pins count too.
        let screen_pins = |kind: Option<u8>, scr: &[String; 8]| -> Vec<u8> {
            screen_labels(kind).iter().enumerate().filter(|(_, l)| l.ends_with("pin")).filter_map(|(i, _)| parse_pin(self.chip, &scr[i]).ok()).collect()
        };
        used.extend(screen_pins(self.screen, &self.scr));
        for s in &self.extra {
            used.extend(screen_pins(s.kind, &s.scr));
        }
        used
    }

    /// The next pin nothing uses. Analog pins are handed out last, since only they can read a slider.
    fn free_pin(&self, analog: bool) -> Option<u8> {
        let used = self.used_pins();
        let analogs = self.chip.analog_pins();
        let mut pins = if analog { analogs.clone() } else { self.chip.pins() };
        if !analog {
            pins.sort_by_key(|p| analogs.contains(p));
        }
        pins.into_iter().find(|p| !used.contains(p))
    }

    /// Starts a new device with nothing wired.
    pub fn clear_inputs(&mut self) {
        self.matrix = false;
        self.key_pins.clear();
        self.matrix_rows.clear();
        self.matrix_cols.clear();
        self.rows.clear();
        self.cols.clear();
        self.enc = Default::default();
        self.sliders.clear();
        self.more.clear();
        self.layout.clear();
        // Everything else a device can have goes too, so nothing is carried over from another one.
        self.role = ROLE_DECK;
        self.pages = 1;
        self.indicator = 0;
        self.led_pins.clear();
        self.strip_pin.clear();
        self.screen = None;
        self.scr = Default::default();
        self.extra.clear();
        self.buzzer_pin.clear();
    }

    /// Pins a key could be wired to: everything no encoder, slider, light or screen uses.
    pub fn free_key_pins(&self) -> Vec<u8> {
        let mut rest = self.clone();
        rest.key_pins.clear();
        rest.matrix_rows.clear();
        rest.matrix_cols.clear();
        rest.more.clear();
        let used = rest.used_pins();
        self.chip.pins().into_iter().filter(|p| !used.contains(p)).collect()
    }

    /// Takes the wiring learned from presses: the pin of each place, in order.
    pub fn set_learned_pins(&mut self, pins: &[u8], places: &[(u8, u8)]) {
        self.key_pins = pins_text(self.chip, pins);
        self.rows = String::new();
        self.cols = String::new();
        self.layout = places.to_vec();
    }

    /// Whether every key has its own pin in a single group, so the pins themselves can be learned.
    pub fn can_learn_pins(&self) -> bool {
        !self.matrix && self.more.is_empty()
    }

    pub fn key_total(&self) -> usize {
        let count = |s: &str| parse_pins(self.chip, s).map_or(0, |v| v.len());
        let group = |matrix: bool, keys: &str, rows: &str, cols: &str| if matrix { count(rows) * count(cols) } else { count(keys) };
        group(self.matrix, &self.key_pins, &self.matrix_rows, &self.matrix_cols)
            + self.more.iter().map(|g| group(g.matrix, &g.key_pins, &g.matrix_rows, &g.matrix_cols)).sum::<usize>()
    }

    pub fn encoder_count(&self) -> usize {
        self.enc.iter().take_while(|e| !e.trim().is_empty()).count()
    }

    pub fn slider_count(&self) -> usize {
        parse_pins(self.chip, &self.sliders).map_or(0, |v| v.len())
    }

    fn change_list(&mut self, which: Id, add: bool) -> Result<(), String> {
        let current = match which {
            Id::KeyPins => &self.key_pins,
            Id::MatrixRows => &self.matrix_rows,
            Id::MatrixCols => &self.matrix_cols,
            _ => &self.sliders,
        };
        let mut pins = parse_pins(self.chip, current)?;
        if add {
            let analog = which == Id::Sliders;
            let pin = self.free_pin(analog).ok_or(if analog { "No analog pin is free for another slider." } else { "No pin is free." })?;
            pins.push(pin);
        } else {
            pins.pop();
        }
        let text = pins_text(self.chip, &pins);
        self.set(which, &text);
        Ok(())
    }

    /// One key more or less, when each key has its own pin.
    pub fn change_keys(&mut self, add: bool) -> Result<(), String> {
        self.change_list(Id::KeyPins, add)?;
        // A full rectangle, as close to five across as the count allows.
        let n = self.key_total();
        let across = (1..=n.min(8)).filter(|c| n % c == 0).min_by_key(|c| c.abs_diff(5)).unwrap_or(n);
        let across = if across == 1 && n > 8 { n } else { across };
        self.rows = if n == 0 { String::new() } else { (n / across).to_string() };
        self.cols = if n == 0 { String::new() } else { across.to_string() };
        Ok(())
    }

    /// One matrix row or column more or less.
    pub fn change_matrix(&mut self, rows: bool, add: bool) -> Result<(), String> {
        self.change_list(if rows { Id::MatrixRows } else { Id::MatrixCols }, add)
    }

    pub fn change_sliders(&mut self, add: bool) -> Result<(), String> {
        if add && self.slider_count() >= self.chip.analog_pins().len() {
            return Err(format!("A {} can read {} sliders.", self.chip.name(), self.chip.analog_pins().len()));
        }
        self.change_list(Id::Sliders, add)
    }

    pub fn change_encoders(&mut self, add: bool) -> Result<(), String> {
        let n = self.encoder_count();
        if !add {
            if n > 0 {
                self.enc[n - 1].clear();
            }
            return Ok(());
        }
        if n >= 8 {
            return Err("The board firmware handles up to 8 encoders.".into());
        }
        // A, B and the push button.
        for _ in 0..3 {
            let pin = self.free_pin(false).ok_or("Not enough free pins for another encoder.")?;
            if !self.enc[n].is_empty() {
                self.enc[n].push_str(", ");
            }
            self.enc[n].push_str(&pin_text(self.chip, pin));
        }
        Ok(())
    }

    // ---- button groups and layout ----

    /// Puts group `g`'s fields where the first group's are (and back again on the next call).
    fn swap_group(&mut self, g: usize) {
        let Some(other) = g.checked_sub(1).and_then(|k| self.more.get_mut(k)) else { return };
        std::mem::swap(&mut self.matrix, &mut other.matrix);
        std::mem::swap(&mut self.diode, &mut other.diode);
        std::mem::swap(&mut self.rows, &mut other.rows);
        std::mem::swap(&mut self.cols, &mut other.cols);
        std::mem::swap(&mut self.key_pins, &mut other.key_pins);
        std::mem::swap(&mut self.matrix_rows, &mut other.matrix_rows);
        std::mem::swap(&mut self.matrix_cols, &mut other.matrix_cols);
    }

    /// (matrix, rows, columns) of group `g`.
    pub fn group_shape(&mut self, g: usize) -> (bool, usize, usize) {
        self.swap_group(g);
        let count = |f: &Form, s: &str| parse_pins(f.chip, s).map_or(0, |v| v.len());
        let shape = if self.matrix {
            (true, count(self, &self.matrix_rows), count(self, &self.matrix_cols))
        } else {
            let n = count(self, &self.key_pins);
            let across = self.cols.trim().parse().unwrap_or(n).clamp(1, n.max(1));
            (false, n.div_ceil(across), if n == 0 { 0 } else { across })
        };
        self.swap_group(g);
        shape
    }

    /// One row or column more or less in group `g`; for one pin per key the buttons follow rows x columns.
    pub fn change_group(&mut self, g: usize, rows: bool, add: bool) -> Result<(), String> {
        let (matrix, r, c) = self.group_shape(g);
        self.layout.clear();
        self.swap_group(g);
        let result = if matrix {
            self.change_matrix(rows, add)
        } else {
            let step = |v: usize| if add { v + 1 } else { v.saturating_sub(1) };
            let (mut r, mut c) = if rows { (step(r), c.max(1)) } else { (r.max(1), step(c)) };
            if r == 0 || c == 0 {
                (r, c) = (0, 0);
            }
            if r > 15 || c > 15 {
                Err("A layout is at most 15 by 15.".to_string())
            } else {
                self.resize_direct(r * c).map(|()| {
                    self.rows = r.to_string();
                    self.cols = c.to_string();
                })
            }
        };
        self.swap_group(g);
        result
    }

    /// Adds or removes pins until the group has `n` keys; nothing changes when there are not enough pins.
    fn resize_direct(&mut self, n: usize) -> Result<(), String> {
        let before = self.key_pins.clone();
        let mut have = parse_pins(self.chip, &before)?.len();
        while have != n {
            if let Err(e) = self.change_list(Id::KeyPins, have < n) {
                self.key_pins = before;
                return Err(e);
            }
            have = if have < n { have + 1 } else { have - 1 };
        }
        Ok(())
    }

    /// Typing rows and columns for one pin per key creates that many keys.
    fn match_keys_to_grid(&mut self) {
        let (Ok(r), Ok(c)) = (self.rows.trim().parse::<usize>(), self.cols.trim().parse::<usize>()) else { return };
        if !self.matrix && (1..=64).contains(&(r * c)) && self.resize_direct(r * c).is_ok() {
            self.layout.clear();
        }
    }

    pub fn add_group(&mut self, matrix: bool) -> Result<(), String> {
        if self.more.len() >= 3 {
            return Err("A device has at most 4 button groups.".into());
        }
        self.more.push(KeyGroup { matrix, diode: 1, ..KeyGroup::default() });
        let g = self.more.len();
        let start = self.change_group(g, true, true).and_then(|()| if matrix { self.change_group(g, false, true) } else { Ok(()) });
        if start.is_err() {
            self.more.pop();
        }
        start
    }

    pub fn remove_group(&mut self) {
        self.more.pop();
        self.layout.clear();
    }

    /// Moves key `key` to (row, column); whatever was there takes its old place.
    pub fn place_key(&mut self, key: usize, row: u8, col: u8) {
        let Ok(d) = self.to_descriptor() else { return };
        let mut layout = d.positions();
        if key >= layout.len() {
            return;
        }
        let old = layout[key];
        if let Some(other) = layout.iter().position(|&p| p == (row, col)) {
            layout[other] = old;
        }
        layout[key] = (row.min(14), col.min(14));
        self.layout = layout;
    }

    pub fn to_descriptor(&self) -> Result<Descriptor, String> {
        let c = self.chip;
        let keys;
        let grid;
        if self.role == ROLE_DISPLAY {
            // A media display has no keys of its own: its encoders and their buttons are the inputs.
            keys = Keys::Direct(vec![]);
            grid = (0, 0);
        } else if self.matrix {
            let rows = parse_pins(c, &self.matrix_rows)?;
            let cols = parse_pins(c, &self.matrix_cols)?;
            grid = (rows.len() as u8, cols.len() as u8);
            keys = Keys::Matrix { diode: self.diode, rows, cols };
        } else {
            let pins = parse_pins(c, &self.key_pins)?;
            let n = pins.len();
            let (r, cc) = match (self.rows.trim().is_empty(), self.cols.trim().is_empty()) {
                (true, true) if n == 0 => (0, 0),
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
            1 => Indicator::Leds { pins: parse_pins(c, &self.led_pins)?, active_low: self.led_low, fill: self.led_fill },
            2 => Indicator::Strip {
                pin: parse_pin(c, &self.strip_pin)?,
                count: num(&self.strip_count, "The pixel count")?.min(255) as u8,
                fill: self.led_fill,
            },
            3 => Indicator::Screen,
            _ => Indicator::None,
        };
        let screen = match self.screen {
            None => None,
            Some(k) => Some(build_screen_from(c, k, &self.scr)?),
        };
        let more_screens = if screen.is_some() {
            self.extra.iter().filter_map(|s| s.kind.map(|k| build_screen_from(c, k, &s.scr))).collect::<Result<Vec<_>, _>>()?
        } else {
            Vec::new()
        };
        let buzzer = if self.buzzer_pin.trim().is_empty() {
            None
        } else {
            Some(Buzzer { pin: parse_pin(c, &self.buzzer_pin)?, beep_on_page: self.buzzer_beep, sounds: self.buzzer_sounds })
        };
        let mut more_keys = Vec::new();
        if self.role != ROLE_DISPLAY {
            for g in &self.more {
                let group = if g.matrix {
                    Keys::Matrix { diode: g.diode, rows: parse_pins(c, &g.matrix_rows)?, cols: parse_pins(c, &g.matrix_cols)? }
                } else {
                    Keys::Direct(parse_pins(c, &g.key_pins)?)
                };
                if !group.is_empty() {
                    more_keys.push(group);
                }
            }
        }
        let total = keys.len() + more_keys.iter().map(Keys::len).sum::<usize>();
        let layout = if total == 0 {
            Vec::new()
        } else if self.layout.len() == total {
            self.layout.clone()
        } else if !more_keys.is_empty() {
            // Each group keeps the shape it was given.
            let shapes: Vec<usize> = std::iter::once(grid.1 as usize)
                .chain(self.more.iter().map(|g| g.cols.trim().parse().unwrap_or(0)))
                .collect();
            default_layout(std::iter::once(&keys).chain(more_keys.iter()), &shapes)
        } else {
            Vec::new()
        };
        let grid = if layout.is_empty() {
            grid
        } else {
            (layout.iter().map(|p| p.0).max().unwrap_or(0) + 1, layout.iter().map(|p| p.1).max().unwrap_or(0) + 1)
        };
        let mut d = Descriptor {
            model: self.model,
            more_keys,
            layout,
            name: self.name.trim().to_string(),
            role: if self.role == 0 { ROLE_DECK } else { self.role },
            grid,
            keys,
            encoders,
            sliders,
            pages: self.pages.max(1),
            indicator,
            screen,
            more_screens,
            buzzer,
        };
        // A model with more controls than it comes with is a setup of its own, until they are gone again.
        crate::prefab::retag(&mut d, c);
        Ok(d)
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
            Section::Encoders => (0..8)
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
            Section::Screen => screen_labels(self.screen).iter().enumerate().map(|(i, l)| f(Id::Scr(i), l, &self.scr[i], "")).collect(),
            Section::Buzzer => vec![f(Id::BuzzerPin, "Buzzer pin", &self.buzzer_pin, "Leave empty if there is none")],
        }
    }

    #[cfg(test)]
    fn keys_clear_for_tests(&mut self) {
        self.key_pins = "0, 1, 2".into();
        self.rows = "1".into();
        self.cols = "3".into();
    }

    pub fn set(&mut self, id: Id, v: &str) {
        let v = v.to_string();
        match id {
            Id::Name => self.name = v,
            Id::Rows => {
                self.rows = v;
                self.match_keys_to_grid();
            }
            Id::Cols => {
                self.cols = v;
                self.match_keys_to_grid();
            }
            Id::KeyPins => self.key_pins = v,
            Id::MatrixRows => self.matrix_rows = v,
            Id::MatrixCols => self.matrix_cols = v,
            Id::Enc(i) => self.enc[i.min(7)] = v,
            Id::Sliders => self.sliders = v,
            Id::LedPins => self.led_pins = v,
            Id::StripPin => self.strip_pin = v,
            Id::StripCount => self.strip_count = v,
            Id::Scr(i) => self.scr[i.min(7)] = v,
            Id::XScr(k, i) => {
                if let Some(slot) = self.extra.get_mut(k) {
                    slot.scr[i.min(7)] = v;
                }
            }
            Id::BuzzerPin => self.buzzer_pin = v,
            Id::Group(g, which) => {
                if let Some(group) = g.checked_sub(1).and_then(|k| self.more.get_mut(k)) {
                    match which {
                        1 => group.matrix_rows = v,
                        2 => group.matrix_cols = v,
                        _ => group.key_pins = v,
                    }
                    self.layout.clear();
                }
            }
        }
    }
}

/// Groups side by side with a column between them.
fn default_layout<'a>(groups: impl Iterator<Item = &'a Keys>, shapes: &[usize]) -> Vec<(u8, u8)> {
    let mut out = Vec::new();
    let mut left = 0usize;
    for (i, g) in groups.enumerate() {
        let n = g.len();
        let across = match g {
            Keys::Matrix { cols, .. } => cols.len(),
            Keys::Direct(_) => shapes.get(i).copied().filter(|&c| c > 0).unwrap_or_else(|| n.min(5)),
        }
        .max(1);
        out.extend((0..n).map(|k| ((k / across).min(14) as u8, (left + k % across).min(14) as u8)));
        left += across + 1;
    }
    out
}

/// The labels of the parameter fields of a screen kind.
fn screen_labels(kind: Option<u8>) -> &'static [&'static str] {
    match kind {
        Some(1..=3) => &["I2C address", "SDA pin", "SCL pin"],
        Some(4) => &["I2C address", "Columns", "Rows", "SDA pin", "SCL pin"],
        Some(5) => &["Columns", "Rows", "RS pin", "EN pin", "D4 pin", "D5 pin", "D6 pin", "D7 pin"],
        // The rotation is the seventh value; it is chosen from `orientations`, not typed.
        Some(6..=8) => &["Width", "Height", "CS pin", "DC pin", "Reset pin", "Backlight pin"],
        _ => &[],
    }
}

/// The ways round a screen of this kind can be drawn. Character LCDs cannot be turned.
pub fn orientations(kind: Option<u8>) -> &'static [&'static str] {
    match kind {
        Some(1..=3) => &["Normal", "Upside down (180 degrees)"],
        Some(6..=8) => &["0 degrees", "90 degrees", "180 degrees", "270 degrees"],
        _ => &[],
    }
}

/// Which of a kind's values holds its orientation.
fn orientation_at(kind: Option<u8>) -> Option<usize> {
    match kind {
        Some(1..=3) => Some(3),
        Some(6..=8) => Some(6),
        _ => None,
    }
}

/// The chosen orientation of a screen, as a position in `orientations`.
pub fn orientation_of(kind: Option<u8>, scr: &[String; 8]) -> usize {
    orientation_at(kind).map_or(0, |i| scr[i].trim().parse().unwrap_or(0))
}

/// The parameter fields a newly chosen screen kind starts with.
fn default_scr(c: Chip, kind: Option<u8>) -> [String; 8] {
    let (sda, scl) = c.default_i2c();
    let p = |n: u8| pin_text(c, n);
    let pico = c == Chip::Pico;
    let spi = |w: &str, h: &str| -> Vec<String> {
        vec![w.into(), h.into(), if pico { p(17) } else { String::new() }, if pico { p(16) } else { String::new() }, if pico { p(20) } else { String::new() }, if pico { p(21) } else { String::new() }, "0".into()]
    };
    let v: Vec<String> = match kind {
        Some(1..=3) => vec!["3C".into(), p(sda), p(scl)],
        Some(4) => vec!["27".into(), "16".into(), "2".into(), p(sda), p(scl)],
        Some(5) => vec!["16".into(), "2".into(), String::new(), String::new(), String::new(), String::new(), String::new(), String::new()],
        Some(6) => spi("240", "240"),
        Some(7) => spi("240", "320"),
        Some(8) => spi("128", "160"),
        _ => vec![],
    };
    let mut out: [String; 8] = Default::default();
    for (i, x) in v.into_iter().enumerate() {
        out[i] = x;
    }
    out
}

/// Builds a screen of this kind from the text of its parameter fields.
fn build_screen_from(c: Chip, kind: u8, s: &[String; 8]) -> Result<Screen, String> {
    let pin = |i: usize| parse_pin(c, &s[i]);
    Ok(match kind {
        1..=3 => Screen::Oled { kind, addr: hex_or_dec(&s[0], "The address")?, sda: pin(1)?, scl: pin(2)?, flip: s[3] == "1" },
        4 => Screen::CharI2c { addr: hex_or_dec(&s[0], "The address")?, cols: num(&s[1], "Columns")? as u8, rows: num(&s[2], "Rows")? as u8, sda: pin(3)?, scl: pin(4)? },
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

fn screen_values(chip: Chip, s: &Screen) -> [String; 8] {
    let p = |n: u8| pin_text(chip, n);
    let mut out: [String; 8] = Default::default();
    let v: Vec<String> = match s {
        Screen::Oled { addr, sda, scl, flip, .. } => vec![format!("{addr:02X}"), p(*sda), p(*scl), if *flip { "1".into() } else { String::new() }],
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

    #[test]
    fn a_deck_without_keys_but_with_sliders_survives_the_editor() {
        for (chip, pins) in [(Chip::ProMicro, [18u8, 19]), (Chip::Pico, [26, 27])] {
            let mut d = rich(chip);
            d.keys = Keys::Direct(Vec::new());
            d.more_keys.clear();
            d.layout.clear();
            d.grid = (0, 0);
            d.role = ROLE_DECK;
            d.encoders.clear();
            d.screen = None;
            d.more_screens.clear();
            d.indicator = Indicator::None;
            d.buzzer = None;
            d.pages = 1;
            d.sliders = pins.iter().map(|&pin| opendesk_device::descriptor::Slider { pin, invert: false }).collect();
            let back = Form::from_descriptor(&d, chip).to_descriptor().unwrap();
            assert_eq!((back.grid_keys(), &back.sliders), (0, &d.sliders), "{chip:?}");
            let problems: Vec<_> = back.check(chip, None).into_iter().filter(|p| p.error).collect();
            assert!(problems.is_empty(), "{chip:?}: {problems:?}");
        }
    }

    #[test]
    fn an_upside_down_oled_survives_writing_and_reading_back() {
        let mut f = Form::from_descriptor(&rich(Chip::Pico), Chip::Pico);
        f.set_screen(Some(1));
        let upright = f.to_descriptor().unwrap();
        f.set_orientation(0, 1);
        let d = f.to_descriptor().unwrap();
        assert!(d.flips_a_screen() && !upright.flips_a_screen());
        // One more byte, and only when it is turned.
        assert_eq!(d.to_bytes().unwrap().len(), upright.to_bytes().unwrap().len() + 1);
        let back = Descriptor::from_bytes(&d.to_bytes().unwrap()).unwrap();
        let again = Form::from_descriptor(&back, Chip::Pico);
        assert_eq!(orientation_of(again.screen, &again.scr), 1);
    }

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
            indicator: Indicator::Leds { pins: vec![0, 1, 21], active_low: true, fill: true },
            screen: None,
            more_screens: vec![],
            more_keys: vec![],
            layout: vec![],
            buzzer: Some(Buzzer { pin: 11, beep_on_page: true, sounds: true }),
            model: None,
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
            Screen::Oled { kind: 1, addr: 0x3C, sda: 2, scl: 3, flip: false },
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
    fn the_guided_setup_picks_free_pins() {
        for chip in [Chip::ProMicro, Chip::Pico] {
            let mut f = Form::from_descriptor(&Descriptor::factory_promicro(), chip);
            f.clear_inputs();
            assert_eq!((f.key_total(), f.encoder_count(), f.slider_count()), (0, 0, 0));
            for _ in 0..6 {
                f.change_keys(true).unwrap();
            }
            f.change_encoders(true).unwrap();
            f.change_encoders(true).unwrap();
            f.change_sliders(true).unwrap();
            f.change_sliders(true).unwrap();
            assert_eq!((f.key_total(), f.encoder_count(), f.slider_count()), (6, 2, 2));
            let d = f.to_descriptor().unwrap();
            let problems = d.check(chip, None);
            // Only the Pro Micro's small store may complain; no pin is ever handed out twice.
            assert!(problems.iter().all(|p| !p.text.contains("used twice") && !p.text.contains("The grid")), "{problems:?}");
            f.change_encoders(false).unwrap();
            f.change_sliders(false).unwrap();
            f.change_keys(false).unwrap();
            assert_eq!((f.key_total(), f.encoder_count(), f.slider_count()), (5, 1, 1));
        }
        let mut f = Form::from_descriptor(&Descriptor::factory_promicro(), Chip::Pico);
        f.clear_inputs();
        for _ in 0..3 {
            f.change_sliders(true).unwrap();
        }
        assert!(f.change_sliders(true).is_err(), "a Pico has three analog pins");
    }

    #[test]
    fn rows_and_columns_make_the_keys_and_groups_sit_side_by_side() {
        let mut f = Form::from_descriptor(&Descriptor::factory_promicro(), Chip::Pico);
        f.clear_inputs();
        f.set(Id::Rows, "2");
        f.set(Id::Cols, "3");
        assert_eq!(f.key_total(), 6);
        f.change_group(0, true, true).unwrap();
        assert_eq!(f.group_shape(0), (false, 3, 3));
        f.add_group(true).unwrap();
        let d = f.to_descriptor().unwrap();
        assert_eq!((d.grid_keys(), d.grid), (10, (3, 5)));
        assert!(d.check(Chip::Pico, None).iter().all(|p| !p.error), "{:?}", d.check(Chip::Pico, None));
        f.place_key(0, 0, 1);
        let d = f.to_descriptor().unwrap();
        assert_eq!((d.layout[0], d.layout[1]), ((0, 1), (0, 0)));
    }

    #[test]
    fn wiping_leaves_nothing_behind() {
        let mut f = Form::from_descriptor(&Descriptor::factory_promicro(), Chip::Pico);
        f.set_screen(Some(1));
        f.add_screen();
        f.buzzer_pin = "GP9".into();
        f.indicator = 3;
        f.clear_inputs();
        let d = f.to_descriptor().unwrap();
        assert!(d.screen.is_none() && d.more_screens.is_empty() && d.buzzer.is_none() && d.encoders.is_empty());
        assert_eq!((d.grid_keys(), d.pages), (0, 1));
    }

    #[test]
    fn groups_keep_their_shape_through_a_save_and_clicked_pins_go_where_asked() {
        let mut f = Form::from_descriptor(&Descriptor::factory_promicro(), Chip::Pico);
        f.clear_inputs();
        f.set(Id::Rows, "1");
        f.set(Id::Cols, "3");
        f.add_group(false).unwrap();
        f.change_group(1, true, true).unwrap();
        f.change_group(1, false, true).unwrap();
        let d = f.to_descriptor().unwrap();
        assert_eq!((d.grid_keys(), d.grid), (7, (2, 6)), "a 1x3 and a 2x2, side by side");
        let mut back = Form::from_descriptor(&Descriptor::from_bytes(&d.to_bytes().unwrap()).unwrap(), Chip::Pico);
        assert_eq!((back.group_shape(0), back.group_shape(1)), ((false, 1, 3), (false, 2, 2)));
        assert_eq!(back.to_descriptor().unwrap(), d);

        // A click for the second group moves the pin there from the first.
        let first = parse_pins(Chip::Pico, &back.key_pins).unwrap()[0];
        assert!(back.click_pin(GROUP_SECTION + 1, 0, first));
        assert_eq!((back.group_shape(0).2, back.more[0].key_pins.split(',').count()), (2, 5));
        assert!(back.click_pin(GROUP_SECTION + 1, 0, first), "a second click takes it out again");
        assert_eq!(back.more[0].key_pins.split(',').count(), 4);
        // Sliders only take what is clicked for them.
        assert!(back.click_pin(3, 0, 26));
        assert_eq!(back.sliders, "GP26");
        assert!(back.pin_targets().iter().any(|t| t.3 == "Group 2: Key pins"));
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
    fn a_device_can_have_more_than_one_screen() {
        let mut f = Form::from_descriptor(&Descriptor::factory_promicro(), Chip::ProMicro);
        // Keep the keys off the I2C pins (2 and 3) the screens use.
        f.key_pins = "4, 5".into();
        f.rows = "1".into();
        f.cols = "2".into();
        assert!(!f.add_screen(), "there is nothing to add another to without a first screen");
        f.set_screen(Some(1));
        assert!(f.add_screen());
        // The second OLED starts at the other usual address, so the pair is valid at once.
        let d = f.to_descriptor().unwrap();
        assert_eq!(d.screens().len(), 2);
        assert_eq!(d.more_screens[0], Screen::Oled { kind: 1, addr: 0x3D, sda: 2, scl: 3, flip: false });
        assert!(d.check(Chip::ProMicro, None).iter().all(|p| !p.error), "{:?}", d.check(Chip::ProMicro, None));
        // A Pro Micro drives two; a Pico four.
        assert!(!f.add_screen());
        let mut g = Form::from_descriptor(&Descriptor::factory_promicro(), Chip::Pico);
        g.set_screen(Some(1));
        assert!(g.add_screen() && g.add_screen() && g.add_screen());
        assert!(!g.add_screen());
        // Changing the kind of another screen and its fields shows in the descriptor, and survives a round trip.
        let wh = SCREEN_CHOICES.iter().find(|c| c.label.contains("WH2004A")).unwrap();
        g.set_extra_choice(1, Some(wh));
        g.set(Id::XScr(1, 2), "6");
        g.set(Id::XScr(1, 3), "7");
        for (i, pin) in ["8", "9", "10", "11"].iter().enumerate() {
            g.set(Id::XScr(1, 4 + i), pin);
        }
        let d = g.to_descriptor().unwrap();
        assert_eq!(d.more_screens[1], Screen::CharParallel { cols: 20, rows: 4, rs: 6, en: 7, data: [8, 9, 10, 11] });
        assert_eq!(g.extra_fields(1).len(), 8);
        let back = Form::from_descriptor(&d, Chip::Pico);
        assert_eq!(back.extra.len(), 3);
        assert_eq!(back.to_descriptor().unwrap(), d);
        // fields_at reaches the other screens after the seven sections.
        assert_eq!(back.fields_at(SECTIONS.len() + 1).len(), 8);
        assert_eq!(back.fields_at(0).len(), 1);
        // A screen set to "no screen" is left out, and removing one closes the gap.
        g.set_extra_choice(0, None);
        assert_eq!(g.to_descriptor().unwrap().more_screens.len(), 2);
        g.remove_screen(0);
        assert_eq!(g.extra.len(), 2);
        // Without a first screen the others are ignored.
        g.set_screen(None);
        assert!(g.to_descriptor().unwrap().screens().is_empty());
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
    fn a_media_display_form_has_no_keys() {
        let mut f = Form::from_descriptor(&Descriptor::factory_promicro(), Chip::Pico);
        f.role = ROLE_DISPLAY;
        f.set(Id::Enc(0), "6, 7, 8");
        f.set_screen(Some(1));
        let d = f.to_descriptor().unwrap();
        assert_eq!((d.grid, d.grid_keys(), d.key_count()), ((0, 0), 0, 1));
        assert!(d.check(Chip::Pico, None).is_empty(), "{:?}", d.check(Chip::Pico, None));
        // Without an encoder it cannot be navigated.
        f.set(Id::Enc(0), "");
        assert!(f.to_descriptor().unwrap().check(Chip::Pico, None).iter().any(|p| p.error));
        // A deck with no key pins at all is blank-grid zero, which the checks reject.
        let mut g = Form::from_descriptor(&Descriptor::factory_promicro(), Chip::Pico);
        g.set(Id::KeyPins, "");
        g.set(Id::Rows, "");
        g.set(Id::Cols, "");
        assert_eq!(g.to_descriptor().unwrap().grid, (0, 0));
    }

    #[test]
    fn leds_fill_and_sounds_round_trip_through_the_form() {
        let mut d = Descriptor::factory_promicro();
        d.pages = 3;
        d.indicator = Indicator::Leds { pins: vec![18, 19, 20], active_low: false, fill: true };
        d.buzzer = Some(Buzzer { pin: 21, beep_on_page: false, sounds: true });
        let f = Form::from_descriptor(&d, Chip::ProMicro);
        assert!(f.led_fill && f.buzzer_sounds && !f.buzzer_beep);
        assert_eq!(f.to_descriptor().unwrap(), d);
        let mut g = f.clone();
        g.led_fill = false;
        assert_eq!(g.to_descriptor().unwrap().indicator, Indicator::Leds { pins: vec![18, 19, 20], active_low: false, fill: false });
    }

    #[test]
    fn the_wh2004a_is_a_named_20x4_screen() {
        let mut f = Form::from_descriptor(&Descriptor::factory_promicro(), Chip::Pico);
        let wh = SCREEN_CHOICES.iter().find(|c| c.label.contains("WH2004A")).unwrap();
        f.set_screen_choice(wh);
        let d = f.to_descriptor().unwrap();
        match d.screen {
            Some(Screen::CharParallel { cols, rows, .. }) => assert_eq!((cols, rows), (20, 4)),
            other => panic!("{other:?}"),
        }
        assert_eq!(d.screen.as_ref().unwrap().cells(), (20, 4));
        assert_eq!(choice_index(&f), SCREEN_CHOICES.iter().position(|c| c.label.contains("WH2004A")));
        // The I2C 20x4 and 16x2 variants are told apart by size.
        let i2c = SCREEN_CHOICES.iter().find(|c| c.label == "LCD 20x4 with I2C backpack").unwrap();
        f.set_screen_choice(i2c);
        assert_eq!(f.to_descriptor().unwrap().screen.unwrap().cells(), (20, 4));
        assert_eq!(SCREEN_CHOICES[choice_index(&f).unwrap()].label, "LCD 20x4 with I2C backpack");
        // Every choice builds a valid screen.
        for c in &SCREEN_CHOICES {
            let mut g = Form::from_descriptor(&Descriptor::factory_promicro(), Chip::Pico);
            g.keys_clear_for_tests();
            g.set_screen_choice(c);
            assert!(g.to_descriptor().is_ok(), "{}", c.label);
        }
    }

    #[test]
    fn address_formats() {
        assert_eq!(hex_or_dec("3C", "a"), Ok(0x3C));
        assert_eq!(hex_or_dec("0x3d", "a"), Ok(0x3D));
        assert_eq!(hex_or_dec("27", "a"), Ok(0x27)); // always hex, like the datasheets
        assert!(hex_or_dec("zz", "a").is_err());
    }
}
