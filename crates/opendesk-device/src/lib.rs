//! Talks to OpenDesk firmware over its USB serial port (protocol v1 and v2, see docs/).
//!
//! The device is a normal HID keyboard to the computer. The serial port is only used to read and write
//! the key map and descriptor, to report inputs, and to drive screens, so the keys work with no app running.

pub mod action;
pub mod descriptor;

pub use action::*;
pub use descriptor::{Chip, Descriptor};

use serialport::SerialPort;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

/// Keys on a v1 device. v2 devices report their own count in `Caps`.
pub const KEY_COUNT: usize = 15;
/// Bytes in a v1 slot.
pub const SLOT_SIZE: usize = 32;
pub const MAX_PROTOCOL: u32 = 2;
const BAUD: u32 = 115_200;

/// USB vendor ids we are willing to open and say hello to (SparkFun, Arduino, Arduino LLC, Raspberry Pi).
const KNOWN_VIDS: [u16; 4] = [0x1B4F, 0x2341, 0x2A03, 0x2E8A];

/// What a device says it can do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    pub protocol: u32,
    pub id: String,
    pub name: String,
    pub fw: String,
    pub chip: String,
    pub keys: usize,
    pub pages: usize,
    pub encoders: usize,
    pub sliders: usize,
    pub slot_size: usize,
    pub slots: usize,
    pub role: u8,
    pub cols: usize,
    pub rows: usize,
    pub screens: Vec<u8>,
    /// Button groups the firmware can scan (2.3); 0 on older firmware.
    pub groups: usize,
    /// The board can be told to stop typing while the app tests it (2.3).
    pub mute: bool,
    /// The board can draw an OLED turned 180 degrees (2.4).
    pub flip: bool,
    /// The board runs the setup firmware, which only reports what is wired to what.
    pub setup: bool,
    /// The model the board says it is, as (position in `RANGE_SLUGS`, has controls of its own). None from firmware
    /// before 2.5 and from a board not set up from a model.
    pub model: Option<descriptor::ModelTag>,
    /// Text cells (columns, rows) of every screen, screen 0 first (v2.2). Empty when the firmware only reports `cols` and `rows`.
    pub cells: Vec<(usize, usize)>,
    /// The firmware plays UI sounds on request (`BS`).
    pub sounds: bool,
    /// The firmware shows a boot logo and an "app not found" message on its screen.
    pub boot: bool,
}

impl Caps {
    fn v1(keys: usize) -> Caps {
        Caps {
            protocol: 1,
            name: "Deck".into(),
            fw: "promicro-1".into(),
            chip: "atmega32u4".into(),
            keys,
            pages: 1,
            slot_size: SLOT_SIZE,
            slots: keys,
            role: descriptor::ROLE_DECK,
            ..Caps::default()
        }
    }

