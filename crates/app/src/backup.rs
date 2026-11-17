//! Export and import of the whole setup in one human readable file (`.opendesk`).
//!
//! The file holds the app settings (device names, labels, PC actions, integration hosts) and, for every
//! deck that was connected at export time, its stored keys and layout. Passwords and secrets are never
//! written: the file is safe to keep in a cloud folder or share.
//!
//!     opendesk-export 1
//!     <app config lines: dev / label / pc / set>
//!     device <id> <protocol> <slot_size> <keys> <pages> <encoders> <name>
//!     descriptor <id> <hex>
//!     slot <id> <index> <hex>
//!     image <file name> <base64>        (pictures used as key icons)

use crate::config::Config;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use opendesk_device::Action;

pub const HEADER: &str = "opendesk-export 1";

#[derive(Clone, Debug, PartialEq)]
pub struct DeviceSnapshot {
    pub id: String,
    pub name: String,
    pub protocol: u32,
    pub slot_size: usize,
    pub keys: usize,
    pub pages: usize,
    pub encoders: usize,
    /// Raw descriptor bytes (v2 devices only).
    pub descriptor: Option<Vec<u8>>,
    pub slots: Vec<Action>,
}

#[derive(Debug)]
pub struct Backup {
    pub cfg: Config,
    pub devices: Vec<DeviceSnapshot>,
    /// Imported pictures used as key icons: (`file:<name>`, bytes).
    pub images: Vec<(String, Vec<u8>)>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()).collect()
}

pub fn export(cfg: &Config, devices: &[DeviceSnapshot], images: &[(String, Vec<u8>)]) -> String {
    let mut out = String::from(HEADER);
    out.push('\n');
    out.push_str(&cfg.serialize_for_export());
    for d in devices {
        let name = d.name.replace(['\t', '\r', '\n', ' '], "_");
        out.push_str(&format!(
            "device\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            d.id, d.protocol, d.slot_size, d.keys, d.pages, d.encoders, name
        ));
        if let Some(desc) = &d.descriptor {
            out.push_str(&format!("descriptor\t{}\t{}\n", d.id, hex(desc)));
        }
        for (i, a) in d.slots.iter().enumerate() {
            if *a != Action::None {
                out.push_str(&format!("slot\t{}\t{i}\t{}\n", d.id, hex(&a.encode(d.slot_size))));
            }
        }
    }
    for (name, bytes) in images {
        out.push_str(&format!("image\t{name}\t{}\n", B64.encode(bytes)));
    }
    out
}

pub fn parse(text: &str) -> Result<Backup, String> {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some(HEADER) {
        return Err("This is not an OpenDesk export file (or it is from a newer version).".into());
    }
    let mut cfg_lines = String::new();
    let mut devices: Vec<DeviceSnapshot> = Vec::new();
    let mut images: Vec<(String, Vec<u8>)> = Vec::new();
    for line in lines {
        let f: Vec<&str> = line.split('\t').collect();
        match f.first().copied() {
            Some("device") if f.len() >= 8 => devices.push(DeviceSnapshot {
                id: f[1].to_string(),
                protocol: f[2].parse().unwrap_or(1),
                slot_size: f[3].parse().unwrap_or(32),
                keys: f[4].parse().unwrap_or(0),
                pages: f[5].parse().unwrap_or(1),
                encoders: f[6].parse().unwrap_or(0),
                name: f[7].replace('_', " "),
                descriptor: None,
                slots: Vec::new(),
            }),
            Some("descriptor") if f.len() == 3 => {
                if let Some(d) = devices.iter_mut().find(|d| d.id == f[1]) {
                    d.descriptor = unhex(f[2]);
                }
            }
            Some("image") if f.len() == 3 => {
                // Only names this app could have made, and only data that decodes.
                if let (true, Ok(bytes)) = (crate::icons::valid_user_name(f[1].strip_prefix("file:").unwrap_or("")), B64.decode(f[2])) {
                    images.push((f[1].to_string(), bytes));
                }
            }
            Some("slot") if f.len() == 4 => {
                let (Some(d), Ok(i), Some(bytes)) = (devices.iter_mut().find(|d| d.id == f[1]), f[2].parse::<usize>(), unhex(f[3])) else {
                    continue;
                };
                if i > 4096 {
                    continue;
                }
                if d.slots.len() <= i {
                    d.slots.resize(i + 1, Action::None);
                }
                d.slots[i] = Action::decode(&bytes);
            }
            _ => {
                cfg_lines.push_str(line);
                cfg_lines.push('\n');
            }
        }
    }
    Ok(Backup { cfg: Config::parse(&cfg_lines), devices, images })
}

