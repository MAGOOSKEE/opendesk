//! Key icons: the embedded Material Symbols library, colours, and sensible defaults for actions.

use crate::config::PcAction;
use crate::discord;
use opendesk_device::Action;

include!(concat!(env!("OUT_DIR"), "/icon_table.rs"));

/// Colours offered for icons and backgrounds (hex, no `#`).
pub const PALETTE: [&str; 10] = ["FFFFFF", "3B8CFF", "A56BFF", "F5A524", "3DDC84", "FF6B9D", "FF5A52", "8A909B", "1B1E24", "0B0C0E"];

/// A key's icon: a Material icon name, its colour and an optional background (both hex, no `#`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IconSpec {
    pub name: String,
    pub fg: String,
    pub bg: String,
}

impl IconSpec {
    pub fn new(name: &str, fg: &str) -> IconSpec {
        IconSpec { name: name.to_string(), fg: fg.to_string(), bg: String::new() }
    }
}

pub fn svg(name: &str) -> Option<&'static [u8]> {
    ICON_DATA.iter().find(|(n, _)| *n == name).map(|(_, d)| *d)
}

#[cfg(test)]
pub fn count() -> usize {
    ICON_DATA.len()
}

/// Icon names matching a search (every icon when the query is empty). Spaces match underscores.
pub fn search(q: &str) -> Vec<&'static str> {
    let q = q.trim().to_lowercase().replace(' ', "_");
    ICON_DATA.iter().map(|(n, _)| *n).filter(|n| q.is_empty() || n.contains(&q)).collect()
}

pub fn load(name: &str) -> Option<slint::Image> {
    slint::Image::load_from_svg_data(svg(name)?).ok()
}

/// `RRGGBB` to a colour; anything else is white.
pub fn color(hex: &str) -> slint::Color {
    let h = hex.trim_start_matches('#');
    if h.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (u8::from_str_radix(&h[0..2], 16), u8::from_str_radix(&h[2..4], 16), u8::from_str_radix(&h[4..6], 16)) {
            return slint::Color::from_rgb_u8(r, g, b);
        }
    }
    slint::Color::from_rgb_u8(255, 255, 255)
}

pub fn valid_hex(s: &str) -> bool {
    s.len() == 6 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// The icon a key gets when the user has not chosen one.
pub fn default_for(action: &Action, pc: &PcAction, discord: &discord::State) -> Option<IconSpec> {
    let i = |n: &str| Some(IconSpec::new(n, "FFFFFF"));
    match action {
        Action::None | Action::Key { .. } => None,
        Action::Text(_) => i("text_fields"),
        Action::Media(c) => match *c {
            0x00CD => i("play_arrow"),
            0x00B5 => i("skip_next"),
            0x00B6 => i("skip_previous"),
            0x00B7 => i("stop"),
            0x00E2 => i("volume_off"),
            0x00E9 => i("volume_up"),
            0x00EA => i("volume_down"),
            0x018A => i("mail"),
            0x0194 => i("folder"),
            0x0223 => i("home"),
            0x0224 => i("arrow_back"),
            0x0225 => i("arrow_forward"),
            0x0227 => i("refresh"),
            0x0221 => i("search"),
            _ => None,
        },
        Action::Page(c) => match *c {
            opendesk_device::PAGE_NEXT => i("arrow_forward"),
            opendesk_device::PAGE_PREV => i("arrow_back"),
            _ => i("layers"),
        },
        Action::App => match pc.kind.as_str() {
            "launch" => i("open_in_new"),
            "obs.scene" => i("movie"),
            "obs.record" => Some(IconSpec::new("fiber_manual_record", "FF5A52")),
            "obs.stream" => i("cast"),
            "obs.mute" => i("mic_off"),
            "obs.replay" => i("save"),
            "obs.vcam" => i("videocam"),
            "discord.mute" if discord.connected && discord.mute => Some(IconSpec::new("mic_off", "FF5A52")),
            "discord.mute" => i("mic"),
            "discord.deafen" if discord.connected && discord.deaf => Some(IconSpec::new("headset_off", "FF5A52")),
            "discord.deafen" => i("headphones"),
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_is_embedded() {
        assert!(count() > 200, "{} icons", count());
        assert!(svg("mic").unwrap().starts_with(b"<svg"));
        assert!(svg("does_not_exist").is_none());
    }

    #[test]
    fn search_finds_by_name() {
        assert!(search("mic").contains(&"mic_off"));
        assert!(search("volume up").contains(&"volume_up"));
        assert_eq!(search("").len(), count());
        assert!(search("zzzzzz").is_empty());
    }

    #[test]
    fn every_default_icon_exists() {
        let actions = [
            Action::Text("x".into()),
            Action::Page(opendesk_device::PAGE_NEXT),
            Action::Page(opendesk_device::PAGE_PREV),
            Action::Page(opendesk_device::PAGE_GOTO),
        ];
        let d = discord::State { connected: true, mute: true, deaf: true, status: String::new() };
        for a in &actions {
            let s = default_for(a, &PcAction::default(), &d).unwrap();
            assert!(svg(&s.name).is_some(), "{}", s.name);
        }
        for c in [0xCD, 0xB5, 0xB6, 0xB7, 0xE2, 0xE9, 0xEA, 0x18A, 0x194, 0x223, 0x224, 0x225, 0x227, 0x221] {
            let s = default_for(&Action::Media(c), &PcAction::default(), &d).unwrap();
            assert!(svg(&s.name).is_some(), "{}", s.name);
        }
        for k in ["launch", "obs.scene", "obs.record", "obs.stream", "obs.mute", "obs.replay", "obs.vcam", "discord.mute", "discord.deafen"] {
            for st in [&d, &discord::State::default()] {
                let s = default_for(&Action::App, &PcAction { kind: k.into(), arg: String::new() }, st).unwrap();
                assert!(svg(&s.name).is_some(), "{k}: {}", s.name);
            }
        }
    }

    #[test]
    fn discord_icons_follow_the_live_state() {
        let pc = PcAction { kind: "discord.mute".into(), arg: String::new() };
        let live = discord::State { connected: true, ..Default::default() };
        let muted = discord::State { connected: true, mute: true, ..Default::default() };
        assert_eq!(default_for(&Action::App, &pc, &live).unwrap().name, "mic");
        let m = default_for(&Action::App, &pc, &muted).unwrap();
        assert_eq!((m.name.as_str(), m.fg.as_str()), ("mic_off", "FF5A52"));
    }

    #[test]
    fn colours() {
        assert!(valid_hex("3B8CFF"));
        assert!(!valid_hex("3B8CF"));
        assert!(!valid_hex("GGGGGG"));
        assert_eq!(color("ff0000"), slint::Color::from_rgb_u8(255, 0, 0));
        assert_eq!(color("nope"), slint::Color::from_rgb_u8(255, 255, 255));
        assert_eq!(PALETTE.len(), 10);
    }

    #[test]
    fn svgs_load_as_images() {
        for n in ["mic", "volume_up", "fiber_manual_record"] {
            assert!(load(n).is_some(), "{n}");
        }
    }
}
