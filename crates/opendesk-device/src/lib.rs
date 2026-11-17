//! Talks to the OpenDesk firmware over its USB serial port.
//!
//! The deck is a normal HID keyboard to the computer. The serial port is only used to read and
//! write the key map and to report presses, so the app never has to be running for the keys to work.

use serialport::SerialPort;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

pub const KEY_COUNT: usize = 15;
pub const SLOT_SIZE: usize = 32;
pub const MAX_TEXT: usize = 27;
pub const PROTO_VERSION: u32 = 1;
const BAUD: u32 = 115_200;

/// USB vendor ids we are willing to open and say hello to (SparkFun, Arduino, Arduino LLC).
const KNOWN_VIDS: [u16; 3] = [0x1B4F, 0x2341, 0x2A03];

pub const MOD_CTRL: u8 = 1;
pub const MOD_SHIFT: u8 = 2;
pub const MOD_ALT: u8 = 4;
pub const MOD_WIN: u8 = 8;

/// What a key does when pressed.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Action {
    #[default]
    None,
    /// Keyboard shortcut: modifier bits plus a HID keyboard usage.
    Key { mods: u8, code: u8 },
    /// Consumer control usage (volume, media transport, ...).
    Media(u16),
    /// Types a short ASCII string.
    Text(String),
    /// The deck sends nothing; the desktop app runs a command on the PC.
    App,
}

impl Action {
    pub fn encode(&self) -> [u8; SLOT_SIZE] {
        let mut b = [0u8; SLOT_SIZE];
        match self {
            Action::None => {}
            Action::Key { mods, code } => {
                b[0] = 1;
                b[1] = *mods;
                b[2] = *code;
            }
            Action::Media(c) => {
                b[0] = 2;
                b[2..4].copy_from_slice(&c.to_le_bytes());
            }
            Action::Text(t) => {
                b[0] = 3;
                let bytes: Vec<u8> = t.bytes().filter(|c| (0x20..0x7F).contains(c)).take(MAX_TEXT).collect();
                b[4] = bytes.len() as u8;
                b[5..5 + bytes.len()].copy_from_slice(&bytes);
            }
            Action::App => b[0] = 4,
        }
        b
    }

