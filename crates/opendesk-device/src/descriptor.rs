//! The device descriptor: pins, layout, encoders, sliders, page indicators, screen and buzzer.
//! Stored on the board and edited from the app's setup wizard (see docs/PROTOCOL-v2.md).

pub const MAX_LEN: usize = 192;
pub const NONE: u8 = 0xFF;

pub const ROLE_DECK: u8 = 1;
pub const ROLE_DISPLAY: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Keys {
    /// One pin per key, key to GND, internal pull up. Order is the key index.
    Direct(Vec<u8>),
    /// Rows driven, columns read. `diode`: 0 none, 1 column anode, 2 row anode.
    Matrix { diode: u8, rows: Vec<u8>, cols: Vec<u8> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Encoder {
    pub a: u8,
    pub b: u8,
    pub button: u8,
    pub reverse: bool,
    pub half_steps: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slider {
    pub pin: u8,
    pub invert: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Indicator {
    None,
    /// One LED per page. `fill`: light every LED up to the current page (a progress bar) instead of only its own.
    Leds { pins: Vec<u8>, active_low: bool, fill: bool },
    /// WS2812 strip; pixel `n` is page `n`. `fill` as for the LEDs.
    Strip { pin: u8, count: u8, fill: bool },
    /// The screen shows the page.
    Screen,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    /// Kinds 1 (SSD1306 128x64), 2 (SSD1306 128x32), 3 (SH1106 128x64), all I2C.
    /// `flip` draws it turned 180 degrees, for a panel mounted upside down (firmware 2.4).
    Oled { kind: u8, addr: u8, sda: u8, scl: u8, flip: bool },
    /// Kind 4: HD44780 with a PCF8574 backpack.
    CharI2c { addr: u8, cols: u8, rows: u8, sda: u8, scl: u8 },
    /// Kind 5: HD44780 4 bit parallel.
    CharParallel { cols: u8, rows: u8, rs: u8, en: u8, data: [u8; 4] },
    /// Kinds 6 (ST7789), 7 (ILI9341), 8 (ST7735): SPI TFT.
    Tft { kind: u8, width: u16, height: u16, cs: u8, dc: u8, rst: u8, backlight: u8, rotation: u8 },
    /// A kind this version does not know. Kept so a round trip loses nothing.
    Other { kind: u8, data: Vec<u8> },
}

impl Keys {
    pub fn len(&self) -> usize {
        match self {
            Keys::Direct(p) => p.len(),
            Keys::Matrix { rows, cols, .. } => rows.len() * cols.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Screen {
    pub fn kind(&self) -> u8 {
        match self {
            Screen::Oled { kind, .. } | Screen::Tft { kind, .. } | Screen::Other { kind, .. } => *kind,
            Screen::CharI2c { .. } => 4,
            Screen::CharParallel { .. } => 5,
        }
    }

    /// Text cells (columns, rows) this screen offers to the host.
    pub fn cells(&self) -> (u8, u8) {
        match self {
            Screen::Oled { kind: 2, .. } => (16, 4),
            Screen::Oled { .. } => (16, 8),
            Screen::CharI2c { cols, rows, .. } | Screen::CharParallel { cols, rows, .. } => (*cols, *rows),
            Screen::Tft { width, height, .. } => ((*width / 8).min(255) as u8, (*height / 8).min(255) as u8),
            Screen::Other { .. } => (0, 0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buzzer {
    pub pin: u8,
    /// A click when the page changes on the device.
    pub beep_on_page: bool,
    /// Play the UI sounds the app asks for (menu moves, confirm, back).
    pub sounds: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub name: String,
    pub role: u8,
    /// Rows and columns of the key grid, for drawing and for matrix scanning.
    pub grid: (u8, u8),
    pub keys: Keys,
    pub encoders: Vec<Encoder>,
    pub sliders: Vec<Slider>,
    pub pages: u8,
    pub indicator: Indicator,
    pub screen: Option<Screen>,
    /// Screens after the first (v2.2): screen 1, 2, 3. Empty on a device with one screen or none.
    pub more_screens: Vec<Screen>,
    /// Button groups after the first (firmware 2.3): their keys follow the first group's.
    pub more_keys: Vec<Keys>,
    /// Where each grid key sits, as (row, column). Empty: left to right, top to bottom in `grid`.
    pub layout: Vec<(u8, u8)>,
    pub buzzer: Option<Buzzer>,
    /// The OpenDesk model this setup was made from (tag 12, firmware 2.5). None on anything else.
    pub model: Option<ModelTag>,
}

/// The names firmware reports for the model ranges; a tag holds the position, from 1.
pub const RANGE_SLUGS: [&str; 5] = ["classic", "live", "livelite", "mix", "nano"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelTag {
    /// Position in `RANGE_SLUGS`, from 0. The M or P model follows from the chip.
    pub range: u8,
    /// The setup has controls the model does not.
    pub custom: bool,
}

impl Descriptor {
    /// The built in factory configuration: the 15 key direct wired Pro Micro deck.
    pub fn factory_promicro() -> Descriptor {
        Descriptor {
            name: "OpenDesk".into(),
            role: ROLE_DECK,
            grid: (3, 5),
            keys: Keys::Direct(vec![2, 3, 4, 5, 6, 7, 8, 9, 10, 16, 14, 15, 18, 19, 20]),
            encoders: vec![],
            sliders: vec![],
            pages: 1,
            indicator: Indicator::None,
            screen: None,
            more_screens: vec![],
            more_keys: vec![],
            layout: vec![],
            buzzer: None,
            model: None,
        }
    }

    /// Every screen, screen 0 first.
    pub fn screens(&self) -> Vec<&Screen> {
        self.screen.iter().chain(self.more_screens.iter()).collect()
    }

    /// Every button group, the first one first.
    pub fn groups(&self) -> impl Iterator<Item = &Keys> {
        std::iter::once(&self.keys).chain(self.more_keys.iter())
    }

    /// Keys in the grid.
    pub fn grid_keys(&self) -> usize {
        self.groups().map(Keys::len).sum()
    }

    /// Where each grid key sits, as (row, column).
    pub fn positions(&self) -> Vec<(u8, u8)> {
        let n = self.grid_keys();
        if self.layout.len() == n {
            return self.layout.clone();
        }
        let across = self.grid.1.max(1) as usize;
        (0..n).map(|i| ((i / across) as u8, (i % across) as u8)).collect()
    }

    /// Whether this uses something only firmware 2.3 understands.
    pub fn needs_groups_firmware(&self, chip: Chip) -> bool {
        !self.more_keys.is_empty()
            || self.encoders.len() > 4
            || self.sliders.len() > 4
            || (chip == Chip::ProMicro && self.sliders.iter().any(|s| s.pin != NONE && !(18..=21).contains(&s.pin)))
    }

    /// Whether a screen is turned around, which firmware before 2.4 ignores.
    pub fn flips_a_screen(&self) -> bool {
        self.screens().iter().any(|s| matches!(s, Screen::Oled { flip: true, .. }))
    }

    /// Keys as the device counts them: grid keys plus encoder push buttons.
    pub fn key_count(&self) -> usize {
        self.grid_keys() + self.encoders.iter().filter(|e| e.button != NONE).count()
    }

    /// Inputs per page: keys plus two slots (clockwise, counter clockwise) per encoder.
    pub fn inputs_per_page(&self) -> usize {
        self.key_count() + 2 * self.encoders.len()
    }

    pub fn slots_needed(&self) -> usize {
        self.pages as usize * self.inputs_per_page()
    }

    // ---- wire format ----

    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        let mut body = Vec::new();
        let mut tlv = |tag: u8, v: &[u8]| {
            body.push(tag);
            body.push(v.len() as u8);
            body.extend_from_slice(v);
        };
        if self.name.is_empty() || self.name.len() > 20 || !self.name.bytes().all(|c| (0x20..0x7F).contains(&c)) {
            return Err("The name must be 1 to 20 plain characters.".into());
        }
        tlv(1, self.name.as_bytes());
        tlv(2, &[self.role]);
        tlv(3, &[self.grid.0, self.grid.1]);
        for group in self.groups() {
            match group {
                Keys::Direct(p) => tlv(4, p),
                Keys::Matrix { diode, rows, cols } => {
                    let mut v = vec![*diode, rows.len() as u8, cols.len() as u8];
                    v.extend_from_slice(rows);
                    v.extend_from_slice(cols);
                    tlv(5, &v);
                }
            }
        }
        if !self.layout.is_empty() {
            let v: Vec<u8> = self.layout.iter().map(|&(r, c)| (r.min(15) << 4) | c.min(15)).collect();
            tlv(11, &v);
        }
        if let Some(m) = self.model {
            tlv(12, &[m.range + 1, m.custom as u8]);
        }
        for e in &self.encoders {
            tlv(6, &[e.a, e.b, e.button, (e.reverse as u8) | ((e.half_steps as u8) << 1)]);
        }
        for s in &self.sliders {
            tlv(7, &[s.pin, s.invert as u8]);
        }
        let mut pages = vec![self.pages];
        match &self.indicator {
            Indicator::None => pages.push(0),
            Indicator::Leds { pins, active_low, fill } => {
                pages.push(1);
                pages.extend_from_slice(pins);
                pages.push((*active_low as u8) | ((*fill as u8) << 1));
            }
            Indicator::Strip { pin, count, fill } => {
                pages.extend_from_slice(&[2, *pin, *count]);
                // The flags byte is only written when it says something, so older firmware sees the old layout.
                if *fill {
                    pages.push(2);
                }
            }
            Indicator::Screen => pages.push(3),
        }
        tlv(8, &pages);
        for s in self.screens() {
            let mut v = vec![s.kind()];
            match s {
                Screen::Oled { addr, sda, scl, flip, .. } => {
                    v.extend_from_slice(&[*addr, *sda, *scl]);
                    // Only written when it says something, so older firmware sees the old layout.
                    if *flip {
                        v.push(1);
                    }
                }
                Screen::CharI2c { addr, cols, rows, sda, scl } => v.extend_from_slice(&[*addr, *cols, *rows, *sda, *scl]),
                Screen::CharParallel { cols, rows, rs, en, data } => {
                    v.extend_from_slice(&[*cols, *rows, *rs, *en]);
                    v.extend_from_slice(data);
                }
                Screen::Tft { width, height, cs, dc, rst, backlight, rotation, .. } => {
                    v.extend_from_slice(&width.to_le_bytes());
                    v.extend_from_slice(&height.to_le_bytes());
                    v.extend_from_slice(&[*cs, *dc, *rst, *backlight, *rotation]);
                }
                Screen::Other { data, .. } => v.extend_from_slice(data),
            }
            tlv(9, &v);
        }
        if let Some(b) = &self.buzzer {
            tlv(10, &[b.pin, (b.beep_on_page as u8) | ((b.sounds as u8) << 1)]);
        }
        if body.len() + 4 > MAX_LEN {
            return Err(format!("The configuration is too large ({} of {MAX_LEN} bytes).", body.len() + 4));
        }
        let mut out = vec![b'O', b'D', 1, body.len() as u8];
        out.extend_from_slice(&body);
        Ok(out)
    }

    pub fn from_bytes(b: &[u8]) -> Result<Descriptor, String> {
        if b.len() < 4 || &b[0..2] != b"OD" {
            return Err("Not an OpenDesk descriptor.".into());
        }
        if b[2] != 1 {
            return Err(format!("Unknown descriptor version {}.", b[2]));
        }
        let len = b[3] as usize;
        let body = b.get(4..4 + len).ok_or("The descriptor is cut short.")?;

        let mut d = Descriptor {
            name: String::new(),
            role: ROLE_DECK,
            grid: (0, 0),
            keys: Keys::Direct(vec![]),
            encoders: vec![],
            sliders: vec![],
            pages: 1,
            indicator: Indicator::None,
            screen: None,
            more_screens: vec![],
            more_keys: vec![],
            layout: vec![],
            buzzer: None,
            model: None,
        };
        let mut groups: Vec<Keys> = Vec::new();
        let mut i = 0;
        while i + 2 <= body.len() {
            let (tag, n) = (body[i], body[i + 1] as usize);
            let v = body.get(i + 2..i + 2 + n).ok_or("A descriptor entry is cut short.")?;
            i += 2 + n;
            match tag {
                1 => d.name = String::from_utf8_lossy(v).into_owned(),
                2 if !v.is_empty() => d.role = v[0],
                3 if v.len() >= 2 => d.grid = (v[0], v[1]),
                4 if !v.is_empty() => groups.push(Keys::Direct(v.to_vec())),
                11 => d.layout = v.iter().map(|&b| (b >> 4, b & 15)).collect(),
                // A range this version does not know is left out rather than guessed at.
                12 if v.len() >= 2 && (1..=RANGE_SLUGS.len()).contains(&(v[0] as usize)) => d.model = Some(ModelTag { range: v[0] - 1, custom: v[1] & 1 != 0 }),
                5 if v.len() >= 3 => {
                    let (nr, nc) = (v[1] as usize, v[2] as usize);
                    let pins = v.get(3..3 + nr + nc).ok_or("The matrix pin list is cut short.")?;
                    groups.push(Keys::Matrix { diode: v[0], rows: pins[..nr].to_vec(), cols: pins[nr..].to_vec() });
                }
                6 if v.len() >= 4 => d.encoders.push(Encoder { a: v[0], b: v[1], button: v[2], reverse: v[3] & 1 != 0, half_steps: v[3] & 2 != 0 }),
                7 if v.len() >= 2 => d.sliders.push(Slider { pin: v[0], invert: v[1] & 1 != 0 }),
                8 if v.len() >= 2 => {
                    d.pages = v[0];
                    d.indicator = match v[1] {
                        1 if v.len() >= 3 => {
                            let flags = v[v.len() - 1];
                            Indicator::Leds { pins: v[2..v.len() - 1].to_vec(), active_low: flags & 1 != 0, fill: flags & 2 != 0 }
                        }
                        2 if v.len() >= 4 => Indicator::Strip { pin: v[2], count: v[3], fill: v.get(4).is_some_and(|f| f & 2 != 0) },
                        3 => Indicator::Screen,
                        _ => Indicator::None,
                    };
                }
                9 if !v.is_empty() => {
                    let sc = parse_screen(v);
                    if d.screen.is_none() {
                        d.screen = Some(sc);
                    } else if d.more_screens.len() < 3 {
                        d.more_screens.push(sc);
                    }
                }
                10 if v.len() >= 2 => d.buzzer = Some(Buzzer { pin: v[0], beep_on_page: v[1] & 1 != 0, sounds: v[1] & 2 != 0 }),
                _ => {} // unknown tag: skip, never fail
            }
        }
        let mut groups = groups.into_iter();
        if let Some(first) = groups.next() {
            d.keys = first;
        }
        d.more_keys = groups.collect();
        Ok(d)
    }

    /// Everything wrong or doubtful about this configuration for a chip, errors first.
    pub fn check(&self, chip: Chip, slots_available: Option<usize>) -> Vec<Problem> {
        let mut out = Vec::new();
        let mut err = |m: String| out.push(Problem { error: true, text: m });
        let mut used: Vec<(u8, &'static str)> = Vec::new();
        let mut claim = |pin: u8, what: &'static str, err: &mut dyn FnMut(String)| {
            if pin == NONE {
                return;
            }
            if !chip.pins().contains(&pin) {
                err(format!("Pin {} ({what}) does not exist on a {}.", chip.pin_name(pin), chip.name()));
            } else if let Some((_, other)) = used.iter().find(|(p, _)| *p == pin) {
                err(format!("Pin {} is used twice: {other} and {what}.", chip.pin_name(pin)));
            } else {
                used.push((pin, what));
            }
        };

        for group in self.groups() {
            match group {
                Keys::Direct(p) => p.iter().for_each(|&x| claim(x, "a key", &mut err)),
                Keys::Matrix { rows, cols, .. } => {
                    rows.iter().for_each(|&x| claim(x, "a matrix row", &mut err));
                    cols.iter().for_each(|&x| claim(x, "a matrix column", &mut err));
                    if rows.is_empty() || cols.is_empty() {
                        err("A matrix needs at least one row and one column.".into());
                    }
                }
            }
        }
        let keys = self.grid_keys();
        // A media display has no keys of its own: its encoders (and their buttons) are its inputs. A deck of
        // sliders needs none either (firmware 2.4).
        if keys == 0 && self.sliders.is_empty() && !(self.role == ROLE_DISPLAY && !self.encoders.is_empty()) {
            err("Add at least one key.".into());
        }
        if self.more_keys.len() >= 4 {
            err("A device has at most 4 button groups.".into());
        }
        let cells = self.grid.0 as usize * self.grid.1 as usize;
        if self.layout.is_empty() && self.more_keys.is_empty() {
            match &self.keys {
                Keys::Direct(p) if cells != p.len() => err(format!("The grid {}x{} does not match {} keys.", self.grid.0, self.grid.1, p.len())),
                Keys::Matrix { rows, cols, .. } if self.grid != (rows.len() as u8, cols.len() as u8) => err("The grid size must equal the matrix size.".into()),
                _ => {}
            }
        } else {
            let mut seen = std::collections::HashSet::new();
            if self.layout.len() != keys || self.layout.iter().any(|&(r, c)| r >= self.grid.0 || c >= self.grid.1 || !seen.insert((r, c))) {
                err("Every key needs its own place in the layout.".into());
            }
        }
        for e in &self.encoders {
            claim(e.a, "an encoder", &mut err);
            claim(e.b, "an encoder", &mut err);
            claim(e.button, "an encoder button", &mut err);
            if e.a == NONE || e.b == NONE {
                err("An encoder needs both pins A and B.".into());
            }
        }
        for s in &self.sliders {
            claim(s.pin, "a slider", &mut err);
            if s.pin != NONE && !chip.analog_pins().contains(&s.pin) {
                err(format!("Pin {} cannot read a slider; use one of {}.", chip.pin_name(s.pin), chip.analog_names()));
            }
        }
        if !(1..=8).contains(&self.pages) {
            err("Pages must be between 1 and 8.".into());
        }
        match &self.indicator {
            Indicator::Leds { pins, .. } => {
                pins.iter().for_each(|&x| claim(x, "a page LED", &mut err));
                if pins.len() != self.pages as usize {
                    err(format!("Page LEDs need one pin per page ({} pages, {} pins).", self.pages, pins.len()));
                }
            }
            Indicator::Strip { pin, count, .. } => {
                claim(*pin, "the LED strip", &mut err);
                if (*count as usize) < self.pages as usize {
                    err("The LED strip needs at least one pixel per page.".into());
                }
            }
            Indicator::Screen if self.screen.is_none() => err("Page indicator is the screen, but no screen is configured.".into()),
            _ => {}
        }
        if !self.more_screens.is_empty() && 1 + self.more_screens.len() > chip.max_screens() {
            err(format!("A {} drives at most {} screens.", chip.name(), chip.max_screens()));
        }
        // The first screen of an I2C bus claims its pins; a second one on the same pins only needs its own address.
        let mut i2c_seen: Vec<(u8, u8, u8)> = Vec::new();
        for (n, scr) in self.screens().into_iter().enumerate() {
            let first = n == 0;
            match scr {
                Screen::Oled { addr, sda, scl, .. } | Screen::CharI2c { addr, sda, scl, .. } => {
                    let (sda, scl) = match chip.fixed_i2c() {
                        Some(p) => p,
                        // Left unset, the Pico uses its default pair.
                        None if *sda == NONE && *scl == NONE => chip.default_i2c(),
                        None => (*sda, *scl),
                    };
                    if chip.fixed_i2c().is_none() && !chip.i2c_pair_ok(sda, scl) {
                        err(format!(
                            "{} and {} are not a hardware I2C pair (SCL must be the pin after SDA, for example GP4 and GP5).",
                            chip.pin_name(sda),
                            chip.pin_name(scl)
                        ));
                    }
                    if i2c_seen.iter().any(|&(a, b, ad)| a == sda && b == scl && ad == *addr) {
                        err(format!("Two screens on the same I2C pins need different addresses (both use 0x{:02X}).", addr));
                    }
                    if !i2c_seen.iter().any(|&(a, b, _)| a == sda && b == scl) {
                        if chip.fixed_i2c().is_none() && i2c_seen.iter().any(|&(a, _, _)| chip.i2c_bus(a) == chip.i2c_bus(sda)) {
                            err(format!("{} and an earlier screen's pins are on the same hardware I2C bus; use a pair on the other bus.", chip.pin_name(sda)));
                        }
                        claim(sda, if first { "the screen's SDA" } else { "another screen's SDA" }, &mut err);
                        claim(scl, if first { "the screen's SCL" } else { "another screen's SCL" }, &mut err);
                    }
                    i2c_seen.push((sda, scl, *addr));
                }
                Screen::CharParallel { rs, en, data, .. } => {
                    claim(*rs, if first { "the LCD RS" } else { "another LCD's RS" }, &mut err);
                    claim(*en, if first { "the LCD EN" } else { "another LCD's EN" }, &mut err);
                    data.iter().for_each(|&x| claim(x, if first { "an LCD data line" } else { "another LCD's data line" }, &mut err));
                }
                Screen::Tft { cs, dc, rst, backlight, width, height, .. } => {
                    let spi = chip.spi_pins();
                    if spi.is_empty() {
                        err(format!("A {} cannot drive an SPI screen.", chip.name()));
                    }
                    // Screens on one SPI bus share its clock and data pins and need their own CS.
                    if first {
                        spi.iter().for_each(|&x| claim(x, "the screen's SPI clock or data", &mut err));
                    }
                    if *cs == NONE || *dc == NONE {
                        err("A TFT screen needs the CS and DC pins.".into());
                    }
                    if !(64..=480).contains(width) || !(64..=480).contains(height) {
                        err("The TFT size must be between 64 and 480 pixels.".into());
                    }
                    claim(*cs, if first { "the TFT CS" } else { "another TFT's CS" }, &mut err);
                    claim(*dc, if first { "the TFT DC" } else { "another TFT's DC" }, &mut err);
                    claim(*rst, if first { "the TFT reset" } else { "another TFT's reset" }, &mut err);
                    claim(*backlight, if first { "the TFT backlight" } else { "another TFT's backlight" }, &mut err);
                }
                Screen::Other { .. } => {}
            }
        }
        if let Some(b) = &self.buzzer {
            claim(b.pin, "the buzzer", &mut err);
        }
        if self.grid_keys() > 64 {
            err("A device has at most 64 keys.".into());
        }
        if let Keys::Matrix { rows, cols, .. } = &self.keys {
            if rows.len() + cols.len() > chip.max_matrix_lines() {
                err(format!("A matrix can use at most {} row and column pins on a {}.", chip.max_matrix_lines(), chip.name()));
            }
        }
        if self.encoders.len() > 8 {
            err("A device has at most 8 encoders.".into());
        }
        if self.sliders.len() > chip.analog_pins().len() {
            err(format!("A {} has only {} slider pins.", chip.name(), chip.analog_pins().len()));
        }
        if let Indicator::Strip { count, .. } = &self.indicator {
            if *count as usize > chip.max_strip() {
                err(format!("The LED strip is limited to {} pixels on a {}.", chip.max_strip(), chip.name()));
            }
        }
        let slots_available = slots_available.or(Some(chip.slot_capacity()));
        if let Some(avail) = slots_available {
            if self.slots_needed() > avail {
                err(format!(
                    "{} pages of {} inputs need {} stored actions but this board holds {}. Use fewer pages.",
                    self.pages,
                    self.inputs_per_page(),
                    self.slots_needed(),
                    avail
                ));
            }
        }
        match self.to_bytes() {
            Ok(_) => {}
            Err(e) => out.push(Problem { error: true, text: e }),
        }

        if self.role == ROLE_DISPLAY && self.encoders.is_empty() {
            out.push(Problem { error: true, text: "A Media Display needs at least one rotary encoder to navigate it.".into() });
        }

        // Warnings come after the errors.
        if self.role & ROLE_DISPLAY != 0 && self.screen.is_none() {
            out.push(Problem { error: false, text: "A Media Display needs a screen to show anything.".into() });
        }
        if self.groups().any(|g| matches!(g, Keys::Matrix { diode: 0, .. })) {
            out.push(Problem { error: false, text: "A matrix without diodes ghosts when several keys are held.".into() });
        }
        if self.pages > 1 && matches!(self.indicator, Indicator::None) {
            out.push(Problem { error: false, text: "With several pages and no indicator you cannot see which page is active.".into() });
        }
        out.sort_by_key(|p| !p.error);
        out
    }
}

fn parse_screen(v: &[u8]) -> Screen {
    let kind = v[0];
    let p = &v[1..];
    let get = |i: usize| p.get(i).copied().unwrap_or(NONE);
    match kind {
        1..=3 if p.len() >= 3 => Screen::Oled { kind, addr: p[0], sda: p[1], scl: p[2], flip: p.get(3).is_some_and(|f| f & 1 != 0) },
        4 if p.len() >= 5 => Screen::CharI2c { addr: p[0], cols: p[1], rows: p[2], sda: p[3], scl: p[4] },
        5 if p.len() >= 8 => Screen::CharParallel { cols: p[0], rows: p[1], rs: p[2], en: p[3], data: [p[4], p[5], p[6], p[7]] },
        6..=8 if p.len() >= 9 => Screen::Tft {
            kind,
            width: u16::from_le_bytes([p[0], p[1]]),
            height: u16::from_le_bytes([p[2], p[3]]),
            cs: get(4),
            dc: get(5),
            rst: get(6),
            backlight: get(7),
            rotation: get(8),
        },
        _ => Screen::Other { kind, data: p.to_vec() },
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub error: bool,
    pub text: String,
}

/// Total length of a descriptor blob (header included), once its first 4 bytes are known.
pub fn blob_len(b: &[u8]) -> Option<usize> {
    (b.len() >= 4 && &b[0..2] == b"OD").then(|| 4 + b[3] as usize)
}

/// CRC-8 (polynomial 0x07, initial 0) over the whole blob, as `CC` expects.
pub fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
        }
    }
    crc
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    ProMicro,
    Pico,
}

impl Chip {
    /// From the hello `chip=` token.
    pub fn from_name(s: &str) -> Option<Chip> {
        match s {
            "atmega32u4" => Some(Chip::ProMicro),
            "rp2040" | "rp2350" => Some(Chip::Pico),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Chip::ProMicro => "Pro Micro",
            Chip::Pico => "Pico",
        }
    }

    /// Pin numbers a descriptor may use on this board.
    pub fn pins(&self) -> Vec<u8> {
        match self {
            Chip::ProMicro => vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 14, 15, 16, 18, 19, 20, 21],
            Chip::Pico => (0..=22).chain(26..=28).collect(),
        }
    }

    pub fn analog_pins(&self) -> Vec<u8> {
        match self {
            // A0 to A3, then the digital pins that are also analog inputs (firmware 2.3).
            Chip::ProMicro => vec![18, 19, 20, 21, 4, 6, 8, 9, 10],
            Chip::Pico => vec![26, 27, 28],
        }
    }

    /// The I2C pins when they are fixed in hardware.
    pub fn fixed_i2c(&self) -> Option<(u8, u8)> {
        match self {
            Chip::ProMicro => Some((2, 3)),
            Chip::Pico => None,
        }
    }

    /// Actions the firmware can store in total.
    pub fn slot_capacity(&self) -> usize {
        match self {
            Chip::ProMicro => 34,
            Chip::Pico => 256,
        }
    }

    /// Most pixels a WS2812 page strip can have.
    pub fn max_strip(&self) -> usize {
        match self {
            Chip::ProMicro => 16,
            Chip::Pico => 64,
        }
    }

    /// Most row plus column pins of a key matrix.
    pub fn max_matrix_lines(&self) -> usize {
        match self {
            Chip::ProMicro => 18,
            Chip::Pico => 26,
        }
    }

    /// Fixed SPI clock and data pins used by a TFT screen (none: not supported).
    pub fn spi_pins(&self) -> Vec<u8> {
        match self {
            Chip::ProMicro => vec![],
            Chip::Pico => vec![18, 19],
        }
    }

    /// SDA and SCL when a configurable I2C chip is left unset.
    pub fn default_i2c(&self) -> (u8, u8) {
        match self {
            Chip::ProMicro => (2, 3),
            Chip::Pico => (4, 5),
        }
    }

    /// Most screens one board drives (v2.2).
    pub fn max_screens(&self) -> usize {
        match self {
            Chip::ProMicro => 2,
            Chip::Pico => 4,
        }
    }

    /// The hardware I2C bus of an SDA pin: the Pico has two, GP0/4/8/12/16/20 on `i2c0` and GP2/6/10/14/18/26 on `i2c1`.
    pub fn i2c_bus(&self, sda: u8) -> u8 {
        match self {
            Chip::ProMicro => 0,
            Chip::Pico => (sda / 2) % 2,
        }
    }

    /// Whether two pins form a hardware I2C pair (SCL is the pin after SDA).
    pub fn i2c_pair_ok(&self, sda: u8, scl: u8) -> bool {
        match self {
            Chip::ProMicro => (sda, scl) == (2, 3),
            Chip::Pico => matches!(sda, 0 | 2 | 4 | 6 | 8 | 10 | 12 | 14 | 16 | 18 | 20 | 26) && scl == sda + 1,
        }
    }

    /// The label printed on the board.
    pub fn pin_name(&self, pin: u8) -> String {
        match (self, pin) {
            (_, NONE) => "none".into(),
            (Chip::ProMicro, 18..=21) => format!("A{}", pin - 18),
            (Chip::ProMicro, _) => pin.to_string(),
            (Chip::Pico, _) => format!("GP{pin}"),
        }
    }

    fn analog_names(&self) -> String {
        self.analog_pins().iter().map(|&p| self.pin_name(p)).collect::<Vec<_>>().join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rich() -> Descriptor {
        Descriptor {
            name: "Desk".into(),
            role: ROLE_DECK | ROLE_DISPLAY,
            grid: (2, 3),
            keys: Keys::Matrix { diode: 1, rows: vec![4, 5], cols: vec![6, 7, 8] },
            encoders: vec![
                Encoder { a: 9, b: 10, button: 14, reverse: false, half_steps: false },
                Encoder { a: 15, b: 16, button: NONE, reverse: true, half_steps: true },
            ],
            sliders: vec![Slider { pin: 18, invert: true }],
            pages: 3,
            indicator: Indicator::Leds { pins: vec![19, 20, 21], active_low: true, fill: true },
            screen: Some(Screen::Oled { kind: 1, addr: 0x3C, sda: 2, scl: 3, flip: false }),
            more_screens: vec![],
            more_keys: vec![],
            layout: vec![],
            buzzer: Some(Buzzer { pin: 0, beep_on_page: true, sounds: true }),
            model: None,
        }
    }

    #[test]
    fn button_groups_and_a_layout_round_trip() {
        let mut d = Descriptor::factory_promicro();
        d.keys = Keys::Matrix { diode: 1, rows: vec![4, 5], cols: vec![6, 7, 8] };
        d.more_keys = vec![Keys::Direct(vec![9, 10])];
        d.layout = vec![(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 4), (1, 4)];
        d.grid = (2, 5);
        let back = Descriptor::from_bytes(&d.to_bytes().unwrap()).unwrap();
        assert_eq!(back, d);
        assert_eq!(back.grid_keys(), 8);
        assert!(d.check(Chip::ProMicro, None).iter().all(|p| !p.error), "{:?}", d.check(Chip::ProMicro, None));
        assert!(d.needs_groups_firmware(Chip::ProMicro));
        d.layout[7] = (0, 0);
        assert!(d.check(Chip::ProMicro, None).iter().any(|p| p.text.contains("own place")));
    }

    #[test]
    fn round_trip() {
        let d = rich();
        let bytes = d.to_bytes().unwrap();
        assert_eq!(Descriptor::from_bytes(&bytes).unwrap(), d);
        let f = Descriptor::factory_promicro();
        assert_eq!(Descriptor::from_bytes(&f.to_bytes().unwrap()).unwrap(), f);
    }

    #[test]
    fn every_screen_kind_round_trips() {
        let screens = [
            Screen::Oled { kind: 2, addr: 0x3D, sda: 4, scl: 5, flip: false },
            Screen::Oled { kind: 3, addr: 0x3C, sda: 4, scl: 5, flip: false },
            Screen::CharI2c { addr: 0x27, cols: 20, rows: 4, sda: 4, scl: 5 },
            Screen::CharParallel { cols: 16, rows: 2, rs: 6, en: 7, data: [8, 9, 10, 11] },
            Screen::Tft { kind: 6, width: 240, height: 320, cs: 17, dc: 16, rst: 20, backlight: 21, rotation: 1 },
            Screen::Other { kind: 99, data: vec![1, 2, 3] },
        ];
        for s in screens {
            let mut d = Descriptor::factory_promicro();
            d.screen = Some(s.clone());
            assert_eq!(Descriptor::from_bytes(&d.to_bytes().unwrap()).unwrap().screen, Some(s));
        }
    }

    #[test]
    fn unknown_tags_are_skipped() {
        let mut b = Descriptor::factory_promicro().to_bytes().unwrap();
        b.extend_from_slice(&[200, 3, 1, 2, 3]);
        b[3] += 5;
        assert_eq!(Descriptor::from_bytes(&b).unwrap(), Descriptor::factory_promicro());
    }

    #[test]
    fn fill_and_sound_flags_round_trip_and_stay_compatible() {
        // Fill is bit 1 of the LED flags byte; active low stays bit 0.
        for (low, fill, flags) in [(false, false, 0u8), (true, false, 1), (false, true, 2), (true, true, 3)] {
            let mut d = Descriptor::factory_promicro();
            d.pages = 3;
            d.indicator = Indicator::Leds { pins: vec![18, 19, 20], active_low: low, fill };
            let b = d.to_bytes().unwrap();
            let tag8 = b.windows(2).position(|w| w == [8, 6]).expect("pages tag");
            assert_eq!(b[tag8 + 2 + 5], flags, "flags byte");
            assert_eq!(Descriptor::from_bytes(&b).unwrap().indicator, Indicator::Leds { pins: vec![18, 19, 20], active_low: low, fill });
        }
        // A strip without fill is written exactly as before (no flags byte); with fill it has one.
        let mut d = Descriptor::factory_promicro();
        d.pages = 4;
        d.indicator = Indicator::Strip { pin: 21, count: 8, fill: false };
        let plain = d.to_bytes().unwrap();
        d.indicator = Indicator::Strip { pin: 21, count: 8, fill: true };
        let filled = d.to_bytes().unwrap();
        assert_eq!(filled.len(), plain.len() + 1);
        assert_eq!(Descriptor::from_bytes(&plain).unwrap().indicator, Indicator::Strip { pin: 21, count: 8, fill: false });
        assert_eq!(Descriptor::from_bytes(&filled).unwrap().indicator, Indicator::Strip { pin: 21, count: 8, fill: true });
        // Buzzer: bit 0 click, bit 1 UI sounds.
        for (click, sounds, flags) in [(false, false, 0u8), (true, false, 1), (false, true, 2), (true, true, 3)] {
            d.buzzer = Some(Buzzer { pin: 20, beep_on_page: click, sounds });
            let b = d.to_bytes().unwrap();
            let t = b.windows(2).position(|w| w == [10, 2]).unwrap();
            assert_eq!(b[t + 3], flags);
            assert_eq!(Descriptor::from_bytes(&b).unwrap().buzzer, Some(Buzzer { pin: 20, beep_on_page: click, sounds }));
        }
    }

    #[test]
    fn a_media_display_needs_encoders_not_keys() {
        let display = |encoders: Vec<Encoder>| Descriptor {
            name: "Panel".into(),
            role: ROLE_DISPLAY,
            grid: (0, 0),
            keys: Keys::Direct(vec![]),
            encoders,
            sliders: vec![],
            pages: 1,
            indicator: Indicator::None,
            screen: Some(Screen::Oled { kind: 1, addr: 0x3C, sda: 4, scl: 5, flip: false }),
            more_screens: vec![],
            more_keys: vec![],
            layout: vec![],
            buzzer: None,
            model: None,
        };
        let enc = |a, b, btn| Encoder { a, b, button: btn, reverse: false, half_steps: false };
        // One encoder with a button is enough; two is the comfortable layout.
        let one = display(vec![enc(6, 7, 8)]);
        assert!(one.check(Chip::Pico, None).is_empty(), "{:?}", one.check(Chip::Pico, None));
        assert_eq!((one.grid_keys(), one.key_count(), one.inputs_per_page()), (0, 1, 3));
        let two = display(vec![enc(6, 7, 8), enc(9, 10, 11)]);
        assert!(two.check(Chip::Pico, None).is_empty());
        assert_eq!(two.key_count(), 2);
        // It survives the wire format.
        assert_eq!(Descriptor::from_bytes(&two.to_bytes().unwrap()).unwrap(), two);
        // Without an encoder there is nothing to navigate with.
        let none = display(vec![]);
        assert!(none.check(Chip::Pico, None).iter().any(|p| p.error && p.text.contains("encoder")));
        // The same empty key list is an error for a deck, and fine for "both" only with keys.
        let mut deck = display(vec![enc(6, 7, 8)]);
        deck.role = ROLE_DECK;
        assert!(deck.check(Chip::Pico, None).iter().any(|p| p.error && p.text.contains("at least one key")));
        let mut both = display(vec![enc(6, 7, 8)]);
        both.role = ROLE_DECK | ROLE_DISPLAY;
        assert!(both.check(Chip::Pico, None).iter().any(|p| p.error && p.text.contains("at least one key")));
        // A display without a screen is only a warning.
        let mut blind = display(vec![enc(6, 7, 8)]);
        blind.screen = None;
        let p = blind.check(Chip::Pico, None);
        assert!(p.iter().any(|x| !x.error && x.text.contains("screen")));
        assert!(!p.iter().any(|x| x.error));
    }

    #[test]
    fn counts() {
        let d = rich();
        assert_eq!(d.grid_keys(), 6);
        assert_eq!(d.key_count(), 7); // one encoder has a button
        assert_eq!(d.inputs_per_page(), 11);
        assert_eq!(d.slots_needed(), 33);
    }

    #[test]
    fn blob_len_reads_the_header() {
        assert_eq!(blob_len(&[]), None);
        assert_eq!(blob_len(b"OD"), None);
        assert_eq!(blob_len(&[b'O', b'D', 1, 28, 0]), Some(32));
        assert_eq!(blob_len(&[b'X', b'D', 1, 28]), None);
        let f = Descriptor::factory_promicro().to_bytes().unwrap();
        assert_eq!(blob_len(&f), Some(f.len()));
    }

    #[test]
    fn the_pro_micro_factory_descriptor_is_what_the_firmware_tests_expect() {
        // The Pro Micro firmware's tests (firmware/promicro/tests/descriptor.py) hold these same bytes.
        let bytes = Descriptor::factory_promicro().to_bytes().unwrap();
        let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
        assert_eq!(hex, "4F44012601084F70656E4465736B02010103020305040F02030405060708090A100E0F12131408020100");
        assert_eq!(crc8(&bytes), 112);
    }

    #[test]
    fn crc_matches_the_standard_check_value() {
        assert_eq!(crc8(b"123456789"), 0xF4);
    }

    #[test]
    fn factory_is_valid_on_the_pro_micro() {
        assert!(Descriptor::factory_promicro().check(Chip::ProMicro, Some(34)).is_empty());
    }

    #[test]
    fn finds_duplicate_and_illegal_pins() {
        let mut d = Descriptor::factory_promicro();
        d.keys = Keys::Direct(vec![2, 2, 99]);
        d.grid = (1, 3);
        let p = d.check(Chip::ProMicro, None);
        assert!(p.iter().any(|x| x.error && x.text.contains("used twice")));
        assert!(p.iter().any(|x| x.error && x.text.contains("does not exist")));
    }

    #[test]
    fn capacity_is_checked() {
        let mut d = Descriptor::factory_promicro();
        d.pages = 3;
        d.indicator = Indicator::Leds { pins: vec![21], active_low: false, fill: false };
        let p = d.check(Chip::ProMicro, Some(34));
        assert!(p.iter().any(|x| x.error && x.text.contains("stored actions")));
        assert!(p.iter().any(|x| x.error && x.text.contains("one pin per page")));
    }

    #[test]
    fn sliders_need_analog_pins_and_i2c_pins_are_reserved() {
        let mut d = Descriptor::factory_promicro();
        d.sliders = vec![Slider { pin: 5, invert: false }];
        d.screen = Some(Screen::Oled { kind: 1, addr: 0x3C, sda: 2, scl: 3, flip: false });
        let p = d.check(Chip::ProMicro, None);
        assert!(p.iter().any(|x| x.text.contains("cannot read a slider")));
        // The factory deck uses pins 2 and 3 for keys, so the fixed I2C pins collide.
        assert!(p.iter().any(|x| x.text.contains("used twice")));
    }

    #[test]
    fn warnings_follow_errors() {
        let mut d = Descriptor::factory_promicro();
        d.keys = Keys::Matrix { diode: 0, rows: vec![4, 5], cols: vec![6, 7, 8] };
        d.grid = (2, 3);
        d.pages = 2;
        let p = d.check(Chip::ProMicro, None);
        assert_eq!(p.len(), 2);
        assert!(p.iter().all(|x| !x.error));
    }

    #[test]
    fn pico_i2c_must_be_a_hardware_pair() {
        let mut d = Descriptor::factory_promicro();
        d.keys = Keys::Direct(vec![6, 7]);
        d.grid = (1, 2);
        d.screen = Some(Screen::Oled { kind: 1, addr: 0x3C, sda: 4, scl: 5, flip: false });
        assert!(d.check(Chip::Pico, None).is_empty());
        d.screen = Some(Screen::Oled { kind: 1, addr: 0x3C, sda: 4, scl: 6, flip: false });
        assert!(d.check(Chip::Pico, None).iter().any(|p| p.text.contains("hardware I2C pair")));
        // Unset pins mean GP4/GP5, so a key on GP4 collides.
        d.screen = Some(Screen::Oled { kind: 1, addr: 0x3C, sda: NONE, scl: NONE, flip: false });
        d.keys = Keys::Direct(vec![4]);
        d.grid = (1, 1);
        assert!(d.check(Chip::Pico, None).iter().any(|p| p.text.contains("used twice")));
    }

    #[test]
    fn more_than_one_screen_round_trips_and_keeps_the_old_layout_for_one() {
        let mut d = Descriptor::factory_promicro();
        d.screen = Some(Screen::Oled { kind: 1, addr: 0x3C, sda: 2, scl: 3, flip: false });
        let one = d.to_bytes().unwrap();
        d.more_screens = vec![Screen::Oled { kind: 1, addr: 0x3D, sda: 2, scl: 3, flip: false }, Screen::CharI2c { addr: 0x27, cols: 20, rows: 4, sda: 2, scl: 3 }];
        let three = d.to_bytes().unwrap();
        let back = Descriptor::from_bytes(&three).unwrap();
        assert_eq!(back.screens().len(), 3);
        assert_eq!(back, d);
        assert_eq!(back.more_screens[0], Screen::Oled { kind: 1, addr: 0x3D, sda: 2, scl: 3, flip: false });
        // Each screen is its own tag 9, so the bytes of a one screen device are exactly what they were.
        assert!(three.len() > one.len());
        assert_eq!(Descriptor::from_bytes(&one).unwrap().more_screens, vec![]);
        // More than three extra screens in a file are not kept.
        let mut many = d.clone();
        many.more_screens = vec![Screen::Oled { kind: 1, addr: 0x3D, sda: 2, scl: 3, flip: false }; 6];
        assert_eq!(Descriptor::from_bytes(&many.to_bytes().unwrap()).unwrap().more_screens.len(), 3);
    }

    #[test]
    fn several_screens_follow_the_bus_and_pin_rules() {
        let oled = |addr, sda, scl| Screen::Oled { kind: 1, addr, sda, scl, flip: false };
        let mut d = Descriptor::factory_promicro();
        d.keys = Keys::Direct(vec![4]);
        d.grid = (1, 1);
        // A Pro Micro has one I2C bus: two screens work with different addresses...
        d.screen = Some(oled(0x3C, 2, 3));
        d.more_screens = vec![oled(0x3D, 2, 3)];
        assert!(d.check(Chip::ProMicro, None).iter().all(|p| !p.error), "{:?}", d.check(Chip::ProMicro, None));
        // ...not with the same one, and not three of them.
        d.more_screens = vec![oled(0x3C, 2, 3)];
        assert!(d.check(Chip::ProMicro, None).iter().any(|p| p.text.contains("different addresses")));
        d.more_screens = vec![oled(0x3D, 2, 3), oled(0x3F, 2, 3)];
        assert!(d.check(Chip::ProMicro, None).iter().any(|p| p.text.contains("at most 2 screens")));

        // A Pico has two buses: GP4/5 is i2c0, GP6/7 is i2c1, GP8/9 is i2c0 again.
        d.keys = Keys::Direct(vec![0]);
        d.screen = Some(oled(0x3C, 4, 5));
        d.more_screens = vec![oled(0x3C, 6, 7)];
        assert!(d.check(Chip::Pico, None).iter().all(|p| !p.error), "same address on different buses is fine");
        d.more_screens = vec![oled(0x3D, 8, 9)];
        assert!(d.check(Chip::Pico, None).iter().any(|p| p.text.contains("same hardware I2C bus")));
        // Sharing one pair needs different addresses and claims the pins once.
        d.more_screens = vec![oled(0x3D, 4, 5)];
        assert!(d.check(Chip::Pico, None).iter().all(|p| !p.error));
        // Another screen's pins may not be used by a key.
        d.more_screens = vec![oled(0x3C, 6, 7)];
        d.keys = Keys::Direct(vec![6]);
        assert!(d.check(Chip::Pico, None).iter().any(|p| p.text.contains("used twice")));
        // Parallel LCDs need pins of their own too.
        d.keys = Keys::Direct(vec![0]);
        let lcd = |rs, en| Screen::CharParallel { cols: 16, rows: 2, rs, en, data: [10, 11, 12, 13] };
        d.screen = Some(lcd(8, 9));
        d.more_screens = vec![lcd(14, 15)];
        assert!(d.check(Chip::Pico, None).iter().any(|p| p.text.contains("used twice")), "the data lines clash");
        d.more_screens = vec![Screen::CharParallel { cols: 16, rows: 2, rs: 14, en: 15, data: [16, 17, 20, 21] }];
        assert!(d.check(Chip::Pico, None).iter().all(|p| !p.error), "{:?}", d.check(Chip::Pico, None));
    }

    #[test]
    fn tft_claims_the_spi_pins_and_needs_cs_dc() {
        let mut d = Descriptor::factory_promicro();
        d.keys = Keys::Direct(vec![18]);
        d.grid = (1, 1);
        d.screen = Some(Screen::Tft { kind: 6, width: 240, height: 240, cs: 17, dc: 16, rst: 20, backlight: NONE, rotation: 0 });
        assert!(d.check(Chip::Pico, None).iter().any(|p| p.text.contains("used twice")));
        d.keys = Keys::Direct(vec![0]);
        assert!(d.check(Chip::Pico, None).is_empty());
        d.screen = Some(Screen::Tft { kind: 6, width: 10, height: 240, cs: NONE, dc: 16, rst: NONE, backlight: NONE, rotation: 0 });
        let p = d.check(Chip::Pico, None);
        assert!(p.iter().any(|x| x.text.contains("CS and DC")));
        assert!(p.iter().any(|x| x.text.contains("between 64 and 480")));
        // A Pro Micro has no SPI screen support.
        assert!(d.check(Chip::ProMicro, None).iter().any(|x| x.text.contains("cannot drive an SPI")));
    }

    #[test]
    fn the_model_tag_round_trips_and_an_unknown_range_is_left_out() {
        let mut d = Descriptor::factory_promicro();
        let plain = d.to_bytes().unwrap();
        d.model = Some(ModelTag { range: 4, custom: true });
        let tagged = d.to_bytes().unwrap();
        assert_eq!(tagged.len(), plain.len() + 4);
        assert_eq!(Descriptor::from_bytes(&tagged).unwrap().model, d.model);
        assert_eq!(Descriptor::from_bytes(&plain).unwrap().model, None);
        d.model = Some(ModelTag { range: 40, custom: false });
        assert_eq!(Descriptor::from_bytes(&d.to_bytes().unwrap()).unwrap().model, None);
    }

    #[test]
    fn chip_limits() {
        let mut d = Descriptor::factory_promicro();
        d.pages = 4;
        d.indicator = Indicator::Strip { pin: 21, count: 40, fill: false };
        let p = d.check(Chip::ProMicro, None);
        assert!(p.iter().any(|x| x.text.contains("limited to 16 pixels")));
        assert!(p.iter().any(|x| x.text.contains("stored actions"))); // 60 > 34, no explicit slots given
        // The same thing is fine on a Pico where the strip is not too long and 60 <= 256.
        d.keys = Keys::Direct((0..15).collect());
        d.indicator = Indicator::Strip { pin: 21, count: 40, fill: false };
        assert!(d.check(Chip::Pico, None).is_empty());
    }

    #[test]
    fn pico_pins() {
        let mut d = Descriptor::factory_promicro();
        d.keys = Keys::Direct(vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]);
        assert!(d.check(Chip::Pico, None).is_empty());
        d.keys = Keys::Direct(vec![23]);
        d.grid = (1, 1);
        assert!(d.check(Chip::Pico, None).iter().any(|x| x.error));
    }
}