    /// Parses `OK OPENDESK 2 key=value ...`.
    pub fn parse_v2(line: &str) -> Result<Caps, String> {
        let mut it = line.split_whitespace();
        if (it.next(), it.next()) != (Some("OK"), Some("OPENDESK")) {
            return Err("not an OpenDesk v2 hello".into());
        }
        let protocol: u32 = it.next().and_then(|v| v.parse().ok()).ok_or("missing protocol version")?;
        let mut c = Caps { protocol, pages: 1, role: descriptor::ROLE_DECK, ..Caps::default() };
        for tok in it {
            let Some((k, v)) = tok.split_once('=') else { continue };
            let num = || v.parse::<usize>().unwrap_or(0);
            match k {
                "id" => c.id = v.to_string(),
                "name" => c.name = v.replace('_', " "),
                "fw" => c.fw = v.to_string(),
                "chip" => c.chip = v.to_string(),
                "keys" => c.keys = num(),
                "pages" => c.pages = num().max(1),
                "enc" => c.encoders = num(),
                "sliders" => c.sliders = num(),
                "slot" => c.slot_size = num(),
                "slots" => c.slots = num(),
                "role" => c.role = num() as u8,
                "cols" => c.cols = num(),
                "rows" => c.rows = num(),
                "screens" => c.screens = v.split(',').filter_map(|s| s.parse().ok()).collect(),
                "groups" => c.groups = v.parse().unwrap_or(0),
                "mute" => c.mute = v == "1",
                "flip" => c.flip = v == "1",
                "setup" => c.setup = v == "1",
                // `live-m`: the range, then M or P, which the chip says too.
                "model" => {
                    let range = v.rsplit_once('-').and_then(|(range, _)| descriptor::RANGE_SLUGS.iter().position(|s| *s == range));
                    c.model = range.map(|r| descriptor::ModelTag { range: r as u8, custom: c.model.is_some_and(|m| m.custom) });
                }
                "custom" => {
                    if let Some(m) = c.model.as_mut() {
                        m.custom = v == "1";
                    }
                }
                "scr" => {
                    c.cells = v
                        .split(',')
                        .filter_map(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))))
                        .collect()
                }
                "sounds" => c.sounds = v == "1",
                "boot" => c.boot = v == "1",
                _ => {} // unknown token: ignore
            }
        }
        if (c.keys == 0 && c.sliders == 0 && c.encoders == 0) || c.slot_size < 16 {
            return Err("the device reported no keys or an invalid slot size".into());
        }
        Ok(c)
    }

    pub fn inputs_per_page(&self) -> usize {
        self.keys + 2 * self.encoders
    }

    /// Slots in use: every page of every input.
    pub fn used_slots(&self) -> usize {
        self.pages * self.inputs_per_page()
    }

    pub fn slot_index(&self, page: usize, input: usize) -> usize {
        page * self.inputs_per_page() + input
    }

    pub fn chip_kind(&self) -> Option<Chip> {
        Chip::from_name(&self.chip)
    }

    pub fn has_screen(&self) -> bool {
        self.rows > 0 && self.cols > 0
    }

    /// How many screens the device drives.
    pub fn screen_count(&self) -> usize {
        if self.cells.is_empty() {
            usize::from(self.has_screen())
        } else {
            self.cells.len()
        }
    }

    /// The text cells (columns, rows) of screen `n`.
    pub fn screen_cells(&self, n: usize) -> (usize, usize) {
        match self.cells.get(n) {
            Some(c) => *c,
            None if n == 0 => (self.cols, self.rows),
            None => (0, 0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Down(usize),
    Up(usize),
    /// Encoder index and signed detents.
    Rotate(usize, i32),
    /// Slider index and value 0..1023.
    Slider(usize, u16),
    Page(usize),
    /// Setup firmware: the first pin, driven low, pulls the second low; 255 is ground.
    Probe(u8, u8),
    /// Setup firmware: an analog pin's reading moved.
    Moved(u8),
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Serial(serialport::Error),
    Protocol(String),
    NotFound,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Serial(e) => write!(f, "{e}"),
            Error::Protocol(s) => write!(f, "{s}"),
            Error::NotFound => write!(f, "no deck found"),
        }
    }
}

impl std::error::Error for Error {}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}
impl From<serialport::Error> for Error {
    fn from(e: serialport::Error) -> Self {
        Error::Serial(e)
    }
}

pub struct Deck {
    port: Box<dyn SerialPort>,
    buf: Vec<u8>,
    events: VecDeque<Event>,
    pub port_name: String,
    pub caps: Caps,
    /// The screen the text commands address now (see `select_screen`).
    cur_screen: usize,
}

/// A serial port that looks like it could be an OpenDesk device.
pub fn candidate_ports() -> Result<Vec<String>, Error> {
    let mut ports: Vec<_> = serialport::available_ports()?
        .into_iter()
        .filter_map(|p| match p.port_type {
            serialport::SerialPortType::UsbPort(u) if KNOWN_VIDS.contains(&u.vid) => Some((p.port_name, u.vid)),
            _ => None,
        })
        .collect();
    // SparkFun first: that is what a Pro Micro reports.
    ports.sort_by_key(|(n, vid)| (if *vid == 0x1B4F { 0 } else { 1 }, n.clone()));
    Ok(ports.into_iter().map(|(n, _)| n).collect())
}

impl Deck {
    /// Opens the first port that answers. See `find_all` for several devices.
    pub fn find() -> Result<Deck, Error> {
        for name in candidate_ports()? {
            if let Ok(d) = Deck::open(&name) {
                return Ok(d);
            }
        }
        Err(Error::NotFound)
    }

    /// Opens every port that answers, one deck each, skipping the ports in `skip` (already open).
    pub fn find_all(skip: &[String]) -> Vec<Deck> {
        candidate_ports()
            .unwrap_or_default()
            .into_iter()
            .filter(|n| !skip.contains(n))
            .filter_map(|n| Deck::open(&n).ok())
            .collect()
    }

