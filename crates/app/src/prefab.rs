//! The OpenDesk deck models as ready made shapes, and working out a home built one's wiring from having each control
//! pressed, turned or moved. The models have no fixed pinout: the board reports what it sees (the setup firmware's
//! `PB`), a pin connected to ground, one pin pulling another low (a key in a matrix), or an analog reading that moved.

use opendesk_device::descriptor::{Chip, Descriptor, Encoder, Indicator, Keys, ModelTag, Screen, Slider, NONE, ROLE_DECK, ROLE_DISPLAY};

/// A family of decks. Each has an M model (Pro Micro) and a P model (Pico).
pub struct Range {
    pub name: &'static str,
    pub detail: &'static str,
}

pub const RANGES: &[Range] = &[
    Range { name: "Classic", detail: "15 MX keys, two knobs and a screen" },
    Range { name: "Live", detail: "Four knobs, slide pots and a screen" },
    Range { name: "Live Lite", detail: "Live without the screen" },
    Range { name: "Mix", detail: "A block of slide pots" },
    Range { name: "Nano", detail: "Six MX keys" },
];

pub struct Prefab {
    /// Which of `RANGES` it belongs to.
    pub range: usize,
    pub name: &'static str,
    pub detail: &'static str,
    /// The name written to the board (20 characters at most).
    pub board_name: &'static str,
    pub chip: Chip,
    pub rows: u8,
    pub cols: u8,
    pub encoders: usize,
    pub sliders: usize,
    /// An SSD1306 128x64 on the board's usual I2C pins.
    pub screen: bool,
    /// Which of the window's pictures shows it (see `renders` in main.slint).
    pub render: usize,
}

#[rustfmt::skip]
pub const PREFABS: &[Prefab] = &[
    Prefab { range: 0, name: "Classic M", detail: "Pro Micro. 15 MX keys (5 x 3), 2 knobs, screen.", board_name: "OpenDesk Classic", chip: Chip::ProMicro, rows: 3, cols: 5, encoders: 2, sliders: 0, screen: true, render: 0 },
    Prefab { range: 0, name: "Classic P", detail: "Raspberry Pi Pico. 15 MX keys (5 x 3), 2 knobs, screen.", board_name: "OpenDesk Classic", chip: Chip::Pico, rows: 3, cols: 5, encoders: 2, sliders: 0, screen: true, render: 0 },
    Prefab { range: 1, name: "Live M", detail: "Pro Micro. 4 knobs, 4 slide pots, screen below the sliders. Uses every pin.", board_name: "OpenDesk Live", chip: Chip::ProMicro, rows: 0, cols: 0, encoders: 4, sliders: 4, screen: true, render: 1 },
    Prefab { range: 1, name: "Live P", detail: "Raspberry Pi Pico. 4 knobs, 3 slide pots, screen below the sliders.", board_name: "OpenDesk Live", chip: Chip::Pico, rows: 0, cols: 0, encoders: 4, sliders: 3, screen: true, render: 2 },
    Prefab { range: 2, name: "Live M Lite", detail: "Pro Micro. 4 knobs, 4 slide pots, no screen.", board_name: "OpenDesk Live Lite", chip: Chip::ProMicro, rows: 0, cols: 0, encoders: 4, sliders: 4, screen: false, render: 3 },
    Prefab { range: 2, name: "Live P Lite", detail: "Raspberry Pi Pico. 4 knobs, 3 slide pots, no screen.", board_name: "OpenDesk Live Lite", chip: Chip::Pico, rows: 0, cols: 0, encoders: 4, sliders: 3, screen: false, render: 4 },
    Prefab { range: 3, name: "Mix M", detail: "Pro Micro. 4 slide pots.", board_name: "OpenDesk Mix", chip: Chip::ProMicro, rows: 0, cols: 0, encoders: 0, sliders: 4, screen: false, render: 5 },
    Prefab { range: 3, name: "Mix P", detail: "Raspberry Pi Pico. 3 slide pots.", board_name: "OpenDesk Mix", chip: Chip::Pico, rows: 0, cols: 0, encoders: 0, sliders: 3, screen: false, render: 6 },
    Prefab { range: 4, name: "Nano M", detail: "Pro Micro. 6 MX keys (3 x 2).", board_name: "OpenDesk Nano", chip: Chip::ProMicro, rows: 2, cols: 3, encoders: 0, sliders: 0, screen: false, render: 7 },
    Prefab { range: 4, name: "Nano P", detail: "Raspberry Pi Pico. 6 MX keys (3 x 2).", board_name: "OpenDesk Nano", chip: Chip::Pico, rows: 2, cols: 3, encoders: 0, sliders: 0, screen: false, render: 8 },
];

