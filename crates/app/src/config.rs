//! App-side settings. The key actions live on the device itself; this file holds what a device cannot
//! store: tile labels, what the "PC" keys do, device names, and the integration settings.
//!
//! Format, one entry per line, tab separated:
//!   dev   <device id> <name>
//!   label <device id> <slot> <text>
//!   pc    <device id> <slot> <kind> <arg>
//!   set   <name> <value>
//! Older files used `label <slot> <text>` and `pc <slot> <kind> <arg>` for the single v1 deck;
//! those load as device `v1`.

use crate::calib::Calib;
use crate::discord;
use crate::icons::IconSpec;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PcAction {
    pub kind: String,
    pub arg: String,
}

/// What turning an encoder does, and how much one click moves a volume (percent of the full range).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncoderMap {
    pub kind: String,
    pub arg: String,
    pub step: u8,
}

impl Default for EncoderMap {
    fn default() -> Self {
        EncoderMap { kind: String::new(), arg: String::new(), step: 2 }
    }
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

#[derive(Clone, Debug, Default)]
pub struct Config {
    /// Device id to the name shown in OpenDesk.
    pub names: HashMap<String, String>,
    pub labels: HashMap<(String, usize), String>,
    pub pc: HashMap<(String, usize), PcAction>,
    pub obs: ObsSettings,
    pub discord: discord::Settings,
    /// Address of the Elgato Key Light that keys talk to unless a key names another.
    pub keylight_host: String,
    pub ha: crate::homeassistant::Settings,
    pub hue: crate::hue::Settings,
    pub start_hidden: bool,
    /// The user does not want OpenDesk to look for new versions by itself.
    pub updates_off: bool,
    /// The sidebar shows icons only.
    pub sidebar_collapsed: bool,
    /// Plugins switched on: id to the hash of the `plugin.json` that was agreed to.
    pub plugins_on: std::collections::BTreeMap<String, String>,
    /// What was typed for each plugin's settings, by (plugin, setting).
    pub plugin_settings: std::collections::BTreeMap<(String, String), String>,
    /// What each slider's readings mean, by (device, slider). Missing means as read.
    pub travel: HashMap<(String, usize), crate::calib::Travel>,
    /// OBS has answered at least once, so its actions are worth offering while it is closed.
    pub obs_linked: bool,
    /// Brightness of deck screens in percent. None means full.
    pub screen_brightness: Option<u8>,
    /// True when the user turned the deck's clicks and beeps off.
    pub sounds_off: bool,
    /// Where a value changed with an encoder is shown: 0 on the deck's screen, or on the monitor when no deck has
    /// one; 1 on both; 2 on the monitor only; 3 nowhere.
    pub value_feedback: u8,
    /// Device designs made in the app and not necessarily written to a board: (id, chip, descriptor bytes).
    pub designs: Vec<(String, String, Vec<u8>)>,
    /// Chosen key icons. A key without an entry gets an automatic one; the name `none` means no icon.
    pub icons: HashMap<(String, usize), IconSpec>,
    /// What each slider controls: (device id, slider index) to a kind and argument.
    pub sliders: HashMap<(String, usize), PcAction>,
    /// What turning each encoder does: (device id, encoder index) to a mapping.
    pub encoders: HashMap<(String, usize), EncoderMap>,
    /// Range and taper of sliders and encoders that control a level. Missing means the full range, linear.
    /// Pages the user made for a Media Display, by device id. A device without an entry shows the default pages.
    pub screen_pages: HashMap<String, Vec<crate::display::PageDef>>,
    /// What each screen of a device with several shows: (device id, screen index) to its mode. Missing means the default.
    pub screen_modes: HashMap<(String, usize), crate::display::ScreenMode>,
    pub slider_cal: HashMap<(String, usize), Calib>,
    pub encoder_cal: HashMap<(String, usize), Calib>,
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

    pub fn label(&self, dev: &str, slot: usize) -> &str {
        self.labels.get(&(dev.to_string(), slot)).map_or("", |s| s.as_str())
    }

    pub fn pc_action(&self, dev: &str, slot: usize) -> PcAction {
        self.pc.get(&(dev.to_string(), slot)).cloned().unwrap_or_default()
    }

    pub fn set_label(&mut self, dev: &str, slot: usize, text: &str) {
        let k = (dev.to_string(), slot);
        if text.trim().is_empty() {
            self.labels.remove(&k);
        } else {
            self.labels.insert(k, text.to_string());
        }
    }