    pub fn open(name: &str) -> Result<Deck, Error> {
        let mut port = serialport::new(name, BAUD).timeout(Duration::from_millis(50)).open()?;
        // The firmware only reports inputs while DTR is high.
        let _ = port.write_data_terminal_ready(true);
        let mut d = Deck { port, buf: Vec::new(), events: VecDeque::new(), port_name: name.to_string(), caps: Caps::default(), cur_screen: 0 };
        d.hello()?;
        Ok(d)
    }

    fn hello(&mut self) -> Result<(), Error> {
        // Drop anything left over from before we connected.
        self.buf.clear();
        let reply = self.request("H", "OK ", Duration::from_millis(600))?;
        self.caps = if reply.starts_with("OK OPENDESK") {
            let c = Caps::parse_v2(&reply).map_err(Error::Protocol)?;
            if c.protocol > MAX_PROTOCOL {
                return Err(Error::Protocol(format!("this firmware speaks protocol {}, update OpenDesk", c.protocol)));
            }
            c
        } else if reply.starts_with("OK DECK 1") {
            let keys: usize = reply.split_whitespace().nth(3).and_then(|v| v.parse().ok()).unwrap_or(0);
            if keys == 0 {
                return Err(Error::Protocol("the deck reported no keys".into()));
            }
            Caps::v1(keys)
        } else {
            return Err(Error::Protocol("not an OpenDesk device".into()));
        };
        if self.caps.id.is_empty() {
            // v1 has no id and the port name changes between plugs, so every v1 deck is just "v1".
            // Flash v2 firmware to tell several decks apart.
            self.caps.id = "v1".into();
        }
        Ok(())
    }

    // ---- slots ----

    pub fn read_slot(&mut self, i: usize) -> Result<Action, Error> {
        let reply = self.request(&format!("R {i}"), &format!("S {i} "), Duration::from_millis(500))?;
        let hex = reply.rsplit(' ').next().unwrap_or("");
        let bytes = from_hex(hex)?;
        if bytes.len() != self.caps.slot_size {
            return Err(Error::Protocol("bad slot size".into()));
        }
        Ok(Action::decode(&bytes))
    }

    /// Every slot in use, in slot order (page by page).
    pub fn read_all(&mut self) -> Result<Vec<Action>, Error> {
        (0..self.caps.used_slots()).map(|i| self.read_slot(i)).collect()
    }

    pub fn write_slot(&mut self, i: usize, a: &Action) -> Result<(), Error> {
        let hex = to_hex(&a.encode(self.caps.slot_size));
        self.request(&format!("W {i} {hex}"), &format!("OK {i}"), Duration::from_millis(800))?;
        Ok(())
    }

    /// Restores the factory map.
    pub fn reset_defaults(&mut self) -> Result<(), Error> {
        self.request("Z", "OK", Duration::from_millis(1500))?;
        Ok(())
    }

    // ---- pages ----

    /// Asks for the current page; the answer arrives as `Event::Page`.
    pub fn request_page(&mut self) -> Result<(), Error> {
        self.send_line("PG")
    }

    /// Switches page; the device confirms with `Event::Page`.
    pub fn set_page(&mut self, n: usize) -> Result<(), Error> {
        self.send_line(&format!("PS {n}"))
    }

    // ---- descriptor (v2) ----

    pub fn read_descriptor(&mut self) -> Result<Descriptor, Error> {
        self.need_v2()?;
        let mut blob = Vec::new();
        loop {
            let off = blob.len();
            let reply = self.request(&format!("CR {off} 32"), &format!("C {off} "), Duration::from_millis(500))?;
            let chunk = from_hex_any(reply.rsplit(' ').next().unwrap_or(""))?;
            let n = chunk.len();
            blob.extend(chunk);
            // The header says how long the blob is; a blob that is an exact multiple of 32 bytes
            // would otherwise end with an empty chunk.
            let done = descriptor::blob_len(&blob).is_some_and(|total| blob.len() >= total);
            if done || n < 32 || blob.len() >= descriptor::MAX_LEN {
                break;
            }
        }
        Descriptor::from_bytes(&blob).map_err(Error::Protocol)
    }

    /// Stages, validates and stores a descriptor. The device reboots into it, so reconnect afterwards.
    pub fn write_descriptor(&mut self, d: &Descriptor) -> Result<(), Error> {
        self.need_v2()?;
        let blob = d.to_bytes().map_err(Error::Protocol)?;
        for (n, chunk) in blob.chunks(32).enumerate() {
            self.request(&format!("CW {} {}", n * 32, to_hex(chunk)), "OK", Duration::from_millis(500))?;
        }
        self.request(&format!("CC {} {}", blob.len(), descriptor::crc8(&blob)), "OK", Duration::from_millis(3000))?;
        Ok(())
    }

