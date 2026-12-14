//! Ready made deck shapes, after the layouts of Elgato's Stream Deck models, and working out a home built one's
//! wiring from having each control pressed, turned or moved. The board reports what it sees (`PB`, firmware 2.4):
//! a pin connected to ground, one pin pulling another low (a key in a matrix), or an analog reading that moved.

use opendesk_device::descriptor::{Descriptor, Encoder, Indicator, Keys, Slider, NONE, ROLE_DECK};

pub struct Prefab {
    /// What the list shows.
    pub name: &'static str,
    /// The name written to the board (20 characters at most).
    pub board_name: &'static str,
    pub rows: u8,
    pub cols: u8,
    /// Columns of extra buttons in a row below the keys.
    pub extra: &'static [u8],
    pub extra_name: &'static str,
    pub encoders: usize,
}

pub const PREFABS: &[Prefab] = &[
    Prefab { name: "Stream Deck Mini layout", board_name: "Mini deck", rows: 2, cols: 3, extra: &[], extra_name: "", encoders: 0 },
    Prefab { name: "Stream Deck Neo layout", board_name: "Neo deck", rows: 2, cols: 4, extra: &[0, 3], extra_name: "touch button", encoders: 0 },
    Prefab { name: "Stream Deck MK.2 layout", board_name: "Classic deck", rows: 3, cols: 5, extra: &[], extra_name: "", encoders: 0 },
    Prefab { name: "Stream Deck + layout", board_name: "Plus deck", rows: 2, cols: 4, extra: &[], extra_name: "", encoders: 4 },
    Prefab { name: "Stream Deck XL layout", board_name: "XL deck", rows: 4, cols: 8, extra: &[], extra_name: "", encoders: 0 },
    Prefab { name: "Stream Deck + XL layout", board_name: "Plus XL deck", rows: 4, cols: 9, extra: &[], extra_name: "", encoders: 6 },
    Prefab { name: "Stream Deck Studio layout", board_name: "Studio deck", rows: 2, cols: 16, extra: &[], extra_name: "", encoders: 2 },
    Prefab { name: "Stream Deck Pedal layout", board_name: "Pedal", rows: 1, cols: 3, extra: &[], extra_name: "", encoders: 0 },
];

impl Prefab {
    pub fn keys(&self) -> usize {
        self.rows as usize * self.cols as usize + self.extra.len()
    }

    /// Stored actions one page needs: a key each, and for a dial its two directions and its push.
    pub fn slots(&self) -> usize {
        self.keys() + 3 * self.encoders
    }

    /// Where key `i` sits; the extra buttons come after the grid.
    pub fn place(&self, i: usize) -> (u8, u8) {
        let grid = self.rows as usize * self.cols as usize;
        if i < grid {
            ((i / self.cols as usize) as u8, (i % self.cols as usize) as u8)
        } else {
            (self.rows, self.extra.get(i - grid).copied().unwrap_or(0))
        }
    }