    pub fn encoder(&self, dev: &str, index: usize) -> EncoderMap {
        self.encoders.get(&(dev.to_string(), index)).cloned().unwrap_or_default()
    }

    pub fn set_encoder(&mut self, dev: &str, index: usize, m: EncoderMap) {
        let k = (dev.to_string(), index);
        if m.kind.is_empty() {
            self.encoders.remove(&k);
        } else {
            self.encoders.insert(k, m);
        }
    }

    /// The pages a Media Display shows.
    pub fn pages(&self, dev: &str) -> Vec<crate::display::PageDef> {
        self.screen_pages.get(dev).filter(|p| !p.is_empty()).cloned().unwrap_or_else(crate::display::default_pages)
    }

    pub fn set_pages(&mut self, dev: &str, pages: Vec<crate::display::PageDef>) {
        if pages == crate::display::default_pages() || pages.is_empty() {
            self.screen_pages.remove(dev);
        } else {
            self.screen_pages.insert(dev.to_string(), pages);
        }
    }

    pub fn screen_mode(&self, dev: &str, screen: usize, pages: usize) -> crate::display::ScreenMode {
        match self.screen_modes.get(&(dev.to_string(), screen)) {
            // A page that no longer exists is not an error: it wraps like the screen itself does.
            Some(m) => *m,
            None => crate::display::ScreenMode::default_for(screen, pages),
        }
    }

    pub fn set_screen_mode(&mut self, dev: &str, screen: usize, mode: crate::display::ScreenMode, pages: usize) {
        let k = (dev.to_string(), screen);
        if mode == crate::display::ScreenMode::default_for(screen, pages) {
            self.screen_modes.remove(&k);
        } else {
            self.screen_modes.insert(k, mode);
        }
    }

    pub fn slider_calib(&self, dev: &str, index: usize) -> Calib {
        self.slider_cal.get(&(dev.to_string(), index)).copied().unwrap_or_default()
    }

    pub fn set_slider_calib(&mut self, dev: &str, index: usize, c: Calib) {
        let k = (dev.to_string(), index);
        if c.is_default() {
            self.slider_cal.remove(&k);
        } else {
            self.slider_cal.insert(k, c);
        }
    }

    pub fn encoder_calib(&self, dev: &str, index: usize) -> Calib {
        self.encoder_cal.get(&(dev.to_string(), index)).copied().unwrap_or_default()
    }

    pub fn set_encoder_calib(&mut self, dev: &str, index: usize, c: Calib) {
        let k = (dev.to_string(), index);
        if c.is_default() {
            self.encoder_cal.remove(&k);
        } else {
            self.encoder_cal.insert(k, c);
        }
    }

    pub fn slider(&self, dev: &str, index: usize) -> PcAction {
        self.sliders.get(&(dev.to_string(), index)).cloned().unwrap_or_default()
    }

    pub fn set_slider(&mut self, dev: &str, index: usize, a: PcAction) {
        let k = (dev.to_string(), index);
        if a.kind.is_empty() {
            self.sliders.remove(&k);
        } else {
            self.sliders.insert(k, a);
        }
    }

    pub fn icon(&self, dev: &str, slot: usize) -> Option<&IconSpec> {
        self.icons.get(&(dev.to_string(), slot))
    }

    /// `None` goes back to the automatic icon.
    pub fn set_icon(&mut self, dev: &str, slot: usize, spec: Option<IconSpec>) {
        let k = (dev.to_string(), slot);
        match spec {
            Some(s) if !s.name.is_empty() => {
                self.icons.insert(k, s);
            }
            _ => {
                self.icons.remove(&k);
            }
        }
    }

    pub fn set_pc(&mut self, dev: &str, slot: usize, a: PcAction) {
        let k = (dev.to_string(), slot);
        if a.kind.is_empty() {
            self.pc.remove(&k);
        } else {
            self.pc.insert(k, a);
        }
    }

    /// The name to show for a device: the one the user gave, else the device's own.
    pub fn display_name(&self, dev: &str, device_name: &str) -> String {
        self.names.get(dev).filter(|n| !n.trim().is_empty()).cloned().unwrap_or_else(|| device_name.to_string())
    }