    /// Erases the descriptor; the device reboots into its built in default.
    pub fn factory_reset_descriptor(&mut self) -> Result<(), Error> {
        self.need_v2()?;
        self.request("CZ", "OK", Duration::from_millis(3000))?;
        Ok(())
    }

    // ---- screen and buzzer (v2) ----

    /// Chooses the screen the text commands (`text_clear`, `text_write`, `text_bar`, `brightness`) address. Screen 0 is
    /// the default; a device that predates several screens only has that one.
    pub fn select_screen(&mut self, n: usize) -> Result<(), Error> {
        self.need_screen()?;
        if n >= self.caps.screen_count() {
            return Err(Error::Protocol(format!("this device has no screen {}", n + 1)));
        }
        if n == self.cur_screen {
            return Ok(());
        }
        self.request(&format!("TS {n}"), "OK", Duration::from_millis(500))?;
        self.cur_screen = n;
        Ok(())
    }

    pub fn text_clear(&mut self) -> Result<(), Error> {
        self.need_screen()?;
        self.request("TC", "OK", Duration::from_millis(500)).map(|_| ())
    }

    /// Writes ASCII text at a character cell. Non printable characters are dropped.
    pub fn text_write(&mut self, row: usize, col: usize, text: &str) -> Result<(), Error> {
        self.need_screen()?;
        let t: String = text.chars().filter(|c| (' '..='~').contains(c)).take(40).collect();
        self.request(&format!("TW {row} {col} {t}"), "OK", Duration::from_millis(500)).map(|_| ())
    }

    pub fn text_bar(&mut self, row: usize, col: usize, width: usize, percent: u8) -> Result<(), Error> {
        self.need_screen()?;
        self.request(&format!("TB {row} {col} {width} {}", percent.min(100)), "OK", Duration::from_millis(500)).map(|_| ())
    }

    pub fn page_name(&mut self, page: usize, name: &str) -> Result<(), Error> {
        self.need_v2()?;
        let n: String = name.chars().filter(|c| (' '..='~').contains(c)).take(12).collect();
        self.request(&format!("TN {page} {n}"), "OK", Duration::from_millis(500)).map(|_| ())
    }

    /// Plays a UI sound (see `docs/PROTOCOL-v2.md`): 1 click, 2 tick, 3 confirm, 4 back, 5 error, 6 boot.
    /// A device without sound support quietly does nothing.
    /// Stops or lets the board type its actions. Does nothing on firmware that cannot.
    pub fn mute(&mut self, on: bool) -> Result<(), Error> {
        if !self.caps.mute {
            return Ok(());
        }
        self.request(&format!("MU {}", on as u8), "OK", Duration::from_millis(300)).map(|_| ())
    }

    /// Setup firmware: 0 stops looking, 1 watches for ground and analog pins, 2 also looks for matrix keys.
    pub fn probe(&mut self, mode: u8) -> Result<(), Error> {
        if !self.caps.setup {
            return Ok(());
        }
        self.request(&format!("PB {mode}"), "OK", Duration::from_millis(500)).map(|_| ())
    }

    pub fn sound(&mut self, id: u8) -> Result<(), Error> {
        if !self.caps.sounds {
            return Ok(());
        }
        self.request(&format!("BS {id}"), "OK", Duration::from_millis(300)).map(|_| ())
    }

    pub fn brightness(&mut self, level: u8) -> Result<(), Error> {
        self.need_screen()?;
        self.request(&format!("TL {level}"), "OK", Duration::from_millis(500)).map(|_| ())
    }

    /// Brightness of one particular screen.
    pub fn brightness_of(&mut self, screen: usize, level: u8) -> Result<(), Error> {
        self.select_screen(screen)?;
        self.brightness(level)
    }

    pub fn buzz(&mut self, hz: u16, ms: u16) -> Result<(), Error> {
        self.need_v2()?;
        self.request(&format!("BZ {hz} {}", ms.min(2000)), "OK", Duration::from_millis(500)).map(|_| ())
    }

    fn need_v2(&self) -> Result<(), Error> {
        if self.caps.protocol < 2 {
            Err(Error::Protocol("this deck's firmware is too old for that; update it".into()))
        } else {
            Ok(())
        }
    }