    pub fn summary(&self) -> String {
        let mut s = format!("{} keys", self.rows as usize * self.cols as usize);
        if !self.extra.is_empty() {
            s.push_str(&format!(", {} {}s", self.extra.len(), self.extra_name));
        }
        if self.encoders > 0 {
            s.push_str(&format!(", {} dials", self.encoders));
        }
        // Six dials and 36 keys leave a Pico one or two pins over, not one for each push.
        if self.keys() + 3 * self.encoders > 50 {
            s.push_str(" (pins for only one or two dial pushes)");
        }
        s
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
    pub fn new(prefab: &'static Prefab, sliders: usize) -> Detect {
        let mut steps: Vec<Step> = (0..sliders).map(Step::Slider).collect();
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
            Some(Step::Slider(i)) => format!("Move slider {} from one end to the other and back, then leave it in the middle.", i + 1),
            Some(Step::Key(i)) => {
                let grid = self.prefab.rows as usize * self.prefab.cols as usize;
                if i < grid {
                    let (r, c) = self.prefab.place(i);
                    format!("Press the key in row {}, column {}.", r + 1, c + 1)
                } else {
                    format!("Press {} {}.", self.prefab.extra_name, i - grid + 1)
                }
            }
            Some(Step::Turn(e)) => format!("Turn dial {} one click to the right, slowly.", e + 1),
            Some(Step::Push(e)) => format!("Press dial {} in. Skip if it does not push.", e + 1),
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
            let first_spare_row = prefab.rows + u8::from(!prefab.extra.is_empty());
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
        if groups.is_empty() {
            return Err("No keys were found. Undo and press them again.".into());
        }
        if places.iter().any(|p| p.0 > 15 || p.1 > 15) {
            return Err("The wiring has too many crossings without a key to draw.".into());
        }
        let keys = groups.remove(0);
        Ok(Descriptor {
            name: prefab.board_name.into(),
            role: ROLE_DECK,
            grid: (places.iter().map(|p| p.0 + 1).max().unwrap_or(1), places.iter().map(|p| p.1 + 1).max().unwrap_or(1)),
            keys,
            more_keys: groups,
            layout: places,
            encoders,
            sliders,
            pages: 1,
            indicator: Indicator::None,
            screen: None,
            more_screens: Vec::new(),
            buzzer: None,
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
    use opendesk_device::descriptor::Chip;

    fn prefab(name: &str) -> &'static Prefab {
        PREFABS.iter().find(|p| p.name.contains(name)).unwrap()
    }

    #[test]
    fn every_prefab_fits_a_pico_and_has_a_name_the_board_takes() {
        for p in PREFABS {
            assert!(p.board_name.len() <= 20 && p.cols <= 16, "{}", p.name);
            assert!(p.slots() <= 64, "{}", p.name);
        }
    }

    #[test]
    fn what_each_prefab_finds_is_a_setup_a_pico_accepts() {
        for p in PREFABS {
            let mut d = Detect::new(p, 0);
            // A matrix on the pins from 0 (rows) and 6 (columns); the dials on the pins after it.
            let (rows, cols) = if p.keys() <= 6 { (2, p.keys().div_ceil(2)) } else if p.keys() > 32 { (4, 9) } else { (2.max(p.keys().div_ceil(8)), p.keys().div_ceil(2.max(p.keys().div_ceil(8)))) };
            for i in 0..p.keys() {
                assert!(d.connection((i / cols) as u8, (rows + i % cols) as u8), "{} key {i}", p.name);
            }
            let mut pin = (rows + cols) as u8;
            let free = Chip::Pico.pins();
            for _ in 0..p.encoders {
                let (a, b) = (free[pin as usize], free[pin as usize + 1]);
                d.connection(a, 255);
                d.connection(b, 255);
                pin += 2;
                // Push buttons only as long as there are pins for them.
                match free.get(pin as usize) {
                    Some(&c) if free.len() - (pin as usize) > 2 * (p.encoders - 1) => {
                        d.connection(c, 255);
                        pin += 1;
                    }
                    _ => d.skip(),
                }
            }
            assert_eq!(d.step(), None, "{}", p.name);
            let found = d.descriptor().unwrap();
            let problems: Vec<_> = found.check(Chip::Pico, None).into_iter().filter(|x| x.error).collect();
            assert!(problems.is_empty(), "{}: {problems:?}", p.name);
            assert!(found.to_bytes().is_ok(), "{}", p.name);
        }
    }

    #[test]
    fn a_direct_wired_deck_with_sliders_is_found_in_the_order_pressed() {
        let mut d = Detect::new(prefab("Mini"), 1);
        assert_eq!(d.mode(), 1);
        assert!(!d.connection(5, 255), "a press while a slider is asked for is not taken");
        assert!(d.moved(26));
        assert_eq!(d.mode(), 2);
        for pin in [7, 8, 9, 10, 11, 12] {
            assert!(d.connection(pin, 255));
            assert!(!d.connection(pin, 255), "the same key again is not the next one");
        }
        assert_eq!(d.step(), None);
        let found = d.descriptor().unwrap();
        assert_eq!(found.keys, Keys::Direct(vec![7, 8, 9, 10, 11, 12]));
        assert_eq!(found.sliders, [Slider { pin: 26, invert: false }]);
        assert_eq!(found.grid, (2, 3));
        assert!(found.check(Chip::Pico, None).iter().all(|p| !p.error), "{:?}", found.check(Chip::Pico, None));
    }

    #[test]
    fn a_matrix_is_sorted_into_rows_and_columns_however_the_keys_are_ordered() {
        for diodes in [true, false] {
            let mut d = Detect::new(prefab("Mini"), 0);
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
        let mut d = Detect::new(prefab("Mini"), 0);
        for (r, c) in [(2, 4), (2, 5), (3, 4)] {
            assert!(d.connection(r, c));
        }
        d.skip();
        d.skip();
        d.skip();
        let found = d.descriptor().unwrap();
        assert_eq!(found.layout, [(0, 0), (0, 1), (0, 2), (2, 0)]);
        let mut d = Detect::new(prefab("Mini"), 0);
        for (r, c) in [(2, 3), (3, 4), (4, 2)] {
            d.connection(r, c);
        }
        assert!(d.descriptor().is_err());
    }

    #[test]
    fn dials_take_their_two_contacts_in_order_and_then_their_push() {
        let mut d = Detect::new(prefab("Stream Deck +"), 0);
        for pin in 0..8 {
            d.connection(pin, 255);
        }
        assert!(!d.connection(8, 255), "one contact is half a click");
        assert!(d.connection(9, 255));
        assert!(!d.connection(8, 255), "still turning");
        assert!(d.connection(10, 255));
        // The second dial is left out, turn and push together.
        d.skip();
        assert_eq!(d.step(), Some(Step::Turn(2)));
        d.undo();
        assert_eq!(d.step(), Some(Step::Turn(1)));
        d.skip();
        d.connection(11, 255);
        d.connection(12, 255);
        d.skip();
        d.skip();
        assert_eq!(d.step(), None);
        let found = d.descriptor().unwrap();
        assert_eq!(found.encoders.len(), 2);
        assert_eq!((found.encoders[0].a, found.encoders[0].b, found.encoders[0].button), (8, 9, 10));
        assert_eq!((found.encoders[1].a, found.encoders[1].b, found.encoders[1].button), (11, 12, NONE));
    }
}