    pub fn parse(text: &str) -> Config {
        let mut c = Config::default();
        for line in text.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            match (f.first().copied(), f.len()) {
                (Some("encoder"), 6) => {
                    if let Ok(i) = f[2].parse() {
                        c.encoders.insert(
                            (f[1].to_string(), i),
                            EncoderMap { kind: f[3].to_string(), arg: f[4].to_string(), step: f[5].parse::<u32>().unwrap_or(2).clamp(1, 25) as u8 },
                        );
                    }
                }
                (Some("screenmode"), 5) => {
                    if let (Ok(n), Ok(p)) = (f[2].parse::<usize>(), f[4].parse::<usize>()) {
                        let mode = match f[3] {
                            "follow" => Some(crate::display::ScreenMode::Follow),
                            "fixed" if p < crate::display::MAX_PAGES => Some(crate::display::ScreenMode::Fixed(p)),
                            _ => None,
                        };
                        if let (Some(m), true) = (mode, n < 4) {
                            c.screen_modes.insert((f[1].to_string(), n), m);
                        }
                    }
                }
                (Some("screenpage"), 4) => {
                    if let Ok(i) = f[2].parse::<usize>() {
                        let pages = c.screen_pages.entry(f[1].to_string()).or_default();
                        if i < crate::display::MAX_PAGES {
                            while pages.len() <= i {
                                pages.push(crate::display::PageDef { name: String::new(), rows: Vec::new() });
                            }
                            pages[i].name = f[3].chars().take(crate::display::MAX_NAME).collect();
                        }
                    }
                }
                (Some("screenrow"), 8) => {
                    if let (Ok(p), Ok(r)) = (f[2].parse::<usize>(), f[3].parse::<usize>()) {
                        if let (Some(w), true) = (crate::display::widget_from_fields(f[4], f[5], f[6], f[7]), p < crate::display::MAX_PAGES && r < crate::display::MAX_ROWS) {
                            let pages = c.screen_pages.entry(f[1].to_string()).or_default();
                            while pages.len() <= p {
                                pages.push(crate::display::PageDef { name: String::new(), rows: Vec::new() });
                            }
                            while pages[p].rows.len() <= r {
                                pages[p].rows.push(crate::display::Widget::Blank);
                            }
                            pages[p].rows[r] = w;
                        }
                    }
                }
                (Some("calib"), 7) => {
                    if let (Ok(i), Ok(min), Ok(max)) = (f[3].parse::<usize>(), f[4].parse::<u8>(), f[5].parse::<u8>()) {
                        let cal = Calib::new(min, max, f[6] == "1");
                        match f[1] {
                            "slider" => drop(c.slider_cal.insert((f[2].to_string(), i), cal)),
                            "encoder" => drop(c.encoder_cal.insert((f[2].to_string(), i), cal)),
                            _ => {}
                        }
                    }
                }
                (Some("slider"), 5) => {
                    if let Ok(i) = f[2].parse() {
                        c.sliders.insert((f[1].to_string(), i), PcAction { kind: f[3].to_string(), arg: f[4].to_string() });
                    }
                }
                (Some("icon"), 6 | 9 | 10) => {
                    if let Ok(slot) = f[2].parse() {
                        let mut spec = IconSpec { name: f[3].to_string(), fg: f[4].to_string(), bg: f[5].to_string(), ..IconSpec::default() };
                        if f.len() >= 9 {
                            spec.bg2 = f[6].to_string();
                            spec.border = f[7].to_string();
                            spec.size = f[8].parse().unwrap_or(1);
                        }
                        if f.len() == 10 {
                            spec.text = IconSpec::clean_text(f[9]);
                        }
                        c.icons.insert((f[1].to_string(), slot), spec);
                    }
                }
                (Some("design"), 4) => {
                    if let Some(bytes) = unhex(f[3]) {
                        c.designs.push((f[1].to_string(), f[2].to_string(), bytes));
                    }
                }
                (Some("dev"), 3) => {
                    c.names.insert(f[1].to_string(), f[2].to_string());
                }
                (Some("label"), 4) => {
                    if let Ok(slot) = f[2].parse() {
                        c.labels.insert((f[1].to_string(), slot), f[3].to_string());
                    }
                }
                (Some("label"), 3) => {
                    if let Ok(slot) = f[1].parse() {
                        c.labels.insert(("v1".to_string(), slot), f[2].to_string());
                    }
                }
                (Some("pc"), 4 | 5) if f[2].parse::<usize>().is_ok() && f.len() == 5 => {
                    c.pc.insert((f[1].to_string(), f[2].parse().unwrap()), PcAction { kind: f[3].to_string(), arg: f[4].to_string() });
                }
                (Some("pc"), 3 | 4) if f[1].parse::<usize>().is_ok() => {
                    // Old single deck format: pc <slot> <kind> [arg]
                    c.pc.insert(
                        ("v1".to_string(), f[1].parse().unwrap()),
                        PcAction { kind: f[2].to_string(), arg: f.get(3).unwrap_or(&"").to_string() },
                    );
                }
                (Some("pc"), 4) => {
                    // New format with an empty argument: pc <dev> <slot> <kind>
                    if let Ok(slot) = f[2].parse() {
                        c.pc.insert((f[1].to_string(), slot), PcAction { kind: f[3].to_string(), arg: String::new() });
                    }
                }
                (Some("set"), 3..) => {
                    let v = f[2..].join("\t");
                    match f[1] {
                        "obs_host" => c.obs.host = v,
                        "obs_port" => c.obs.port = v.parse().unwrap_or(4455),
                        "obs_password" => c.obs.password = v,
                        "discord_client_id" => c.discord.client_id = v,
                        "discord_client_secret" => c.discord.client_secret = v,
                        "keylight_host" => c.keylight_host = v,
                        "ha_url" => c.ha.url = v,
                        "ha_token" => c.ha.token = v,
                        "hue_ip" => c.hue.ip = v,
                        "hue_user" => c.hue.user = v,
                        "screen_brightness" => c.screen_brightness = v.parse::<u32>().ok().map(|p| p.min(100) as u8),
                        "deck_sounds" => c.sounds_off = v == "0",
                        "value_feedback" => c.value_feedback = v.parse::<u8>().unwrap_or(0).min(3),
                        "start_hidden" => c.start_hidden = v == "1",
                        "updates_off" => c.updates_off = v == "1",
                        "sidebar_collapsed" => c.sidebar_collapsed = v == "1",
                        "obs_linked" => c.obs_linked = v == "1",
                        k if k.starts_with("travel:") => {
                            let mut at = k["travel:".len()..].splitn(2, '/');
                            let n: Vec<i32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
                            if let (Some(dev), Some(Ok(i)), [lo, hi, bend, taught @ ..]) = (at.next(), at.next().map(str::parse::<usize>), n.as_slice()) {
                                let mut t = crate::calib::Travel::new(*lo as u16, *hi as u16, *bend);
                                let taught: Vec<u16> = taught.iter().map(|&x| x.clamp(0, 1023) as u16).collect();
                                t.s_curve = v.ends_with(",s");
                                t.taught = taught.try_into().ok().filter(|p: &[u16; crate::calib::POINTS]| crate::calib::check_taught(p).is_ok());
                                c.travel.insert((dev.to_string(), i), t);
                            }
                        }
                        k if k.starts_with("plugin:") => drop(c.plugins_on.insert(k["plugin:".len()..].to_string(), v)),
                        k if k.starts_with("pluginset:") => {
                            if let Some((plugin, key)) = k["pluginset:".len()..].split_once('/') {
                                c.plugin_settings.insert((plugin.to_string(), key.to_string()), v);
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        if c.obs.host.is_empty() {
            c.obs.host = "localhost".into();
        }
        c
    }

    pub fn serialize(&self) -> String {
        self.serialize_with(true)
    }

    /// Everything except passwords and secrets, for the export file.
    pub fn serialize_for_export(&self) -> String {
        self.serialize_with(false)
    }

    fn serialize_with(&self, secrets: bool) -> String {
        let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
        let mut out = String::new();
        let mut names: Vec<_> = self.names.iter().collect();
        names.sort();
        for (id, n) in names {
            out.push_str(&format!("dev\t{}\t{}\n", clean(id), clean(n)));
        }
        for (id, chip, bytes) in &self.designs {
            let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
            out.push_str(&format!("design\t{}\t{}\t{hex}\n", clean(id), clean(chip)));
        }
        let mut labels: Vec<_> = self.labels.iter().collect();
        labels.sort();
        for ((dev, slot), t) in labels {
            out.push_str(&format!("label\t{}\t{slot}\t{}\n", clean(dev), clean(t)));
        }
        let mut icons: Vec<_> = self.icons.iter().collect();
        icons.sort_by(|a, b| a.0.cmp(b.0));
        for ((dev, slot), i) in icons {
            out.push_str(&format!(
                "icon\t{}\t{slot}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                clean(dev),
                clean(&i.name),
                clean(&i.fg),
                clean(&i.bg),
                clean(&i.bg2),
                clean(&i.border),
                i.size,
                clean(&i.text)
            ));
        }
        let mut encoders: Vec<_> = self.encoders.iter().collect();
        encoders.sort_by(|a, b| a.0.cmp(b.0));
        for ((dev, i), m) in encoders {
            out.push_str(&format!("encoder\t{}\t{i}\t{}\t{}\t{}\n", clean(dev), clean(&m.kind), clean(&m.arg), m.step));
        }
        let mut sliders: Vec<_> = self.sliders.iter().collect();
        sliders.sort_by(|a, b| a.0.cmp(b.0));
        for ((dev, i), a) in sliders {
            out.push_str(&format!("slider\t{}\t{i}\t{}\t{}\n", clean(dev), clean(&a.kind), clean(&a.arg)));
        }
        let mut modes: Vec<_> = self.screen_modes.iter().collect();
        modes.sort_by(|a, b| a.0.cmp(b.0));
        for ((dev, n), m) in modes {
            let (kind, page) = match m {
                crate::display::ScreenMode::Follow => ("follow", 0),
                crate::display::ScreenMode::Fixed(p) => ("fixed", *p),
            };
            out.push_str(&format!("screenmode\t{}\t{n}\t{kind}\t{page}\n", clean(dev)));
        }
        let mut devs: Vec<_> = self.screen_pages.iter().collect();
        devs.sort_by(|a, b| a.0.cmp(b.0));
        for (dev, pages) in devs {
            for (i, page) in pages.iter().enumerate() {
                out.push_str(&format!("screenpage\t{}\t{i}\t{}\n", clean(dev), clean(&page.name)));
                for (j, w) in page.rows.iter().enumerate() {
                    let (ty, kind, arg, text) = crate::display::widget_to_fields(w);
                    out.push_str(&format!("screenrow\t{}\t{i}\t{j}\t{ty}\t{}\t{}\t{}\n", clean(dev), clean(&kind), clean(&arg), clean(&text)));
                }
            }
        }
        for (what, map) in [("slider", &self.slider_cal), ("encoder", &self.encoder_cal)] {
            let mut cals: Vec<_> = map.iter().collect();
            cals.sort_by(|a, b| a.0.cmp(b.0));
            for ((dev, i), c) in cals {
                out.push_str(&format!("calib\t{what}\t{}\t{i}\t{}\t{}\t{}\n", clean(dev), c.min, c.max, if c.log { 1 } else { 0 }));
            }
        }
        let mut pcs: Vec<_> = self.pc.iter().collect();
        pcs.sort_by(|a, b| a.0.cmp(b.0));
        for ((dev, slot), a) in pcs {
            // Always five fields so an empty argument cannot be mistaken for the old format.
            out.push_str(&format!("pc\t{}\t{slot}\t{}\t{}\n", clean(dev), clean(&a.kind), clean(&a.arg)));
        }
        out.push_str(&format!("set\tobs_host\t{}\n", clean(&self.obs.host)));
        out.push_str(&format!("set\tobs_port\t{}\n", self.obs.port));
        if secrets && !self.obs.password.is_empty() {
            out.push_str(&format!("set\tobs_password\t{}\n", clean(&self.obs.password)));
        }
        if secrets && !self.discord.client_id.is_empty() {
            out.push_str(&format!("set\tdiscord_client_id\t{}\n", clean(&self.discord.client_id)));
        }
        if secrets && !self.discord.client_secret.is_empty() {
            out.push_str(&format!("set\tdiscord_client_secret\t{}\n", clean(&self.discord.client_secret)));
        }
        for (k, v, secret) in [
            ("keylight_host", &self.keylight_host, false),
            ("ha_url", &self.ha.url, false),
            ("ha_token", &self.ha.token, true),
            ("hue_ip", &self.hue.ip, false),
            ("hue_user", &self.hue.user, true),
        ] {
            if !v.is_empty() && (secrets || !secret) {
                out.push_str(&format!("set\t{k}\t{}\n", clean(v)));
            }
        }
        if let Some(b) = self.screen_brightness {
            out.push_str(&format!("set\tscreen_brightness\t{b}\n"));
        }
        if self.sounds_off {
            out.push_str("set\tdeck_sounds\t0\n");
        }
        if self.value_feedback != 0 {
            out.push_str(&format!("set\tvalue_feedback\t{}\n", self.value_feedback));
        }
        out.push_str(&format!("set\tstart_hidden\t{}\n", if self.start_hidden { 1 } else { 0 }));
        if self.updates_off {
            out.push_str("set\tupdates_off\t1\n");
        }
        let mut travel: Vec<_> = self.travel.iter().filter(|(_, t)| **t != crate::calib::Travel::default()).collect();
        travel.sort_by(|a, b| a.0.cmp(b.0));
        for ((dev, i), t) in travel {
            let taught: String = t.taught.iter().flatten().map(|p| format!(",{p}")).collect();
            let s = if t.s_curve { ",s" } else { "" };
            out.push_str(&format!("set\ttravel:{dev}/{i}\t{},{},{}{taught}{s}\n", t.min, t.max, t.bend));
        }
        // Plugins stay on this computer: what was agreed to here means nothing elsewhere, and a setting may be a secret.
        if secrets {
            for (id, hash) in &self.plugins_on {
                out.push_str(&format!("set\tplugin:{}\t{}\n", clean(id), clean(hash)));
            }
            for ((plugin, key), v) in &self.plugin_settings {
                out.push_str(&format!("set\tpluginset:{}/{}\t{}\n", clean(plugin), clean(key), clean(v)));
            }
        }
        for (key, on) in [("sidebar_collapsed", self.sidebar_collapsed), ("obs_linked", self.obs_linked)] {
            if on {
                out.push_str(&format!("set\t{key}\t1\n"));
            }
        }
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

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut c = Config::default();
        c.names.insert("B7936151".into(), "Desk Pico".into());
        c.set_label("B7936151", 3, "Mute mic");
        c.set_pc("B7936151", 4, PcAction { kind: "obs.scene".into(), arg: "Gameplay".into() });
        c.set_pc("B7936151", 5, PcAction { kind: "obs.record".into(), arg: String::new() });
        c.obs.port = 4456;
        c.obs.password = "p w".into();
        c.discord.client_id = "123".into();
        c.start_hidden = true;
        c.sidebar_collapsed = true;
        c.obs_linked = true;
        c.travel.insert(("D".into(), 1), crate::calib::Travel::new(20, 1000, 30));
        c.travel.insert(("D".into(), 2), crate::calib::Travel { taught: Some([0, 60, 150, 480, 1023]), s_curve: true, ..Default::default() });
        let d = Config::parse(&c.serialize());
        assert_eq!(d.display_name("B7936151", "Deck"), "Desk Pico");
        assert_eq!(d.display_name("other", "Deck"), "Deck");
        assert_eq!(d.label("B7936151", 3), "Mute mic");
        assert_eq!(d.label("B7936151", 4), "");
        assert_eq!(d.pc_action("B7936151", 4), c.pc_action("B7936151", 4));
        assert_eq!(d.pc_action("B7936151", 5).kind, "obs.record");
        assert_eq!(d.pc_action("B7936151", 5).arg, "");
        assert_eq!(d.obs.port, 4456);
        assert_eq!(d.obs.password, "p w");
        assert_eq!(d.discord.client_id, "123");
        assert!(d.start_hidden && d.sidebar_collapsed && d.obs_linked);
        assert_eq!(d.travel.get(&("D".into(), 1)), Some(&crate::calib::Travel::new(20, 1000, 30)));
        assert_eq!(d.travel[&("D".into(), 2)].taught, Some([0, 60, 150, 480, 1023]));
        assert!(d.travel[&("D".into(), 2)].s_curve);
    }

    #[test]
    fn smart_home_settings_round_trip_and_tokens_stay_out_of_exports() {
        let mut c = Config::default();
        c.keylight_host = "192.168.1.50".into();
        c.ha.url = "homeassistant.local:8123".into();
        c.ha.token = "long-lived".into();
        c.hue.ip = "192.168.1.2".into();
        c.hue.user = "hue-user".into();
        let d = Config::parse(&c.serialize());
        assert_eq!((d.keylight_host.as_str(), d.ha.url.as_str(), d.ha.token.as_str()), ("192.168.1.50", "homeassistant.local:8123", "long-lived"));
        assert_eq!((d.hue.ip.as_str(), d.hue.user.as_str()), ("192.168.1.2", "hue-user"));
        let e = Config::parse(&c.serialize_for_export());
        assert_eq!((e.keylight_host.as_str(), e.ha.url.as_str(), e.hue.ip.as_str()), ("192.168.1.50", "homeassistant.local:8123", "192.168.1.2"));
        assert!(e.ha.token.is_empty() && e.hue.user.is_empty(), "secrets are not exported");
    }

    #[test]
    fn options_round_trip_and_default_to_loud_and_bright() {
        let d = Config::parse("");
        assert_eq!((d.screen_brightness, d.sounds_off), (None, false));
        let mut c = Config::default();
        c.screen_brightness = Some(40);
        c.sounds_off = true;
        let e = Config::parse(&c.serialize());
        assert_eq!((e.screen_brightness, e.sounds_off), (Some(40), true));
        assert_eq!(Config::parse("").value_feedback, 0);
        let mut f = Config::default();
        f.value_feedback = 2;
        assert_eq!(Config::parse(&f.serialize()).value_feedback, 2);
        assert_eq!(Config::parse("set\tvalue_feedback\t9\n").value_feedback, 3);
        assert_eq!(Config::parse("set\tscreen_brightness\t900\n").screen_brightness, Some(100));
    }

    #[test]
    fn calibration_round_trips_and_defaults_are_not_stored() {
        let mut c = Config::default();
        c.set_slider_calib("D", 1, Calib::new(10, 90, true));
        c.set_encoder_calib("D", 0, Calib::new(0, 60, false));
        c.set_encoder_calib("D", 1, Calib::default());
        let text = c.serialize();
        assert_eq!(text.matches("calib\t").count(), 2, "{text}");
        let d = Config::parse(&text);
        assert_eq!(d.slider_calib("D", 1), Calib { min: 10, max: 90, log: true });
        assert_eq!(d.encoder_calib("D", 0), Calib { min: 0, max: 60, log: false });
        assert_eq!(d.slider_calib("D", 0), Calib::default());
        assert_eq!(Config::parse(&c.serialize_for_export()).slider_calib("D", 1).max, 90);
        let mut e = d.clone();
        e.set_slider_calib("D", 1, Calib::default());
        assert!(!e.serialize().contains("calib\tslider"));
    }

    #[test]
    fn screen_pages_round_trip_and_the_defaults_are_not_stored() {
        use crate::display::{default_pages, PageDef, Widget};
        let mut c = Config::default();
        assert_eq!(c.pages("D"), default_pages());
        c.set_pages("D", default_pages());
        assert!(!c.serialize().contains("screenpage"));
        let mine = vec![
            PageDef { name: "Lights".into(), rows: vec![Widget::Text("Studio".into()), Widget::Action { label: "Desk".into(), kind: "hue.toggle".into(), arg: "group:Desk".into() }, Widget::Blank, Widget::Clock] },
            PageDef { name: "Empty".into(), rows: vec![] },
        ];
        c.set_pages("D", mine.clone());
        let text = c.serialize();
        let d = Config::parse(&text);
        assert_eq!(d.pages("D"), mine);
        assert_eq!(d.pages("other"), default_pages());
        assert_eq!(Config::parse(&c.serialize_for_export()).pages("D"), mine);
        c.set_pages("D", default_pages());
        assert!(!c.serialize().contains("screenrow"));
        // Hand edited nonsense is ignored rather than crashing.
        let junk = Config::parse("screenrow\tD\t99\t0\ttext\t\t\tx\nscreenrow\tD\t0\t0\tbogus\t\t\tx\nscreenpage\tD\tx\tname\n");
        assert_eq!(junk.pages("D"), default_pages());
    }

    #[test]
    fn screen_modes_round_trip_and_defaults_are_not_stored() {
        use crate::display::ScreenMode::{Fixed, Follow};
        let mut c = Config::default();
        assert_eq!(c.screen_mode("D", 0, 3), Follow);
        assert_eq!(c.screen_mode("D", 1, 3), Fixed(1));
        c.set_screen_mode("D", 1, Fixed(1), 3);
        assert!(!c.serialize().contains("screenmode"), "the default is not stored");
        c.set_screen_mode("D", 1, Fixed(2), 3);
        c.set_screen_mode("D", 0, Fixed(0), 3);
        let d = Config::parse(&c.serialize());
        assert_eq!((d.screen_mode("D", 1, 3), d.screen_mode("D", 0, 3)), (Fixed(2), Fixed(0)));
        c.set_screen_mode("D", 1, Follow, 3);
        assert_eq!(Config::parse(&c.serialize()).screen_mode("D", 1, 3), Follow);
        // Nonsense is ignored.
        let junk = Config::parse("screenmode\tD\t9\tfollow\t0\nscreenmode\tD\t1\tsideways\t0\nscreenmode\tD\tx\tfixed\t0\n");
        assert_eq!(junk.screen_mode("D", 1, 3), Fixed(1));
    }

    #[test]
    fn encoders_round_trip() {
        let mut c = Config::default();
        c.set_encoder("D", 0, EncoderMap { kind: "obs.input".into(), arg: "Mic/Aux".into(), step: 5 });
        c.set_encoder("D", 1, EncoderMap { kind: "screen.page".into(), arg: String::new(), step: 2 });
        let d = Config::parse(&c.serialize());
        assert_eq!(d.encoder("D", 0), c.encoder("D", 0));
        assert_eq!(d.encoder("D", 1).kind, "screen.page");
        assert_eq!(d.encoder("D", 2), EncoderMap::default());
        assert_eq!(d.encoder("D", 2).step, 2);
        let mut e = d.clone();
        e.set_encoder("D", 0, EncoderMap::default());
        assert_eq!(e.encoder("D", 0).kind, "");
        // A silly step in a hand edited file is kept in range.
        let f = Config::parse("encoder\tD\t0\tvolume.master\t\t900\nencoder\tD\t1\tvolume.master\t\t0\n");
        assert_eq!(f.encoder("D", 0).step, 25);
        assert_eq!(f.encoder("D", 1).step, 1);
    }

    #[test]
    fn sliders_round_trip() {
        let mut c = Config::default();
        c.set_slider("D", 0, PcAction { kind: "obs.input".into(), arg: "Mic/Aux".into() });
        c.set_slider("D", 1, PcAction { kind: "volume.master".into(), arg: String::new() });
        let d = Config::parse(&c.serialize());
        assert_eq!(d.slider("D", 0), c.slider("D", 0));
        assert_eq!(d.slider("D", 1).kind, "volume.master");
        assert_eq!(d.slider("D", 2), PcAction::default());
        let mut e = d.clone();
        e.set_slider("D", 0, PcAction::default());
        assert_eq!(e.slider("D", 0).kind, "");
    }

    #[test]
    fn icons_round_trip() {
        let mut c = Config::default();
        c.set_icon(
            "D",
            3,
            Some(IconSpec { name: "mic".into(), fg: "FF5A52".into(), bg: "1B1E24".into(), bg2: "3B8CFF".into(), border: "FFFFFF".into(), size: 2, text: "12".into() }),
        );
        c.set_icon("D", 4, Some(IconSpec::new("none", "")));
        let d = Config::parse(&c.serialize());
        assert_eq!(d.icon("D", 3), c.icon("D", 3));
        assert_eq!(d.icon("D", 3).unwrap().size, 2);
        assert_eq!(d.icon("D", 4).unwrap().name, "none");
        assert_eq!(d.icon("D", 5), None);
        let mut e = d.clone();
        e.set_icon("D", 3, None);
        assert_eq!(e.icon("D", 3), None);
    }

    #[test]
    fn designs_round_trip() {
        let mut c = Config::default();
        c.designs.push(("draft-1".into(), "rp2040".into(), vec![b'O', b'D', 1, 0]));
        let d = Config::parse(&c.serialize());
        assert_eq!(d.designs, c.designs);
    }

    #[test]
    fn six_field_icon_lines_from_before_still_load() {
        let c = Config::parse("icon\tD\t3\tmic\tFF5A52\t1B1E24\n");
        let i = c.icon("D", 3).unwrap();
        assert_eq!((i.name.as_str(), i.fg.as_str(), i.bg.as_str(), i.size), ("mic", "FF5A52", "1B1E24", 1));
        assert!(i.bg2.is_empty() && i.border.is_empty());
    }

    #[test]
    fn old_single_deck_files_still_load() {
        let old = "label\t3\tMute\npc\t4\tobs.scene\tGameplay\npc\t5\tobs.record\t\nset\tobs_port\t4455\n";
        let c = Config::parse(old);
        assert_eq!(c.label("v1", 3), "Mute");
        assert_eq!(c.pc_action("v1", 4), PcAction { kind: "obs.scene".into(), arg: "Gameplay".into() });
        assert_eq!(c.pc_action("v1", 5).kind, "obs.record");
    }

    #[test]
    fn empty_values_remove_entries() {
        let mut c = Config::default();
        c.set_label("a", 1, "x");
        c.set_label("a", 1, "  ");
        assert_eq!(c.label("a", 1), "");
        c.set_pc("a", 1, PcAction { kind: "launch".into(), arg: "x".into() });
        c.set_pc("a", 1, PcAction::default());
        assert_eq!(c.pc_action("a", 1).kind, "");
    }
}
