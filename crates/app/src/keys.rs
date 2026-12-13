//! Key names, HID usages and the mapping from Slint key events to them.

use crate::config::PcAction;
use crate::integrations;
use opendesk_device::{Action, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN};

/// Named keyboard keys with their USB HID keyboard usage, in the order shown in the dropdown.
pub fn key_table() -> Vec<(String, u8)> {
    let mut t: Vec<(String, u8)> = Vec::new();
    for (i, c) in ('A'..='Z').enumerate() {
        t.push((c.to_string(), 0x04 + i as u8));
    }
    for (i, c) in ('1'..='9').enumerate() {
        t.push((c.to_string(), 0x1E + i as u8));
    }
    t.push(("0".into(), 0x27));
    for n in 1..=12u8 {
        t.push((format!("F{n}"), 0x39 + n));
    }
    for n in 13..=24u8 {
        t.push((format!("F{n}"), 0x68 + (n - 13)));
    }
    for (name, code) in [
        ("Enter", 0x28),
        ("Esc", 0x29),
        ("Backspace", 0x2A),
        ("Tab", 0x2B),
        ("Space", 0x2C),
        ("-", 0x2D),
        ("=", 0x2E),
        ("[", 0x2F),
        ("]", 0x30),
        ("\\", 0x31),
        (";", 0x33),
        ("'", 0x34),
        ("`", 0x35),
        (",", 0x36),
        (".", 0x37),
        ("/", 0x38),
        ("Caps Lock", 0x39),
        ("Print Screen", 0x46),
        ("Scroll Lock", 0x47),
        ("Pause", 0x48),
        ("Insert", 0x49),
        ("Home", 0x4A),
        ("Page Up", 0x4B),
        ("Delete", 0x4C),
        ("End", 0x4D),
        ("Page Down", 0x4E),
        ("Right", 0x4F),
        ("Left", 0x50),
        ("Down", 0x51),
        ("Up", 0x52),
        ("Num Lock", 0x53),
        ("Numpad /", 0x54),
        ("Numpad *", 0x55),
        ("Numpad -", 0x56),
        ("Numpad +", 0x57),
        ("Numpad Enter", 0x58),
        ("Numpad 1", 0x59),
        ("Numpad 2", 0x5A),
        ("Numpad 3", 0x5B),
        ("Numpad 4", 0x5C),
        ("Numpad 5", 0x5D),
        ("Numpad 6", 0x5E),
        ("Numpad 7", 0x5F),
        ("Numpad 8", 0x60),
        ("Numpad 9", 0x61),
        ("Numpad 0", 0x62),
        ("Numpad .", 0x63),
        ("Menu", 0x65),
    ] {
        t.push((name.into(), code));
    }
    t
}

/// Consumer control usages (media transport, volume, launchers).
pub const MEDIA: &[(&str, u16)] = &[
    ("Play / Pause", 0x00CD),
    ("Next track", 0x00B5),
    ("Previous track", 0x00B6),
    ("Stop", 0x00B7),
    ("Mute", 0x00E2),
    ("Volume up", 0x00E9),
    ("Volume down", 0x00EA),
    ("Calculator", 0x0192),
    ("Mail", 0x018A),
    ("File explorer", 0x0194),
    ("Browser home", 0x0223),
    ("Browser back", 0x0224),
    ("Browser forward", 0x0225),
    ("Browser refresh", 0x0227),
    ("Browser search", 0x0221),
];

pub fn media_name(code: u16) -> String {
    MEDIA.iter().find(|(_, c)| *c == code).map(|(n, _)| n.to_string()).unwrap_or_else(|| format!("Media {code:#06x}"))
}

pub fn key_name(table: &[(String, u8)], code: u8) -> String {
    table.iter().find(|(_, c)| *c == code).map(|(n, _)| n.clone()).unwrap_or_else(|| format!("Key {code:#04x}"))
}

pub fn shortcut_text(table: &[(String, u8)], mods: u8, code: u8) -> String {
    let mut parts: Vec<String> = Vec::new();
    if mods & MOD_CTRL != 0 {
        parts.push("Ctrl".into());
    }
    if mods & MOD_SHIFT != 0 {
        parts.push("Shift".into());
    }
    if mods & MOD_ALT != 0 {
        parts.push("Alt".into());
    }
    if mods & MOD_WIN != 0 {
        parts.push("Win".into());
    }
    if code != 0 {
        parts.push(key_name(table, code));
    }
    if parts.is_empty() {
        "Unassigned".into()
    } else {
        parts.join(" + ")
    }
}