/// The model of a range built on this chip.
pub fn model(range: u8, chip: Chip) -> Option<&'static Prefab> {
    PREFABS.iter().find(|p| p.range == range as usize && p.chip == chip)
}

/// The question mark shown for a board that is not a known model (see `Art.renders` in main.slint).
pub const UNKNOWN_RENDER: usize = 9;

/// The model a board or design is, when it says so and has nothing of its own added.
pub fn known(tag: Option<ModelTag>, chip: Option<Chip>) -> Option<&'static Prefab> {
    model(tag.filter(|t| !t.custom)?.range, chip?)
}

/// Which picture stands for it.
pub fn render_for(tag: Option<ModelTag>, chip: Option<Chip>) -> usize {
    known(tag, chip).map_or(UNKNOWN_RENDER, |p| p.render)
}

/// Marks a tagged setup Custom when it has more controls than its model, and as the model again when it does not.
pub fn retag(d: &mut Descriptor, chip: Chip) {
    let Some(tag) = d.model else { return };
    let custom = model(tag.range, chip).is_none_or(|p| {
        d.grid_keys() > p.keys() || d.encoders.len() > p.encoders || d.sliders.len() > p.sliders || d.screens().len() > usize::from(p.screen)
    });
    d.model = Some(ModelTag { custom, ..tag });
}

impl Prefab {
    /// The setup of this model with nothing wired yet: what its tag says.
    pub fn tag(&self) -> ModelTag {
        ModelTag { range: self.range as u8, custom: false }
    }

    /// Keys in the grid; knobs' push buttons are not counted.
    pub fn keys(&self) -> usize {
        self.rows as usize * self.cols as usize
    }

