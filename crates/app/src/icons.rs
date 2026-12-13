//! Key icons: the embedded Material Symbols library, colours, and sensible defaults for actions.

use crate::config::PcAction;
use crate::discord;
use opendesk_device::Action;

include!(concat!(env!("OUT_DIR"), "/icon_table.rs"));

/// Colours offered for icons and backgrounds (hex, no `#`).
pub const PALETTE: [&str; 10] = ["FFFFFF", "3B8CFF", "A56BFF", "F5A524", "3DDC84", "FF6B9D", "FF5A52", "8A909B", "1B1E24", "0B0C0E"];

/// How a key looks: a Material icon name or an imported image (`file:<name>`), plus colours (hex, no `#`).
/// Empty colours mean "not used".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconSpec {
    pub name: String,
    pub fg: String,
    pub bg: String,
    /// End colour of a background gradient (the gradient runs from `bg` to `bg2`).
    pub bg2: String,
    pub border: String,
    /// 0 small, 1 medium, 2 large.
    pub size: u8,
    /// A few characters shown as a badge on the icon, for example a number.
    pub text: String,
}

impl Default for IconSpec {
    fn default() -> Self {
        IconSpec { name: String::new(), fg: String::new(), bg: String::new(), bg2: String::new(), border: String::new(), size: 1, text: String::new() }
    }
}

impl IconSpec {
    pub fn new(name: &str, fg: &str) -> IconSpec {
        IconSpec { name: name.to_string(), fg: fg.to_string(), ..IconSpec::default() }
    }

    /// The badge text kept to what fits: up to six printable ASCII characters.
    pub fn clean_text(s: &str) -> String {
        s.chars().filter(|c| (' '..='~').contains(c)).take(6).collect()
    }

    pub fn is_image(&self) -> bool {
        self.name.starts_with("file:")
    }

    /// Icon height as a fraction of the key.
    pub fn scale(&self) -> f32 {
        let i = self.size.min(2) as usize;
        if self.is_image() {
            [0.42, 0.52, 0.62][i]
        } else {
            [0.30, 0.40, 0.50][i]
        }
    }
}

// ---- imported images ----

const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;
const IMAGE_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "svg", "bmp", "gif"];

/// Where imported images live: next to the settings file.
pub fn user_dir() -> Option<std::path::PathBuf> {
    crate::config::path().map(|p| p.with_file_name("icons"))
}

/// A stored image's file name: 16 hex digits and an allowed extension. Anything else is refused, so a
/// settings or export file can never point outside the images folder.
pub fn valid_user_name(file: &str) -> bool {
    let Some((stem, ext)) = file.rsplit_once('.') else { return false };
    stem.len() == 16 && stem.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) && IMAGE_EXTENSIONS.contains(&ext)
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Stores image bytes in `dir` under their content hash; returns the icon name (`file:<hash>.<ext>`).
/// The image must decode, so a broken file never becomes a blank key.
pub fn store_bytes(dir: &std::path::Path, bytes: &[u8], ext: &str) -> Result<String, String> {
    let ext = ext.to_lowercase();
    if !IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        return Err("Use a PNG, JPG, SVG, BMP or GIF image.".into());
    }
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return Err("The image must be smaller than 2 MB.".into());
    }
    let file = format!("{:016x}.{ext}", fnv(bytes));
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join(&file);
    if !path.exists() {
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    }
    if slint::Image::load_from_path(&path).is_err() {
        let _ = std::fs::remove_file(&path);
        return Err("That file could not be read as an image.".into());
    }
    Ok(format!("file:{file}"))
}

/// Copies a picked image file into the images folder.
pub fn import_image(src: &std::path::Path) -> Result<String, String> {
    let dir = user_dir().ok_or("No settings folder.")?;
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("").to_string();
    let bytes = std::fs::read(src).map_err(|e| format!("Could not read the file: {e}"))?;
    store_bytes(&dir, &bytes, &ext)
}

/// Writes an image that came from an import file, under the name it had.
pub fn store_named(name: &str, bytes: &[u8]) -> Result<(), String> {
    let file = name.strip_prefix("file:").unwrap_or(name);
    if !valid_user_name(file) {
        return Err("bad image name".into());
    }
    let ext = file.rsplit('.').next().unwrap_or("");
    let stored = store_bytes(&user_dir().ok_or("No settings folder.")?, bytes, ext)?;
    // The content hash must match the name, or the file was altered.
    if stored != format!("file:{file}") {
        if let Some(d) = user_dir() {
            if let Some(f) = stored.strip_prefix("file:") {
                let _ = std::fs::remove_file(d.join(f));
            }
        }
        return Err("image does not match its name".into());
    }
    Ok(())
}

/// The bytes of a stored image, for export.
pub fn read_user_image(name: &str) -> Option<Vec<u8>> {
    let file = name.strip_prefix("file:")?;
    if !valid_user_name(file) {
        return None;
    }
    std::fs::read(user_dir()?.join(file)).ok()
}