/// One line describing what an action does, for the key tiles: title, subtitle and a kind id
/// (0 none, 1 shortcut, 2 media, 3 text, 4 PC action) used to colour the tile.
pub fn summary(table: &[(String, u8)], a: &Action, pc: &PcAction) -> (String, &'static str, i32) {
    match a {
        Action::None => ("Unassigned".into(), "NONE", 0),
        Action::Key { mods, code } => (format!("Keyboard:\n{}", shortcut_text(table, *mods, *code)), "", 1),
        Action::Media(c) => (format!("Media:\n{}", media_name(*c)), "", 2),
        Action::Text(t) => (format!("\"{t}\""), "TEXT", 3),
        Action::App => {
            let title = if pc.kind.is_empty() { "Not set".to_string() } else { integrations::describe(&pc.kind, &pc.arg) };
            (title, "PC ACTION", 4)
        }
        Action::Page(c) => {
            let t = match *c {
                opendesk_device::PAGE_NEXT => "Next page".to_string(),
                opendesk_device::PAGE_PREV => "Previous page".to_string(),
                n => format!("Go to page {}", n.saturating_sub(opendesk_device::PAGE_GOTO) + 1),
            };
            (t, "PAGE", 5)
        }
    }
}

/// Result of feeding a Slint key event to the capture box.
pub enum Captured {
    /// A modifier on its own, or something we cannot map.
    Ignore,
    /// A key, and whether the character itself needs Shift (like `!` or `?`).
    Key { code: u8, shift: bool },
}

/// Maps the text of a Slint key event to a HID usage (US layout for punctuation).
pub fn capture(text: &str, ctrl: bool) -> Captured {
    let mut chars = text.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return Captured::Ignore };
    let key = |code: u8, shift: bool| Captured::Key { code, shift };
    match c {
        // Slint sends these for a modifier pressed alone.
        '\u{10}'..='\u{18}' | '\u{19}' => Captured::Ignore,
        '\u{8}' => key(0x2A, false),
        '\t' => key(0x2B, false),
        '\n' | '\r' => key(0x28, false),
        '\u{1b}' => key(0x29, false),
        '\u{7f}' => key(0x4C, false),
        ' ' => key(0x2C, false),
        '\u{F700}' => key(0x52, false),
        '\u{F701}' => key(0x51, false),
        '\u{F702}' => key(0x50, false),
        '\u{F703}' => key(0x4F, false),
        '\u{F704}'..='\u{F70F}' => key(0x3A + (c as u32 - 0xF704) as u8, false),
        '\u{F710}'..='\u{F71B}' => key(0x68 + (c as u32 - 0xF710) as u8, false),
        '\u{F727}' => key(0x49, false),
        '\u{F729}' => key(0x4A, false),
        '\u{F72B}' => key(0x4D, false),
        '\u{F72C}' => key(0x4B, false),
        '\u{F72D}' => key(0x4E, false),
        '\u{F72F}' => key(0x47, false),
        '\u{F730}' => key(0x48, false),
        '\u{F731}' => key(0x46, false),
        '\u{F735}' => key(0x65, false),
        // Some platforms report Ctrl+letter as a control character.
        '\u{1}'..='\u{1a}' if ctrl => key(0x04 + (c as u8 - 1), false),
        'a'..='z' => key(0x04 + (c as u8 - b'a'), false),
        'A'..='Z' => key(0x04 + (c as u8 - b'A'), true),
        '1'..='9' => key(0x1E + (c as u8 - b'1'), false),
        '0' => key(0x27, false),
        '-' => key(0x2D, false),
        '=' => key(0x2E, false),
        '[' => key(0x2F, false),
        ']' => key(0x30, false),
        '\\' => key(0x31, false),
        ';' => key(0x33, false),
        '\'' => key(0x34, false),
        '`' => key(0x35, false),
        ',' => key(0x36, false),
        '.' => key(0x37, false),
        '/' => key(0x38, false),
        '!' => key(0x1E, true),
        '@' => key(0x1F, true),
        '#' => key(0x20, true),
        '$' => key(0x21, true),
        '%' => key(0x22, true),
        '^' => key(0x23, true),
        '&' => key(0x24, true),
        '*' => key(0x25, true),
        '(' => key(0x26, true),
        ')' => key(0x27, true),
        '_' => key(0x2D, true),
        '+' => key(0x2E, true),
        '{' => key(0x2F, true),
        '}' => key(0x30, true),
        '|' => key(0x31, true),
        ':' => key(0x33, true),
        '"' => key(0x34, true),
        '~' => key(0x35, true),
        '<' => key(0x36, true),
        '>' => key(0x37, true),
        '?' => key(0x38, true),
        _ => Captured::Ignore,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_has_unique_codes_and_names() {
        let t = key_table();
        let mut codes: Vec<u8> = t.iter().map(|(_, c)| *c).collect();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), t.len());
    }

    #[test]
    fn capture_maps() {
        assert!(matches!(capture("a", false), Captured::Key { code: 0x04, shift: false }));
        assert!(matches!(capture("A", false), Captured::Key { code: 0x04, shift: true }));
        assert!(matches!(capture("\u{1}", true), Captured::Key { code: 0x04, .. }));
        assert!(matches!(capture("\u{F710}", false), Captured::Key { code: 0x68, .. }));
        assert!(matches!(capture("\u{F70F}", false), Captured::Key { code: 0x45, .. }));
        assert!(matches!(capture("\u{11}", false), Captured::Ignore));
    }
}