/// Which connected deck a deck in the file should be applied to: the same id if it is connected, else the
/// only connected deck when the file has exactly one deck, else nothing.
pub fn target_for(file_id: &str, file_device_count: usize, connected: &[String]) -> Option<String> {
    if connected.iter().any(|c| c == file_id) {
        return Some(file_id.to_string());
    }
    if file_device_count == 1 && connected.len() == 1 {
        return Some(connected[0].clone());
    }
    None
}

/// Today's date as `YYYY-MM-DD` (UTC), for the default file name.
pub fn today() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let days = (secs / 86_400) as i64;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PcAction;

    fn sample() -> (Config, Vec<DeviceSnapshot>) {
        let mut c = Config::default();
        c.names.insert("B7936151".into(), "Desk Pico".into());
        c.set_label("B7936151", 2, "Mute");
        c.set_pc("B7936151", 2, PcAction { kind: "discord.mute".into(), arg: String::new() });
        c.obs.host = "192.168.1.5".into();
        c.obs.password = "secret-password".into();
        c.discord.client_secret = "very-secret".into();
        let d = DeviceSnapshot {
            id: "B7936151".into(),
            name: "Desk Pico".into(),
            protocol: 2,
            slot_size: 32,
            keys: 15,
            pages: 2,
            encoders: 0,
            descriptor: Some(opendesk_device::Descriptor::factory_promicro().to_bytes().unwrap()),
            slots: vec![
                Action::Key { mods: 3, code: 4 },
                Action::None,
                Action::App,
                Action::Text("hi there".into()),
                Action::Page(0),
            ],
        };
        (c, vec![d])
    }

    #[test]
    fn round_trip() {
        let (c, d) = sample();
        let text = export(&c, &d, &[]);
        let b = parse(&text).unwrap();
        assert_eq!(b.devices.len(), 1);
        assert_eq!(b.devices[0].slots, d[0].slots);
        assert_eq!(b.devices[0].descriptor, d[0].descriptor);
        assert_eq!(b.devices[0].name, "Desk Pico");
        assert_eq!(b.cfg.label("B7936151", 2), "Mute");
        assert_eq!(b.cfg.pc_action("B7936151", 2).kind, "discord.mute");
        assert_eq!(b.cfg.obs.host, "192.168.1.5");
    }

    #[test]
    fn secrets_are_never_exported() {
        let (c, d) = sample();
        let text = export(&c, &d, &[]);
        assert!(!text.contains("secret-password"));
        assert!(!text.contains("very-secret"));
        assert!(!text.contains("obs_password"));
        assert!(!text.contains("discord_client_secret"));
    }

    #[test]
    fn images_travel_in_the_file() {
        let (c, d) = sample();
        let png_like = vec![0u8, 1, 2, 3, 250, 251, 252];
        let images = vec![("file:0123456789abcdef.png".to_string(), png_like.clone())];
        let text = export(&c, &d, &images);
        let b = parse(&text).unwrap();
        assert_eq!(b.images, images);
        // Names that could point outside the images folder are dropped on the way in.
        let evil = format!("opendesk-export 1\nimage\tfile:../evil.png\t{}\n", B64.encode([1, 2, 3]));
        assert!(parse(&evil).unwrap().images.is_empty());
        let junk = "opendesk-export 1\nimage\tfile:0123456789abcdef.png\t!!!notbase64!!!\n";
        assert!(parse(junk).unwrap().images.is_empty());
    }

    #[test]
    fn rejects_other_files() {
        assert!(parse("hello").is_err());
        assert!(parse("opendesk-export 9\n").is_err());
        assert!(parse("").is_err());
    }

    #[test]
    fn tolerates_garbage_lines() {
        let b = parse("opendesk-export 1\nslot\tnope\t1\tzz\nwhatever\n\n").unwrap();
        assert!(b.devices.is_empty());
    }

    #[test]
    fn picks_the_target_deck() {
        let conn = vec!["AAAA".to_string(), "BBBB".to_string()];
        assert_eq!(target_for("BBBB", 2, &conn), Some("BBBB".into()));
        assert_eq!(target_for("CCCC", 2, &conn), None);
        assert_eq!(target_for("CCCC", 1, &conn), None);
        assert_eq!(target_for("CCCC", 1, &["AAAA".to_string()]), Some("AAAA".into()));
        assert_eq!(target_for("v1", 2, &["AAAA".to_string()]), None);
    }

    #[test]
    fn dates() {
        assert_eq!(today().len(), 10);
        assert!(today().starts_with("20"));
    }
}