    fn need_screen(&self) -> Result<(), Error> {
        self.need_v2()?;
        if self.caps.has_screen() {
            Ok(())
        } else {
            Err(Error::Protocol("this device has no screen".into()))
        }
    }

    // ---- events and plumbing ----

    /// Pulls pending bytes and returns events. An `Err` means the port went away.
    pub fn poll(&mut self) -> Result<Vec<Event>, Error> {
        // Only read when bytes are waiting, so an idle deck never costs a read timeout, and an
        // unplugged one fails here.
        if self.port.bytes_to_read()? > 0 {
            self.read_some()?;
        }
        while self.take_line().is_some() {
            // Stray replies outside a request are ignored.
        }
        Ok(self.events.drain(..).collect())
    }

    fn send_line(&mut self, cmd: &str) -> Result<(), Error> {
        self.port.write_all(cmd.as_bytes())?;
        self.port.write_all(b"\n")?;
        self.port.flush()?;
        Ok(())
    }

    fn request(&mut self, cmd: &str, expect_prefix: &str, timeout: Duration) -> Result<String, Error> {
        self.send_line(cmd)?;
        let deadline = Instant::now() + timeout;
        loop {
            match self.pump_until_line(deadline)? {
                Some(line) => {
                    if let Some(e) = line.strip_prefix("ERR") {
                        return Err(Error::Protocol(e.trim().to_string()));
                    }
                    if line.starts_with(expect_prefix) {
                        return Ok(line);
                    }
                }
                None => return Err(Error::Protocol(format!("no answer to '{}'", cmd.split(' ').next().unwrap_or(cmd)))),
            }
        }
    }

    /// Reads until one non event line is available or the deadline passes.
    fn pump_until_line(&mut self, deadline: Instant) -> Result<Option<String>, Error> {
        loop {
            if let Some(l) = self.take_line() {
                return Ok(Some(l));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            self.read_some()?;
        }
    }

    fn read_some(&mut self) -> Result<(), Error> {
        let mut tmp = [0u8; 256];
        match self.port.read(&mut tmp) {
            Ok(0) => Ok(()),
            Ok(n) => {
                self.buf.extend_from_slice(&tmp[..n]);
                Ok(())
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// Returns the next complete non-event line, queueing any events on the way.
    fn take_line(&mut self) -> Option<String> {
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let raw: Vec<u8> = self.buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&raw).trim().to_string();
            if line.is_empty() {
                continue;
            }
            if let Some(ev) = parse_event(&line) {
                self.events.push_back(ev);
                continue;
            }
            return Some(line);
        }
        None
    }
}

pub fn parse_event(line: &str) -> Option<Event> {
    let mut it = line.split_whitespace();
    let kind = it.next()?;
    let a = it.next()?;
    if kind == "N" && it.clone().next().is_none() {
        return Some(Event::Moved(a.parse().ok()?));
    }
    let b = it.next();
    if it.next().is_some() {
        return None;
    }
    match (kind, b) {
        ("K", Some("1")) => Some(Event::Down(a.parse().ok()?)),
        ("K", Some("0")) => Some(Event::Up(a.parse().ok()?)),
        ("R", Some(d)) => Some(Event::Rotate(a.parse().ok()?, d.parse().ok()?)),
        ("A", Some(v)) => Some(Event::Slider(a.parse().ok()?, v.parse().ok()?)),
        ("P", None) => Some(Event::Page(a.parse().ok()?)),
        ("Q", Some(b)) => Some(Event::Probe(a.parse().ok()?, b.parse().ok()?)),
        _ => None,
    }
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

fn from_hex_any(s: &str) -> Result<Vec<u8>, Error> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return Err(Error::Protocol("bad hex".into()));
    }
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| Error::Protocol("bad hex".into())))
        .collect()
}