/// Names (`file:...`) of every stored image, newest first.
pub fn list_user() -> Vec<String> {
    let Some(dir) = user_dir() else { return Vec::new() };
    let mut v: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let n = e.file_name().to_str()?.to_string();
                    valid_user_name(&n).then(|| (e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), format!("file:{n}")))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().map(|(_, n)| n).collect()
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
    if let Some(file) = name.strip_prefix("file:") {
        if !valid_user_name(file) {
            return None;
        }
        return slint::Image::load_from_path(&user_dir()?.join(file)).ok();
    }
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
        Action::None => None,
        Action::Key { .. } => i("keycap"),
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
            "screen.back" => i("arrow_back"),
            "screen.forward" => i("check"),
            "screen.page.next" => i("arrow_forward"),
            "screen.page.prev" => i("arrow_back"),
            "screen.option.next" => i("arrow_downward"),
            "screen.option.prev" => i("arrow_upward"),
            "discord.mute" if discord.connected && discord.mute => Some(IconSpec::new("mic_off", "FF5A52")),
            "discord.mute" => i("mic"),
            "discord.deafen" if discord.connected && discord.deaf => Some(IconSpec::new("headset_off", "FF5A52")),
            "discord.deafen" => i("headphones"),
            "system.lock" => i("lock"),
            "system.sleep" => i("bedtime"),
            "keylight.toggle" | "hue.toggle" => i("lightbulb"),
            "keylight.on" | "hue.on" => Some(IconSpec::new("lightbulb", "FFD65A")),
            "keylight.off" | "hue.off" => i("toggle_off"),
            "keylight.bright.up" | "hue.bright.up" => i("brightness_high"),
            "keylight.bright.down" | "hue.bright.down" => i("brightness_low"),
            "keylight.temp.warmer" => Some(IconSpec::new("sunny", "FFB35A")),
            "keylight.temp.cooler" => Some(IconSpec::new("light_mode", "8CC8FF")),
            "ha.toggle" => i("toggle_on"),
            "ha.on" => Some(IconSpec::new("toggle_on", "4CD964")),
            "ha.off" => i("toggle_off"),
            "ha.scene" => i("palette"),
            "ha.script" => i("play_arrow"),
            "ha.service" => i("code"),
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
        let d = discord::State { connected: true, mute: true, deaf: true, status: String::new(), ..Default::default() };
        for a in &actions {
            let s = default_for(a, &PcAction::default(), &d).unwrap();
            assert!(svg(&s.name).is_some(), "{}", s.name);
        }
        for c in [0xCD, 0xB5, 0xB6, 0xB7, 0xE2, 0xE9, 0xEA, 0x18A, 0x194, 0x223, 0x224, 0x225, 0x227, 0x221] {
            let s = default_for(&Action::Media(c), &PcAction::default(), &d).unwrap();
            assert!(svg(&s.name).is_some(), "{}", s.name);
        }
        for k in crate::integrations::KINDS.iter().map(|k| k.id) {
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

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("opendesk-icons-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn imported_images_are_validated_and_deduplicated() {
        let dir = temp_dir("store");
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#;
        let a = store_bytes(&dir, svg, "SVG").unwrap();
        let b = store_bytes(&dir, svg, "svg").unwrap();
        assert_eq!(a, b);
        assert!(a.starts_with("file:") && valid_user_name(a.strip_prefix("file:").unwrap()));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert!(store_bytes(&dir, b"not an image", "png").is_err(), "broken files are refused");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "and leave nothing behind");
        assert!(store_bytes(&dir, svg, "exe").is_err());
        assert!(store_bytes(&dir, &vec![0u8; MAX_IMAGE_BYTES + 1], "png").is_err());
        assert!(store_bytes(&dir, b"", "png").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_names_cannot_escape_the_folder() {
        assert!(valid_user_name("0123456789abcdef.png"));
        assert!(!valid_user_name("../0123456789abcdef.png"));
        assert!(!valid_user_name("0123456789abcdef.exe"));
        assert!(!valid_user_name("0123456789ABCDEF.png"));
        assert!(!valid_user_name("short.png"));
        assert!(!valid_user_name("..\\evil.png"));
        assert!(load("file:../x.png").is_none());
    }

    #[test]
    fn size_changes_the_scale() {
        let mut g = IconSpec::new("mic", "FFFFFF");
        let mut f = IconSpec::new("file:0123456789abcdef.png", "");
        let (g1, f1) = (g.scale(), f.scale());
        g.size = 2;
        f.size = 0;
        assert!(g.scale() > g1);
        assert!(f.scale() < f1);
        assert!(f1 > g1, "images fill more of the key than glyphs");
        assert!(f.is_image() && !g.is_image());
    }

    #[test]
    fn svgs_load_as_images() {
        for n in ["mic", "volume_up", "fiber_manual_record"] {
            assert!(load(n).is_some(), "{n}");
        }
    }
}
