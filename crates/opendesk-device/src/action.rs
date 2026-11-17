//! What an input does, and how it is stored in a device slot (see docs/PROTOCOL-v2.md).

pub const MOD_CTRL: u8 = 1;
pub const MOD_SHIFT: u8 = 2;
pub const MOD_ALT: u8 = 4;
pub const MOD_WIN: u8 = 8;

/// Typed text limit on a v1 device (32 byte slots).
pub const MAX_TEXT: usize = 27;
/// Bytes before the text in a slot.
const TEXT_AT: usize = 5;

/// Page action codes (slot bytes 2-3).
pub const PAGE_NEXT: u16 = 0;
pub const PAGE_PREV: u16 = 1;
pub const PAGE_GOTO: u16 = 2;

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
    /// Page change on the device: `PAGE_NEXT`, `PAGE_PREV` or `PAGE_GOTO + n`.
    Page(u16),
}

/// How much text a slot of this size can hold.
pub fn max_text(slot_size: usize) -> usize {
    slot_size.saturating_sub(TEXT_AT)
}

impl Action {
    pub fn page_goto(n: usize) -> Action {
        Action::Page(PAGE_GOTO + n as u16)
    }

    pub fn encode(&self, slot_size: usize) -> Vec<u8> {
        let mut b = vec![0u8; slot_size.max(16)];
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
                let limit = max_text(b.len());
                let bytes: Vec<u8> = t.bytes().filter(|c| (0x20..0x7F).contains(c)).take(limit).collect();
                b[4] = bytes.len() as u8;
                b[TEXT_AT..TEXT_AT + bytes.len()].copy_from_slice(&bytes);
            }
            Action::App => b[0] = 4,
            Action::Page(c) => {
                b[0] = 5;
                b[2..4].copy_from_slice(&c.to_le_bytes());
            }
        }
        b
    }

    pub fn decode(b: &[u8]) -> Action {
        if b.len() < 16 {
            return Action::None;
        }
        match b[0] {
            1 => Action::Key { mods: b[1] & 0x0F, code: b[2] },
            2 => Action::Media(u16::from_le_bytes([b[2], b[3]])),
            3 => {
                let n = (b[4] as usize).min(max_text(b.len()));
                Action::Text(String::from_utf8_lossy(&b[TEXT_AT..TEXT_AT + n]).into_owned())
            }
            4 => Action::App,
            5 => Action::Page(u16::from_le_bytes([b[2], b[3]])),
            _ => Action::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_at_every_slot_size() {
        for size in [16, 24, 32, 64] {
            for a in [
                Action::None,
                Action::Key { mods: MOD_CTRL | MOD_SHIFT, code: 0x10 },
                Action::Media(0x00CD),
                Action::Text("hello".into()),
                Action::App,
                Action::Page(PAGE_NEXT),
                Action::page_goto(3),
            ] {
                assert_eq!(Action::decode(&a.encode(size)), a, "size {size}");
            }
        }
    }

    #[test]
    fn text_is_clamped_to_the_slot() {
        let long = "a".repeat(100);
        for size in [16, 24, 32] {
            match Action::decode(&Action::Text(long.clone()).encode(size)) {
                Action::Text(t) => assert_eq!(t.len(), max_text(size)),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn text_drops_non_ascii() {
        match Action::decode(&Action::Text("é a".into()).encode(24)) {
            Action::Text(t) => assert_eq!(t, " a"),
            other => panic!("{other:?}"),
        }
    }
}