    pub fn decode(b: &[u8; SLOT_SIZE]) -> Action {
        match b[0] {
            1 => Action::Key { mods: b[1] & 0x0F, code: b[2] },
            2 => Action::Media(u16::from_le_bytes([b[2], b[3]])),
            3 => {
                let n = (b[4] as usize).min(MAX_TEXT);
                Action::Text(String::from_utf8_lossy(&b[5..5 + n]).into_owned())
            }
            4 => Action::App,
            _ => Action::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Down(usize),
    Up(usize),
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
}

impl Deck {
    /// Looks through the USB serial ports from known vendors and returns the first that answers.
    pub fn find() -> Result<Deck, Error> {
        let mut ports: Vec<_> = serialport::available_ports()?
            .into_iter()
            .filter_map(|p| match p.port_type {
                serialport::SerialPortType::UsbPort(u) if KNOWN_VIDS.contains(&u.vid) => Some((p.port_name, u.vid)),
                _ => None,
            })
            .collect();
        // SparkFun first: that is what a Pro Micro reports.
        ports.sort_by_key(|(_, vid)| if *vid == 0x1B4F { 0 } else { 1 });
        for (name, _) in ports {
            if let Ok(d) = Deck::open(&name) {
                return Ok(d);
            }
        }
        Err(Error::NotFound)
    }

    pub fn open(name: &str) -> Result<Deck, Error> {
        let mut port = serialport::new(name, BAUD).timeout(Duration::from_millis(50)).open()?;
        // The firmware only reports presses while DTR is high.
        let _ = port.write_data_terminal_ready(true);
        let mut d = Deck { port, buf: Vec::new(), events: VecDeque::new(), port_name: name.to_string() };
        d.hello()?;
        Ok(d)
    }

    fn hello(&mut self) -> Result<(), Error> {
        // Drop anything left over from before we connected.
        self.buf.clear();
        let reply = self.request("H", "OK DECK", Duration::from_millis(600))?;
        let mut it = reply.split_whitespace().skip(2);
        let version: u32 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let keys: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        if version != PROTO_VERSION || keys != KEY_COUNT {
            return Err(Error::Protocol(format!("unsupported firmware (protocol {version}, {keys} keys)")));
        }
        Ok(())
    }

    pub fn read_slot(&mut self, i: usize) -> Result<Action, Error> {
        let reply = self.request(&format!("R {i}"), &format!("S {i} "), Duration::from_millis(500))?;
        let hex = reply.rsplit(' ').next().unwrap_or("");
        Ok(Action::decode(&from_hex(hex)?))
    }

    pub fn read_all(&mut self) -> Result<Vec<Action>, Error> {
        (0..KEY_COUNT).map(|i| self.read_slot(i)).collect()
    }

    pub fn write_slot(&mut self, i: usize, a: &Action) -> Result<(), Error> {
        let hex: String = a.encode().iter().map(|b| format!("{b:02X}")).collect();
        self.request(&format!("W {i} {hex}"), &format!("OK {i}"), Duration::from_millis(800))?;
        Ok(())
    }

    /// Restores the factory map (F13..F24 and three media keys).
    pub fn reset_defaults(&mut self) -> Result<(), Error> {
        self.request("Z", "OK", Duration::from_millis(1500))?;
        Ok(())
    }

    /// Pulls pending bytes and returns key events. An `Err` means the port went away.
    pub fn poll(&mut self) -> Result<Vec<Event>, Error> {
        self.pump(Duration::from_millis(0))?;
        Ok(self.events.drain(..).collect())
    }

    fn request(&mut self, cmd: &str, expect_prefix: &str, timeout: Duration) -> Result<String, Error> {
        self.port.write_all(cmd.as_bytes())?;
        self.port.write_all(b"\n")?;
        self.port.flush()?;
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(line) = self.pump_until_line(deadline)? {
                if let Some(e) = line.strip_prefix("ERR") {
                    return Err(Error::Protocol(e.trim().to_string()));
                }
                if line.starts_with(expect_prefix) {
                    return Ok(line);
                }
            } else {
                return Err(Error::Protocol(format!("no answer to '{cmd}'")));
            }
        }
    }

    /// Reads until one non key-event line is available or the deadline passes.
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

    fn pump(&mut self, _wait: Duration) -> Result<(), Error> {
        self.read_some()?;
        while let Some(l) = self.take_line() {
            // Stray replies outside a request are ignored.
            let _ = l;
        }
        Ok(())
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

    /// Returns the next complete non-event line, queueing any key events on the way.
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

fn parse_event(line: &str) -> Option<Event> {
    let rest = line.strip_prefix("K ")?;
    let mut it = rest.split_whitespace();
    let i: usize = it.next()?.parse().ok()?;
    if i >= KEY_COUNT {
        return None;
    }
    match it.next()? {
        "1" => Some(Event::Down(i)),
        "0" => Some(Event::Up(i)),
        _ => None,
    }
}

fn from_hex(s: &str) -> Result<[u8; SLOT_SIZE], Error> {
    if s.len() != SLOT_SIZE * 2 || !s.is_ascii() {
        return Err(Error::Protocol("bad slot data".into()));
    }
    let mut out = [0u8; SLOT_SIZE];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| Error::Protocol("bad hex".into()))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_round_trip() {
        for a in [
            Action::None,
            Action::Key { mods: MOD_CTRL | MOD_SHIFT, code: 0x10 },
            Action::Media(0x00CD),
            Action::Text("hello world".into()),
            Action::App,
        ] {
            assert_eq!(Action::decode(&a.encode()), a);
        }
    }

    #[test]
    fn text_is_clamped_and_ascii() {
        let long = "é".repeat(5) + &"a".repeat(40);
        match Action::decode(&Action::Text(long).encode()) {
            Action::Text(t) => assert_eq!(t.len(), MAX_TEXT),
            _ => panic!(),
        }
    }

    #[test]
    fn events_parse() {
        assert_eq!(parse_event("K 3 1"), Some(Event::Down(3)));
        assert_eq!(parse_event("K 14 0"), Some(Event::Up(14)));
        assert_eq!(parse_event("K 15 1"), None);
        assert_eq!(parse_event("OK 3"), None);
    }
}