fn from_hex(s: &str) -> Result<Vec<u8>, Error> {
    from_hex_any(s)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_hello_says_which_model_a_board_is() {
        let caps = |tail: &str| Caps::parse_v2(&format!("OK OPENDESK 2 id=1 name=x fw=pico-2.5.0 keys=6 slot=24 chip=rp2040{tail}")).unwrap().model;
        assert_eq!(caps(" model=livelite-p"), Some(descriptor::ModelTag { range: 2, custom: false }));
        assert_eq!(caps(" model=nano-p custom=1"), Some(descriptor::ModelTag { range: 4, custom: true }));
        assert_eq!(caps(""), None, "older firmware and untagged boards are unknown");
        assert_eq!(caps(" model=huge-p custom=1"), None);
    }

    #[test]
    fn hello_lists_every_screen() {
        let one = Caps::parse_v2("OK OPENDESK 2 id=A name=D fw=pico-2.1.0 keys=4 slot=24 slots=34 role=2 cols=16 rows=8 chip=rp2040").unwrap();
        assert_eq!((one.screen_count(), one.screen_cells(0), one.screen_cells(1)), (1, (16, 8), (0, 0)));
        let two = Caps::parse_v2("OK OPENDESK 2 id=A name=D fw=pico-2.2.0 keys=4 slot=24 slots=34 role=2 cols=16 rows=8 nscr=2 scr=16x8,20x4 chip=rp2040").unwrap();
        assert_eq!((two.screen_count(), two.screen_cells(0), two.screen_cells(1)), (2, (16, 8), (20, 4)));
        let none = Caps::parse_v2("OK OPENDESK 2 id=A name=D fw=pico-2.1.0 keys=4 slot=24 slots=34 chip=rp2040").unwrap();
        assert_eq!(none.screen_count(), 0);
        // Nonsense in the list is skipped rather than trusted.
        let odd = Caps::parse_v2("OK OPENDESK 2 id=A name=D fw=x keys=4 slot=24 slots=34 cols=16 rows=8 scr=16x8,bogus,x4,12x").unwrap();
        assert_eq!(odd.screen_count(), 1);
    }

    use super::*;

    #[test]
    fn events_parse() {
        assert_eq!(parse_event("K 3 1"), Some(Event::Down(3)));
        assert_eq!(parse_event("K 14 0"), Some(Event::Up(14)));
        assert_eq!(parse_event("R 1 -1"), Some(Event::Rotate(1, -1)));
        assert_eq!(parse_event("R 0 3"), Some(Event::Rotate(0, 3)));
        assert_eq!(parse_event("A 2 1023"), Some(Event::Slider(2, 1023)));
        assert_eq!(parse_event("P 2"), Some(Event::Page(2)));
        assert_eq!(parse_event("Q 7 255"), Some(Event::Probe(7, 255)));
        assert_eq!(parse_event("N 26"), Some(Event::Moved(26)));
        // Replies are not events.
        assert_eq!(parse_event("OK 3"), None);
        assert_eq!(parse_event("S 3 00112233"), None);
        assert_eq!(parse_event("C 0 4F44"), None);
        assert_eq!(parse_event("K 3"), None);
    }

    #[test]
    fn parses_a_v2_hello() {
        let c = Caps::parse_v2(
            "OK OPENDESK 2 id=9F3A22C1 name=Desk_Left fw=promicro-2.0.0 keys=15 pages=3 enc=2 sliders=1 slot=24 slots=34 role=3 cols=16 rows=8 screens=1,2,3,4 chip=atmega32u4 future=1",
        )
        .unwrap();
        assert_eq!((c.protocol, c.keys, c.pages, c.encoders, c.sliders), (2, 15, 3, 2, 1));
        assert_eq!((c.slot_size, c.slots, c.role), (24, 34, 3));
        assert_eq!(c.name, "Desk Left");
        assert_eq!(c.screens, vec![1, 2, 3, 4]);
        assert!(!c.sounds && !c.boot, "off unless the firmware says so");
        let c2 = Caps::parse_v2("OK OPENDESK 2 keys=2 slot=24 sounds=1 boot=1").unwrap();
        assert!(c2.sounds && c2.boot);
        assert_eq!(c.chip_kind(), Some(Chip::ProMicro));
        assert_eq!(c.inputs_per_page(), 19);
        assert_eq!(c.used_slots(), 57);
        assert_eq!(c.slot_index(2, 5), 43);
        assert!(c.has_screen());
    }

    #[test]
    fn rejects_bad_hellos() {
        assert!(Caps::parse_v2("OK DECK 1 15").is_err());
        assert!(Caps::parse_v2("OK OPENDESK 2 keys=0 slot=24").is_err());
        assert!(Caps::parse_v2("OK OPENDESK 2 keys=4 slot=8").is_err());
    }

    #[test]
    fn hex() {
        assert_eq!(to_hex(&[0, 255, 16]), "00FF10");
        assert_eq!(from_hex_any("00FF10").unwrap(), vec![0, 255, 16]);
        assert!(from_hex_any("0").is_err());
        assert!(from_hex_any("zz").is_err());
    }
}