    /// Where key `i` sits.
    pub fn place(&self, i: usize) -> (u8, u8) {
        let cols = (self.cols as usize).max(1);
        ((i / cols) as u8, (i % cols) as u8)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Slider(usize),
    Key(usize),
    Turn(usize),
    Push(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Got {
    Skipped,
    Slider(u8),
    /// A key wired between a pin and ground.
    Ground(u8),
    /// A key in a matrix. `both`: it conducts both ways, so there is no diode.
    Pair { drive: u8, sense: u8, both: bool },
    Turn { a: u8, b: u8 },
    Push(u8),
}

pub struct Detect {
    pub prefab: &'static Prefab,
    pub steps: Vec<Step>,
    pub got: Vec<Got>,
    /// The first contact of a dial being turned.
    half: Option<u8>,
}

const GROUND: u8 = 255;

impl Detect {
    /// Sliders come first: the board must know which pins are analog before it looks for matrix keys.
    pub fn new(prefab: &'static Prefab) -> Detect {
        let mut steps: Vec<Step> = (0..prefab.sliders).map(Step::Slider).collect();
        steps.extend((0..prefab.keys()).map(Step::Key));
        for e in 0..prefab.encoders {
            steps.extend([Step::Turn(e), Step::Push(e)]);
        }
        Detect { prefab, steps, got: Vec::new(), half: None }
    }

    pub fn step(&self) -> Option<Step> {
        self.steps.get(self.got.len()).copied()
    }

    /// What the board should be looking for now: 1 ground and analog only, 2 also matrix keys, 0 nothing.
    pub fn mode(&self) -> u8 {
        match self.step() {
            None => 0,
            Some(Step::Slider(_)) => 1,
            Some(_) => 2,
        }
    }

    pub fn instruction(&self) -> String {
        match self.step() {
            None => "That is everything.".into(),
            Some(Step::Slider(i)) => format!("Move slider {} (counting from the left) from one end to the other and back, then leave it in the middle.", i + 1),
            Some(Step::Key(i)) => {
                let (r, c) = self.prefab.place(i);
                format!("Press the key in row {}, column {}.", r + 1, c + 1)
            }
            Some(Step::Turn(e)) => format!("Turn knob {} (counting from the left) one click to the right, slowly.", e + 1),
            Some(Step::Push(e)) => format!("Press knob {} in. Skip if it does not push.", e + 1),
        }
    }

    fn pins_of(got: &Got) -> [Option<u8>; 2] {
        match *got {
            Got::Skipped => [None, None],
            Got::Slider(p) | Got::Ground(p) | Got::Push(p) => [Some(p), None],
            Got::Pair { drive, sense, .. } => [Some(drive), Some(sense)],
            Got::Turn { a, b } => [Some(a), Some(b)],
        }
    }

    fn taken(&self, pin: u8) -> bool {
        self.got.iter().any(|g| Self::pins_of(g).contains(&Some(pin)))
    }

    /// Taken by something other than a matrix, whose pins are shared between its keys.
    fn taken_alone(&self, pin: u8) -> bool {
        self.got.iter().any(|g| !matches!(g, Got::Pair { .. }) && Self::pins_of(g).contains(&Some(pin)))
    }

    /// The board saw pin `a` connected to `b` (255 is ground). True if it moved things on.
    pub fn connection(&mut self, a: u8, b: u8) -> bool {
        // The same key seen the other way round: it has no diode.
        if let Some(Got::Pair { drive, sense, both }) = self.got.last_mut() {
            if (*drive, *sense) == (b, a) {
                *both = true;
                return false;
            }
        }
        let got = match self.step() {
            Some(Step::Key(_)) if b == GROUND => (!self.taken(a)).then_some(Got::Ground(a)),
            Some(Step::Key(_)) => {
                let again = self.got.iter().any(|g| matches!(*g, Got::Pair { drive, sense, .. } if (drive, sense) == (a, b) || (drive, sense) == (b, a)));
                (a != b && !again && !self.taken_alone(a) && !self.taken_alone(b)).then_some(Got::Pair { drive: a, sense: b, both: false })
            }
            Some(Step::Turn(_)) if b == GROUND && !self.taken(a) => match self.half {
                None => {
                    self.half = Some(a);
                    None
                }
                Some(first) if first != a => Some(Got::Turn { a: first, b: a }),
                Some(_) => None,
            },
            Some(Step::Push(_)) if b == GROUND => (!self.taken(a)).then_some(Got::Push(a)),
            _ => None,
        };
        match got {
            Some(g) => {
                self.half = None;
                self.got.push(g);
                true
            }
            None => false,
        }
    }

    /// The board saw an analog pin's reading move.
    pub fn moved(&mut self, pin: u8) -> bool {
        if matches!(self.step(), Some(Step::Slider(_))) && !self.taken(pin) {
            self.got.push(Got::Slider(pin));
            return true;
        }
        false
    }

    /// Leaves this control out. A dial that was not turned cannot be pushed either.
    pub fn skip(&mut self) {
        let turn = matches!(self.step(), Some(Step::Turn(_)));
        if self.step().is_some() {
            self.half = None;
            self.got.push(Got::Skipped);
            if turn {
                self.got.push(Got::Skipped);
            }
        }
    }

    pub fn undo(&mut self) {
        self.half = None;
        if self.got.pop() == Some(Got::Skipped) && matches!(self.step(), Some(Step::Push(_))) && self.got.last() == Some(&Got::Skipped) {
            self.got.pop();
        }
    }

    /// The setup that was found.
    pub fn descriptor(&self) -> Result<Descriptor, String> {
        let prefab = self.prefab;
        let (mut pairs, mut direct, mut encoders, mut sliders) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (step, got) in self.steps.iter().zip(&self.got) {
            match (*step, *got) {
                (Step::Key(i), Got::Pair { drive, sense, both }) => pairs.push((drive, sense, both, prefab.place(i))),
                (Step::Key(i), Got::Ground(p)) => direct.push((p, prefab.place(i))),
                (_, Got::Turn { a, b }) => encoders.push(Encoder { a, b, button: NONE, reverse: false, half_steps: false }),
                (Step::Push(e), Got::Push(p)) => {
                    // The dial this belongs to is the last one found, unless its own turn was left out.
                    let turned = self.steps.iter().zip(&self.got).any(|(s, g)| *s == Step::Turn(e) && matches!(g, Got::Turn { .. }));
                    if let (true, Some(last)) = (turned, encoders.last_mut()) {
                        last.button = p;
                    }
                }
                (_, Got::Slider(pin)) => sliders.push(Slider { pin, invert: false }),
                _ => {}
            }
        }

        let mut places: Vec<(u8, u8)> = Vec::new();
        let mut groups: Vec<Keys> = Vec::new();
        if !pairs.is_empty() {
            let diode = u8::from(!pairs.iter().all(|p| p.2));
            let (rows, cols, keys) = matrix(&pairs.iter().map(|p| (p.0, p.1)).collect::<Vec<_>>(), diode != 0)?;
            // Crossings nobody pressed are still keys to the board; they are drawn below the deck.
            let mut spare = 0u8;
            let first_spare_row = prefab.rows;
            for key in keys {
                places.push(match key {
                    Some(k) => pairs[k].3,
                    None => {
                        spare += 1;
                        (first_spare_row + (spare - 1) / prefab.cols, (spare - 1) % prefab.cols)
                    }
                });
            }
            groups.push(Keys::Matrix { diode, rows, cols });
        }
        if !direct.is_empty() {
            places.extend(direct.iter().map(|d| d.1));
            groups.push(Keys::Direct(direct.iter().map(|d| d.0).collect()));
        }
        if groups.is_empty() && encoders.is_empty() && sliders.is_empty() {
            return Err("No controls were found. Undo and try them again.".into());
        }
        if places.iter().any(|p| p.0 > 15 || p.1 > 15) {
            return Err("The wiring has too many crossings without a key to draw.".into());
        }
        let keys = if groups.is_empty() { Keys::Direct(Vec::new()) } else { groups.remove(0) };
        // The screen goes on the usual pins, unless something was found on one of them.
        let (sda, scl) = prefab.chip.default_i2c();
        let screen = (prefab.screen && !self.taken(sda) && !self.taken(scl)).then_some(Screen::Oled { kind: 1, addr: 0x3C, sda, scl, flip: false });
        // OpenDesk draws the screen of a media display; a deck with keys as well is both.
        let role = match (&screen, places.is_empty()) {
            (None, _) => ROLE_DECK,
            (Some(_), true) => ROLE_DISPLAY,
            (Some(_), false) => ROLE_DECK | ROLE_DISPLAY,
        };
        let grid = (places.iter().map(|p| p.0 + 1).max().unwrap_or(0), places.iter().map(|p| p.1 + 1).max().unwrap_or(0));
        Ok(Descriptor {
            name: prefab.board_name.into(),
            role,
            grid,
            keys,
            more_keys: groups,
            layout: places,
            encoders,
            sliders,
            pages: 1,
            indicator: Indicator::None,
            screen,
            more_screens: Vec::new(),
            buzzer: None,
            model: Some(prefab.tag()),
        })
    }
}

/// Sorts matrix keys into rows (the pins driven) and columns (the pins read), and says which key is at each crossing.
type Matrix = (Vec<u8>, Vec<u8>, Vec<Option<usize>>);

fn matrix(pairs: &[(u8, u8)], diodes: bool) -> Result<Matrix, String> {
    let odd = || "These presses do not fit one grid of rows and columns. Check the wiring and try again.".to_string();
    // false is a row, true a column. With diodes the direction says which; without, the two ends just have to differ.
    let mut side: std::collections::HashMap<u8, bool> = Default::default();
    let mut waiting: Vec<(u8, u8)> = pairs.to_vec();
    while !waiting.is_empty() {
        let at = waiting.iter().position(|(a, b)| side.contains_key(a) || side.contains_key(b)).unwrap_or(0);
        let (a, b) = waiting.remove(at);
        let (sa, sb) = match (side.get(&a).copied(), side.get(&b).copied()) {
            _ if diodes => (false, true),
            (Some(s), _) => (s, !s),
            (None, Some(s)) => (!s, s),
            (None, None) => (false, true),
        };
        for (pin, s) in [(a, sa), (b, sb)] {
            if *side.entry(pin).or_insert(s) != s {
                return Err(odd());
            }
        }
    }
    let ordered = |column: bool| {
        let mut out: Vec<u8> = Vec::new();
        for &(a, b) in pairs {
            for p in [a, b] {
                if side[&p] == column && !out.contains(&p) {
                    out.push(p);
                }
            }
        }
        out
    };
    let (rows, cols) = (ordered(false), ordered(true));
    let mut keys = vec![None; rows.len() * cols.len()];
    for (k, &(a, b)) in pairs.iter().enumerate() {
        let (r, c) = if side[&a] { (b, a) } else { (a, b) };
        let r = rows.iter().position(|&p| p == r).ok_or_else(odd)?;
        let c = cols.iter().position(|&p| p == c).ok_or_else(odd)?;
        keys[r * cols.len() + c] = Some(k);
    }
    Ok((rows, cols, keys))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(name: &str) -> &'static Prefab {
        PREFABS.iter().find(|p| p.name == name).unwrap()
    }

    /// Goes through every step as someone would with a board wired this way.
    fn wire(p: &'static Prefab) -> Detect {
        let mut d = Detect::new(p);
        let (sda, scl) = p.chip.default_i2c();
        let analog: Vec<u8> = if p.chip == Chip::Pico { vec![26, 27, 28] } else { vec![18, 19, 20, 21] };
        for &pin in analog.iter().take(p.sliders) {
            assert!(d.moved(pin), "{}", p.name);
        }
        let mut free = p.chip.pins().into_iter().filter(|x| *x != sda && *x != scl && !analog[..p.sliders].contains(x));
        if p.keys() > 6 {
            let rows: Vec<u8> = free.by_ref().take(p.rows as usize).collect();
            let cols: Vec<u8> = free.by_ref().take(p.cols as usize).collect();
            for i in 0..p.keys() {
                assert!(d.connection(rows[i / cols.len()], cols[i % cols.len()]), "{} key {i}", p.name);
            }
        } else {
            for i in 0..p.keys() {
                assert!(d.connection(free.next().unwrap(), 255), "{} key {i}", p.name);
            }
        }
        for _ in 0..p.encoders {
            let (a, b, c) = (free.next().unwrap(), free.next().unwrap(), free.next().unwrap());
            assert!(!d.connection(a, 255));
            assert!(d.connection(b, 255) && d.connection(c, 255), "{}", p.name);
        }
        assert_eq!(d.step(), None, "{}", p.name);
        d
    }

    #[test]
    fn every_model_as_wired_is_a_setup_its_board_accepts() {
        for p in PREFABS {
            let found = wire(p).descriptor().unwrap();
            let problems: Vec<_> = found.check(p.chip, Some(if p.chip == Chip::ProMicro { 34 } else { 192 })).into_iter().filter(|x| x.error).collect();
            assert!(problems.is_empty(), "{}: {problems:?}", p.name);
            assert_eq!(found.screen.is_some(), p.screen, "{}", p.name);
            assert_eq!((found.encoders.len(), found.sliders.len(), found.grid_keys()), (p.encoders, p.sliders, p.keys()), "{}", p.name);
            let back = Descriptor::from_bytes(&found.to_bytes().unwrap()).unwrap();
            assert_eq!((back.sliders, back.encoders), (found.sliders.clone(), found.encoders.clone()), "{}", p.name);
        }
    }

    #[test]
    fn extra_controls_make_a_model_custom_until_they_are_gone() {
        assert_eq!(RANGES.len(), opendesk_device::descriptor::RANGE_SLUGS.len());
        let p = PREFABS.iter().find(|p| p.name == "Mix P").unwrap();
        let mut d = wire(p).descriptor().unwrap();
        assert_eq!(d.model, Some(ModelTag { range: 3, custom: false }));
        d.keys = Keys::Direct(vec![2]);
        retag(&mut d, p.chip);
        assert!(d.model.unwrap().custom, "a key a Mix does not have");
        d.keys = Keys::Direct(Vec::new());
        retag(&mut d, p.chip);
        assert!(!d.model.unwrap().custom);
        // Fewer controls than the model is still that model.
        d.sliders.pop();
        retag(&mut d, p.chip);
        assert!(!d.model.unwrap().custom);
        d.screen = Some(Screen::Oled { kind: 1, addr: 0x3C, sda: 4, scl: 5, flip: false });
        retag(&mut d, p.chip);
        assert!(d.model.unwrap().custom, "a screen a Mix does not have");
    }

    #[test]
    fn only_a_model_as_it_comes_gets_its_own_picture() {
        let tag = ModelTag { range: 4, custom: false };
        assert_eq!(render_for(Some(tag), Some(Chip::Pico)), 8);
        assert_eq!(render_for(Some(tag), Some(Chip::ProMicro)), 7);
        assert_eq!(render_for(Some(ModelTag { custom: true, ..tag }), Some(Chip::Pico)), UNKNOWN_RENDER);
        assert_eq!(render_for(None, Some(Chip::Pico)), UNKNOWN_RENDER);
        assert!(known(Some(tag), None).is_none());
    }

    #[test]
    fn every_range_has_an_m_and_a_p_model() {
        for (i, range) in RANGES.iter().enumerate() {
            let chips: Vec<Chip> = PREFABS.iter().filter(|p| p.range == i).map(|p| p.chip).collect();
            assert_eq!(chips, [Chip::ProMicro, Chip::Pico], "{}", range.name);
        }
        assert!(PREFABS.iter().all(|p| p.board_name.len() <= 20));
    }

    #[test]
    fn a_direct_wired_deck_is_found_in_the_order_pressed() {
        let mut d = Detect::new(model("Nano P"));
        assert_eq!(d.mode(), 2);
        for pin in [7, 8, 9, 10, 11, 12] {
            assert!(d.connection(pin, 255));
            assert!(!d.connection(pin, 255), "the same key again is not the next one");
        }
        let found = d.descriptor().unwrap();
        assert_eq!(found.keys, Keys::Direct(vec![7, 8, 9, 10, 11, 12]));
        assert_eq!(found.grid, (2, 3));
    }

    #[test]
    fn sliders_come_first_and_only_movement_counts_for_them() {
        let mut d = Detect::new(model("Mix P"));
        assert_eq!(d.mode(), 1);
        assert!(!d.connection(5, 255), "a press while a slider is asked for is not taken");
        for pin in [28, 26, 27] {
            assert!(d.moved(pin));
            assert!(!d.moved(pin), "the same slider again is not the next one");
        }
        assert_eq!(d.mode(), 0);
        let found = d.descriptor().unwrap();
        assert_eq!(found.sliders.iter().map(|s| s.pin).collect::<Vec<_>>(), [28, 26, 27]);
        assert_eq!((found.grid_keys(), found.role), (0, ROLE_DECK));
    }

    #[test]
    fn a_matrix_is_sorted_into_rows_and_columns_however_the_keys_are_ordered() {
        for diodes in [true, false] {
            let mut d = Detect::new(model("Nano M"));
            let (rows, cols) = ([2u8, 3], [4u8, 5, 6]);
            for r in rows {
                for c in cols {
                    assert!(d.connection(r, c));
                    if !diodes {
                        assert!(!d.connection(c, r), "the other way round is the same key");
                    }
                }
            }
            let found = d.descriptor().unwrap();
            assert_eq!(found.keys, Keys::Matrix { diode: u8::from(diodes), rows: rows.to_vec(), cols: cols.to_vec() });
            assert_eq!(found.layout, [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)]);
        }
    }

    #[test]
    fn a_skipped_matrix_key_is_drawn_below_and_a_tangle_is_refused() {
        let mut d = Detect::new(model("Nano M"));
        for (r, c) in [(2, 4), (2, 5), (3, 4)] {
            assert!(d.connection(r, c));
        }
        d.skip();
        d.skip();
        d.skip();
        assert_eq!(d.descriptor().unwrap().layout, [(0, 0), (0, 1), (0, 2), (2, 0)]);
        let mut d = Detect::new(model("Nano M"));
        for (r, c) in [(2, 3), (3, 4), (4, 2)] {
            d.connection(r, c);
        }
        assert!(d.descriptor().is_err());
    }

    #[test]
    fn knobs_take_their_two_contacts_in_order_and_then_their_push() {
        let mut d = Detect::new(model("Classic P"));
        for i in 0..15u8 {
            assert!(d.connection(i / 5, 6 + i % 5));
        }
        assert!(!d.connection(11, 255), "one contact is half a click");
        assert!(d.connection(12, 255));
        assert!(!d.connection(11, 255), "still turning");
        assert!(d.connection(13, 255));
        // The second knob is left out, turn and push together.
        d.skip();
        assert_eq!(d.step(), None);
        d.undo();
        assert_eq!(d.step(), Some(Step::Turn(1)));
        d.connection(14, 255);
        d.connection(15, 255);
        d.skip();
        let found = d.descriptor().unwrap();
        assert_eq!((found.encoders[0].a, found.encoders[0].b, found.encoders[0].button), (11, 12, 13));
        assert_eq!((found.encoders[1].a, found.encoders[1].b, found.encoders[1].button), (14, 15, NONE));
    }
}
