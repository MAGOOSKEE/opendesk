//! App-side settings. The key actions live on the deck itself; this file holds what the deck cannot
//! store: tile labels, what the "PC" keys do, and the integration settings.
//!
//! Format, one entry per line, tab separated:
//!   label <i> <text>
//!   pc    <i> <kind> <arg>
//!   set   <name> <value>

use crate::discord;
use opendesk_device::KEY_COUNT;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PcAction {
    pub kind: String,
    pub arg: String,
}

#[derive(Clone, Debug)]
pub struct ObsSettings {
    pub host: String,
    pub port: u16,
    pub password: String,
}

impl Default for ObsSettings {
    fn default() -> Self {
        Self { host: "localhost".into(), port: 4455, password: String::new() }
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub labels: Vec<String>,
    pub pc: Vec<PcAction>,
    pub obs: ObsSettings,
    pub discord: discord::Settings,
    pub start_hidden: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            labels: vec![String::new(); KEY_COUNT],
            pc: vec![PcAction::default(); KEY_COUNT],
            obs: ObsSettings::default(),
            discord: discord::Settings::default(),
            start_hidden: false,
        }
    }
}

pub fn path() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = PathBuf::from(std::env::var_os("APPDATA")?);
    #[cfg(target_os = "macos")]
    let base = PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support");
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let base = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(x) if !x.is_empty() => PathBuf::from(x),
        _ => PathBuf::from(std::env::var_os("HOME")?).join(".config"),
    };
    Some(base.join("OpenDesk").join("config.txt"))
}

impl Config {
    pub fn load() -> Config {
        let text = path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        Config::parse(&text)
    }

    pub fn parse(text: &str) -> Config {
        let mut c = Config::default();
        for line in text.lines() {
            let mut it = line.splitn(4, '\t');
            let Some(kind) = it.next() else { continue };
            match kind {
                "label" | "pc" => {
                    let (Some(i), Some(a)) = (it.next(), it.next()) else { continue };
                    let Ok(i) = i.parse::<usize>() else { continue };
                    if i >= KEY_COUNT {
                        continue;
                    }
                    if kind == "label" {
                        c.labels[i] = a.to_string();
                    } else {
                        c.pc[i] = PcAction { kind: a.to_string(), arg: it.next().unwrap_or("").to_string() };
                    }
                }
                "set" => {
                    let (Some(name), Some(v)) = (it.next(), it.next()) else { continue };
                    match name {
                        "obs_host" => c.obs.host = v.to_string(),
                        "obs_port" => c.obs.port = v.parse().unwrap_or(4455),
                        "obs_password" => c.obs.password = v.to_string(),
                        "discord_client_id" => c.discord.client_id = v.to_string(),
                        "discord_client_secret" => c.discord.client_secret = v.to_string(),
                        "start_hidden" => c.start_hidden = v == "1",
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        c
    }

    pub fn serialize(&self) -> String {
        let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
        let mut out = String::new();
        for i in 0..KEY_COUNT {
            if !self.labels[i].is_empty() {
                out.push_str(&format!("label\t{i}\t{}\n", clean(&self.labels[i])));
            }
            if !self.pc[i].kind.is_empty() {
                out.push_str(&format!("pc\t{i}\t{}\t{}\n", clean(&self.pc[i].kind), clean(&self.pc[i].arg)));
            }
        }
        out.push_str(&format!("set\tobs_host\t{}\n", clean(&self.obs.host)));
        out.push_str(&format!("set\tobs_port\t{}\n", self.obs.port));
        if !self.obs.password.is_empty() {
            out.push_str(&format!("set\tobs_password\t{}\n", clean(&self.obs.password)));
        }
        if !self.discord.client_id.is_empty() {
            out.push_str(&format!("set\tdiscord_client_id\t{}\n", clean(&self.discord.client_id)));
        }
        if !self.discord.client_secret.is_empty() {
            out.push_str(&format!("set\tdiscord_client_secret\t{}\n", clean(&self.discord.client_secret)));
        }
        out.push_str(&format!("set\tstart_hidden\t{}\n", if self.start_hidden { 1 } else { 0 }));
        out
    }

    pub fn save(&self) {
        let Some(p) = path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Write then rename so a crash never leaves a half written file.
        let tmp = p.with_extension("tmp");
        if std::fs::write(&tmp, self.serialize()).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut c = Config::default();
        c.labels[3] = "Mute mic".into();
        c.pc[4] = PcAction { kind: "obs.scene".into(), arg: "Gameplay".into() };
        c.pc[5] = PcAction { kind: "obs.record".into(), arg: String::new() };
        c.obs.port = 4456;
        c.obs.password = "p w".into();
        c.discord.client_id = "123".into();
        c.start_hidden = true;
        let d = Config::parse(&c.serialize());
        assert_eq!(d.labels[3], "Mute mic");
        assert_eq!(d.pc[4], c.pc[4]);
        assert_eq!(d.pc[5].kind, "obs.record");
        assert_eq!(d.obs.port, 4456);
        assert_eq!(d.obs.password, "p w");
        assert_eq!(d.discord.client_id, "123");
        assert!(d.start_hidden);
    }
}
