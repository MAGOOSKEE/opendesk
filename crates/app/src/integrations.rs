//! What a "PC" key can do. Runs on its own thread so a slow program never freezes the window or the deck.

use crate::config::ObsSettings;
use crate::discord;
use crate::discovery::{self, Source};
use crate::obs::{self, Obs};
use std::sync::mpsc::{self, Sender};

pub struct Kind {
    pub id: &'static str,
    /// The category (see `CATEGORIES`) this action is listed under.
    pub group: &'static str,
    pub label: &'static str,
    /// Short name for key tiles.
    pub short: &'static str,
    /// Placeholder for the argument box. Empty means the action takes no argument. A hint that starts with
    /// "Optional" shows the box but does not insist on a value.
    pub hint: &'static str,
}

impl Kind {
    pub fn needs_arg(&self) -> bool {
        !self.hint.is_empty() && !self.hint.starts_with("Optional")
    }
}

/// One entry of the editor's action dropdown. `ty` is the editor's action type (0 none, 1 shortcut, 2 media key,
/// 3 text, 4 something this PC runs, 5 deck page); for type 4 `group` names which `KINDS` it lists.
pub struct Category {
    pub label: &'static str,
    pub ty: i32,
    pub group: &'static str,
}

pub const CATEGORIES: &[Category] = &[
    Category { label: "None", ty: 0, group: "" },
    Category { label: "Keyboard shortcut", ty: 1, group: "" },
    Category { label: "Media key", ty: 2, group: "" },
    Category { label: "Type text", ty: 3, group: "" },
    Category { label: "Deck: change page", ty: 5, group: "" },
    Category { label: "Computer", ty: 4, group: "pc" },
    Category { label: "Deck screen", ty: 4, group: "screen" },
    Category { label: "OBS Studio", ty: 4, group: "obs" },
    Category { label: "Discord", ty: 4, group: "discord" },
    Category { label: "Elgato Key Light", ty: 4, group: "keylight" },
    Category { label: "Home Assistant", ty: 4, group: "ha" },
    Category { label: "Philips Hue", ty: 4, group: "hue" },
];

/// What the user has set up. The dropdowns only offer what can work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    pub obs: bool,
    pub discord: bool,
    pub keylight: bool,
    pub ha: bool,
    pub hue: bool,
    /// A connected deck has a screen OpenDesk draws.
    pub screen: bool,
    /// The deck being edited has more than one page.
    pub pages: bool,
}

impl Setup {
    pub fn has(&self, group: &str) -> bool {
        match group {
            "obs" => self.obs,
            "discord" => self.discord,
            "keylight" => self.keylight,
            "ha" => self.ha,
            "hue" => self.hue,
            "screen" => self.screen,
            g if g.starts_with(crate::plugins::PREFIX) => crate::plugins::is_on(g),
            _ => true,
        }
    }
}

/// Every category: the built-in ones, then one for each plugin.
pub fn categories() -> Vec<&'static Category> {
    CATEGORIES.iter().chain(crate::plugins::categories()).collect()
}

pub fn category(i: usize) -> Option<&'static Category> {
    categories().get(i).copied()
}

/// Every action a key can run on this PC.
fn kinds() -> impl Iterator<Item = &'static Kind> {
    KINDS.iter().chain(crate::plugins::kinds())
}

pub fn kind(id: &str) -> Option<&'static Kind> {
    kinds().find(|k| k.id == id)
}

pub fn slider_kinds() -> Vec<&'static SliderKind> {
    SLIDER_KINDS.iter().chain(crate::plugins::sliders()).collect()
}

pub fn encoder_kinds() -> Vec<&'static SliderKind> {
    ENCODER_KINDS.iter().chain(crate::plugins::dials()).collect()
}

/// The entries of `categories()` to list, as indices into it. `keep` is the entry the key already uses: it stays
/// listed even if its integration is not set up, so opening a key never changes it.
pub fn visible_categories(setup: &Setup, keep: usize) -> Vec<usize> {
    categories()
        .iter()
        .enumerate()
        .filter(|(i, c)| *i == keep || (if c.ty == 5 { setup.pages } else { setup.has(c.group) }))
        .map(|(i, _)| i)
        .collect()
}

/// The slider or encoder kinds to list. `keep` is the current mapping.
pub fn visible_controls(all: &[&'static SliderKind], setup: &Setup, keep: &str) -> Vec<&'static SliderKind> {
    all.iter().copied().filter(|k| k.id == keep || setup.has(if k.id.starts_with(crate::plugins::PREFIX) { k.id } else { k.id.split('.').next().unwrap_or("") })).collect()
}

pub const KINDS: &[Kind] = &[
    Kind { id: "launch", group: "pc", label: "Open program, folder or link", short: "Open", hint: "Path or web address" },
    Kind { id: "system.lock", group: "pc", label: "Lock the computer", short: "Lock", hint: "" },
    Kind { id: "system.sleep", group: "pc", label: "Put the computer to sleep", short: "Sleep", hint: "" },
    Kind { id: "obs.scene", group: "obs", label: "Switch scene", short: "Scene", hint: "Scene name" },
    Kind { id: "obs.record", group: "obs", label: "Start / stop recording", short: "Record", hint: "" },
    Kind { id: "obs.stream", group: "obs", label: "Start / stop streaming", short: "Stream", hint: "" },
    Kind { id: "obs.mute", group: "obs", label: "Mute / unmute an input", short: "Mute input", hint: "Input name, for example Mic/Aux" },
    Kind { id: "obs.replay", group: "obs", label: "Save replay buffer", short: "Replay", hint: "" },
    Kind { id: "obs.vcam", group: "obs", label: "Start / stop virtual camera", short: "Camera", hint: "" },
    Kind { id: "screen.back", group: "screen", label: "Back", short: "Back", hint: "" },
    Kind { id: "screen.forward", group: "screen", label: "Select / forward", short: "Select", hint: "" },
    Kind { id: "screen.page.next", group: "screen", label: "Next page", short: "Next page", hint: "" },
    Kind { id: "screen.page.prev", group: "screen", label: "Previous page", short: "Prev page", hint: "" },
    Kind { id: "screen.option.next", group: "screen", label: "Next option", short: "Next option", hint: "" },
    Kind { id: "screen.option.prev", group: "screen", label: "Previous option", short: "Prev option", hint: "" },
    Kind { id: "discord.mute", group: "discord", label: "Mute / unmute", short: "Mic", hint: "" },
    Kind { id: "discord.deafen", group: "discord", label: "Deafen / undeafen", short: "Deafen", hint: "" },
    Kind { id: "keylight.toggle", group: "keylight", label: "Turn on / off", short: "Light", hint: "Optional: another light's address" },
    Kind { id: "keylight.on", group: "keylight", label: "Turn on", short: "Light on", hint: "Optional: another light's address" },
    Kind { id: "keylight.off", group: "keylight", label: "Turn off", short: "Light off", hint: "Optional: another light's address" },
    Kind { id: "keylight.bright.up", group: "keylight", label: "Brighter", short: "Brighter", hint: "Optional: another light's address" },
    Kind { id: "keylight.bright.down", group: "keylight", label: "Dimmer", short: "Dimmer", hint: "Optional: another light's address" },
    Kind { id: "keylight.temp.warmer", group: "keylight", label: "Warmer", short: "Warmer", hint: "Optional: another light's address" },
    Kind { id: "keylight.temp.cooler", group: "keylight", label: "Cooler", short: "Cooler", hint: "Optional: another light's address" },
    Kind { id: "ha.toggle", group: "ha", label: "Toggle an entity", short: "Toggle", hint: "Entity, for example light.desk" },
    Kind { id: "ha.on", group: "ha", label: "Turn an entity on", short: "On", hint: "Entity, for example light.desk" },
    Kind { id: "ha.off", group: "ha", label: "Turn an entity off", short: "Off", hint: "Entity, for example light.desk" },
    Kind { id: "ha.scene", group: "ha", label: "Activate a scene", short: "Scene", hint: "Scene, for example scene.movie" },
    Kind { id: "ha.script", group: "ha", label: "Run a script", short: "Script", hint: "Script, for example script.goodnight" },
    Kind { id: "ha.service", group: "ha", label: "Call any service", short: "Service", hint: "Service and entity, for example light.turn_on light.desk" },
    Kind { id: "hue.toggle", group: "hue", label: "Turn on / off", short: "Hue", hint: "Light name, or group:Room name" },
    Kind { id: "hue.on", group: "hue", label: "Turn on", short: "Hue on", hint: "Light name, or group:Room name" },
    Kind { id: "hue.off", group: "hue", label: "Turn off", short: "Hue off", hint: "Light name, or group:Room name" },
    Kind { id: "hue.bright.up", group: "hue", label: "Brighter", short: "Brighter", hint: "Light name, or group:Room name" },
    Kind { id: "hue.bright.down", group: "hue", label: "Dimmer", short: "Dimmer", hint: "Light name, or group:Room name" },
];

/// The actions listed under one category, in order.
pub fn kinds_in(group: &str) -> Vec<&'static Kind> {
    kinds().filter(|k| k.group == group).collect()
}

/// Which dropdown entry shows an action of this editor type (and, for a PC action, this kind).
pub fn category_index(ty: i32, kind: &str) -> usize {
    let group = self::kind(kind).map_or("pc", |k| k.group);
    categories().iter().position(|c| c.ty == ty && (ty != 4 || c.group == group)).unwrap_or(0)
}

/// Where a kind sits inside its own category.
pub fn index_in_group(kind: &str) -> usize {
    let group = self::kind(kind).map_or("pc", |k| k.group);
    kinds_in(group).iter().position(|k| k.id == kind).unwrap_or(0)
}

/// What a slider can control.
pub struct SliderKind {
    pub id: &'static str,
    pub label: &'static str,
    /// Placeholder for the argument box; empty means no argument.
    pub hint: &'static str,
}

pub const SLIDER_KINDS: &[SliderKind] = &[
    SliderKind { id: "", label: "Not mapped", hint: "" },
    SliderKind { id: "volume.master", label: "System volume", hint: "" },
    SliderKind { id: "obs.input", label: "OBS: input volume", hint: "Input name, for example Mic/Aux" },
    SliderKind { id: "discord.output", label: "Discord: speaker volume", hint: "" },
    SliderKind { id: "discord.input", label: "Discord: microphone volume", hint: "" },
];

/// What an encoder turn can control. Volumes change relative to where they are; the screen kinds drive the
/// interactive screen of a deck (Media Display) the same way the keys can.
pub const ENCODER_KINDS: &[SliderKind] = &[
    SliderKind { id: "", label: "Not mapped", hint: "" },
    SliderKind { id: "volume.master", label: "System volume", hint: "" },
    SliderKind { id: "obs.input", label: "OBS: input volume", hint: "Input name, for example Mic/Aux" },
    SliderKind { id: "discord.output", label: "Discord: speaker volume", hint: "" },
    SliderKind { id: "discord.input", label: "Discord: microphone volume", hint: "" },
    SliderKind { id: "screen.page", label: "Screen: choose page", hint: "" },
    SliderKind { id: "screen.option", label: "Screen: choose option", hint: "" },
];

/// Text under an encoder in the window: what turning it does.
pub fn encoder_summary(kind: &str, arg: &str, step: u8) -> String {
    let label = encoder_kinds().into_iter().find(|k| k.id == kind).map(|k| k.label).unwrap_or("Not mapped");
    let volume = is_volume_kind(kind);
    let mut s = if arg.trim().is_empty() { label.to_string() } else { format!("{label} ({})", arg.trim()) };
    if volume {
        s.push_str(&format!(", {step}% a click"));
    }
    s
}

/// True for a volume the encoder nudges (as opposed to a screen it navigates).
pub fn is_volume_kind(kind: &str) -> bool {
    matches!(kind, "volume.master" | "obs.input" | "discord.output" | "discord.input") || kind.starts_with(crate::plugins::PREFIX)
}

/// Text under a slider in the window: what it controls.
pub fn slider_summary(kind: &str, arg: &str) -> String {
    let label = slider_kinds().into_iter().find(|k| k.id == kind).map(|k| k.label).unwrap_or("Not mapped");
    if arg.trim().is_empty() {
        label.to_string()
    } else {
        format!("{label} ({})", arg.trim())
    }
}

/// OBS volume is an amplitude: squaring the slider gives a feel closer to its own fader.
pub fn obs_mul(level: f32) -> f32 {
    let l = level.clamp(0.0, 1.0);
    l * l
}

pub fn describe(kind: &str, arg: &str) -> String {
    // A launch key is named after what it opens: "Spotify", not "Open: C:\...\Spotify.exe".
    if kind == "launch" && !arg.trim().is_empty() {
        return crate::appicon::title(arg);
    }
    let label = self::kind(kind).map(|k| k.short).unwrap_or("Not set");
    if arg.trim().is_empty() {
        label.to_string()
    } else {
        format!("{label}: {}", arg.trim())
    }
}

pub enum Job {
    Run { kind: String, arg: String },
    Settings(ObsSettings),
    TestObs,
    DiscordConfigure(discord::Settings),
    ObsVolume { input: String, mul: f32 },
    ObsVolumeStep { input: String, delta: f32, calib: crate::calib::Calib },
    DiscordVolumeStep { output: bool, delta: f32, calib: crate::calib::Calib },
    DiscordVolume { output: bool, level: f32 },
    /// New addresses and tokens for the lights and the home.
    Smart(SmartSettings),
    TestHomeAssistant,
    /// Ask the Hue bridge for a user. The link button must have been pressed.
    PairHue,
    /// Ask an integration what it has.
    Discover(Source),
    /// Follow, or stop following, whether OBS is recording.
    WatchRecording(bool),
    /// A plugin's slider moved to `value` percent, or its dial by `delta` percent.
    Plugin { kind: String, given: crate::plugins::Given },
}

/// Where the lights and the home are. Keys use these unless they name something else.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SmartSettings {
    pub keylight_host: String,
    pub ha: crate::homeassistant::Settings,
    pub hue: crate::hue::Settings,
}

/// What the runner reports back to the window.
pub enum Report {
    Done(String),
    Failed(String),
    /// Result of connecting to OBS: connected or not, and a message.
    Obs(bool, String),
    Discord(discord::State),
    /// The level a volume ended up at after an encoder moved it: what it is called, and 0.0 to 1.0.
    Level(String, f32),
    /// Answer to testing Home Assistant: worked or not, and a message for the Integrations page.
    HomeAssistant(bool, String),
    /// Answer to pairing with a Hue bridge: the new user (if it worked) and a message.
    Hue(Option<String>, String),
    Discovered(Source, discovery::Answer),
    /// The recording state changed; `None` when OBS cannot be reached.
    Recording(Option<obs::Recording>),
}

pub fn spawn(notify: impl Fn(Report) + Send + Sync + 'static, initial: ObsSettings, initial_discord: discord::Settings, initial_smart: SmartSettings) -> Sender<Job> {
    let notify = std::sync::Arc::new(notify);
    let discord_tx = {
        let n = notify.clone();
        discord::spawn(
            move |e| match e {
                discord::Event::State(s) => n(Report::Discord(s)),
                discord::Event::Level(output, p) => n(Report::Level(if output { "Discord speakers" } else { "Discord mic" }.into(), p / 100.0)),
                discord::Event::Failed(t) => n(Report::Failed(t)),
            },
            initial_discord,
        )
    };
    let watcher = {
        let n = notify.clone();
        obs::watch(initial.clone(), move |r| n(Report::Recording(r)))
    };
    let (tx, rx) = mpsc::channel::<Job>();
    std::thread::spawn(move || {
        let mut settings = initial;
        let mut smart = initial_smart;
        let mut client: Option<Obs> = None;
        let mut last_volume_error: Option<std::time::Instant> = None;
        while let Ok(job) = rx.recv() {
            match job {
                Job::Settings(s) => {
                    let _ = watcher.send(obs::Watch::Settings(s.clone()));
                    settings = s;
                    client = None;
                }
                Job::TestObs => {
                    client = None;
                    match Obs::connect(&settings) {
                        Ok(c) => {
                            client = Some(c);
                            notify(Report::Obs(true, format!("Connected to OBS on {}:{}", settings.host, settings.port)));
                        }
                        Err(e) => notify(Report::Obs(false, e)),
                    }
                }
                Job::Smart(s) => smart = s,
                Job::WatchRecording(on) => drop(watcher.send(obs::Watch::Wanted(on))),
                Job::Discover(source) => {
                    // On its own thread: a device that is off the network must not hold up a key.
                    let (n, obs, smart) = (notify.clone(), settings.clone(), smart.clone());
                    std::thread::spawn(move || {
                        let found = match source {
                            Source::Obs => discovery::obs(&obs),
                            Source::HomeAssistant => discovery::home_assistant(&smart.ha),
                            Source::Hue => discovery::hue(&smart.hue),
                        };
                        n(Report::Discovered(source, found));
                    });
                }
                Job::TestHomeAssistant => {
                    let (n, ha) = (notify.clone(), smart.ha.clone());
                    std::thread::spawn(move || match crate::homeassistant::test(&ha) {
                        Ok(m) => n(Report::HomeAssistant(true, m)),
                        Err(e) => n(Report::HomeAssistant(false, e)),
                    });
                }
                Job::PairHue => {
                    let (n, ip) = (notify.clone(), smart.hue.ip.clone());
                    std::thread::spawn(move || match crate::hue::pair(&ip) {
                        Ok(user) => n(Report::Hue(Some(user), "Paired with the Hue bridge.".into())),
                        Err(e) => n(Report::Hue(None, e)),
                    });
                }
                Job::Run { kind, arg } if is_smart(&kind) => {
                    // Network calls run on their own thread so a light that is off the network never holds up a key.
                    let (n, smart) = (notify.clone(), smart.clone());
                    std::thread::spawn(move || match run_smart(&smart, &kind, &arg) {
                        Ok(m) => n(Report::Done(m)),
                        Err(e) => n(Report::Failed(e)),
                    });
                }
                Job::Plugin { kind, given } => {
                    let from = if given.delta.is_some() { crate::plugins::From::Dial } else { crate::plugins::From::Slider };
                    let n = notify.clone();
                    crate::plugins::run_coalesced(kind, from, given, move |r| {
                        // Only trouble is worth a message: these move many times a second.
                        if let Err(e) = r {
                            n(Report::Failed(e));
                        }
                    });
                }
                Job::Run { kind, arg } if kind.starts_with(crate::plugins::PREFIX) => {
                    let n = notify.clone();
                    std::thread::spawn(move || match crate::plugins::run(&kind, crate::plugins::From::Key, &crate::plugins::Given { arg, ..Default::default() }) {
                        Ok(m) => n(Report::Done(m)),
                        Err(e) => n(Report::Failed(e)),
                    });
                }
                Job::DiscordConfigure(s) => drop(discord_tx.send(discord::Job::Configure(s))),
                Job::DiscordVolume { output, level } => drop(discord_tx.send(discord::Job::Volume { output, level })),
                Job::DiscordVolumeStep { output, delta, calib } => drop(discord_tx.send(discord::Job::VolumeStep { output, delta, calib })),
                Job::ObsVolumeStep { input, delta, calib } => {
                    let level = std::cell::Cell::new(None);
                    let result = with_obs(&mut client, &settings, |o| {
                        level.set(Some(obs::volume_step(o, &input, delta, calib)?));
                        Ok(())
                    });
                    if let (Ok(()), Some(l)) = (&result, level.get()) {
                        notify(Report::Level(format!("OBS {input}"), l));
                    }
                    if let Err(e) = result {
                        client = None;
                        if last_volume_error.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(5)) {
                            last_volume_error = Some(std::time::Instant::now());
                            notify(Report::Obs(false, e.clone()));
                            notify(Report::Failed(e));
                        }
                    }
                }
                Job::ObsVolume { input, mul } => {
                    // Reconnects once like any OBS action; a failure is reported at most every few seconds.
                    let result = with_obs(&mut client, &settings, |o| obs::set_volume(o, &input, mul));
                    if let Err(e) = result {
                        client = None;
                        if last_volume_error.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(5)) {
                            last_volume_error = Some(std::time::Instant::now());
                            notify(Report::Obs(false, e.clone()));
                            notify(Report::Failed(e));
                        }
                    }
                }
                Job::Run { kind, .. } if kind.starts_with("discord.") => {
                    let job = if kind == "discord.mute" { discord::Job::ToggleMute } else { discord::Job::ToggleDeafen };
                    let _ = discord_tx.send(job);
                }
                Job::Run { kind, arg } if kind == "launch" => match launch(&arg) {
                    Ok(()) => notify(Report::Done(format!("Opened {}", arg.trim()))),
                    Err(e) => notify(Report::Failed(e)),
                },
                Job::Run { kind, arg } if kind.starts_with("obs.") => {
                    let result = run_obs(&mut client, &settings, &kind, &arg);
                    match result {
                        Ok(m) => {
                            notify(Report::Obs(true, "Connected to OBS".into()));
                            notify(Report::Done(m));
                        }
                        Err(e) => {
                            client = None;
                            notify(Report::Obs(false, e.clone()));
                            notify(Report::Failed(e));
                        }
                    }
                }
                Job::Run { .. } => notify(Report::Failed("This key has no PC action yet.".into())),
            }
        }
    });
    tx
}

pub fn is_smart(kind: &str) -> bool {
    ["keylight.", "ha.", "hue.", "system."].iter().any(|p| kind.starts_with(p))
}

/// Runs a light, home or system action. A Key Light key without an address uses the one from Integrations.
pub fn run_smart(s: &SmartSettings, kind: &str, arg: &str) -> Result<String, String> {
    if kind.starts_with("keylight.") {
        let target = if arg.trim().is_empty() { s.keylight_host.as_str() } else { arg };
        crate::keylight::run(kind, target)
    } else if kind.starts_with("ha.") {
        crate::homeassistant::run(&s.ha, kind, arg)
    } else if kind.starts_with("hue.") {
        crate::hue::run(&s.hue, kind, arg)
    } else {
        crate::system::run(kind)
    }
}

/// Runs something against OBS, reconnecting once if the connection was lost.
fn with_obs(client: &mut Option<Obs>, settings: &ObsSettings, f: impl Fn(&mut Obs) -> Result<(), String>) -> Result<(), String> {
    if let Some(c) = client.as_mut() {
        if f(c).is_ok() {
            return Ok(());
        }
        *client = None;
    }
    let mut c = Obs::connect(settings)?;
    let r = f(&mut c);
    if r.is_ok() {
        *client = Some(c);
    }
    r
}

/// Uses the open connection, and reconnects once if OBS was restarted in the meantime.
fn run_obs(client: &mut Option<Obs>, settings: &ObsSettings, kind: &str, arg: &str) -> Result<String, String> {
    if let Some(c) = client.as_mut() {
        if let Ok(m) = obs::run(c, kind, arg) {
            return Ok(m);
        }
        *client = None;
    }
    let mut c = Obs::connect(settings)?;
    let r = obs::run(&mut c, kind, arg);
    if r.is_ok() {
        *client = Some(c);
    }
    r
}

/// Opens a program, folder or web address the way the Run box would.
pub fn launch(cmd: &str) -> Result<(), String> {
    let cmd = cmd.trim();
    if cmd.is_empty() {
        return Err("Nothing to open. Enter a program, folder or web address.".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("cmd")
            .raw_arg(format!("/C start \"\" {cmd}"))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        // Programs run with their arguments, app bundles and folders go to the system opener.
        let plan = crate::appicon::plan_unix(cmd, cfg!(target_os = "macos"));
        std::process::Command::new(&plan.program)
            .args(&plan.args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Could not start {}: {e}", plan.program))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_belongs_to_a_category_and_ids_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for k in KINDS {
            assert!(seen.insert(k.id), "duplicate {}", k.id);
            assert!(CATEGORIES.iter().any(|c| c.ty == 4 && c.group == k.group), "{} has no category {}", k.id, k.group);
        }
        for c in CATEGORIES.iter().filter(|c| c.ty == 4) {
            assert!(!kinds_in(c.group).is_empty(), "{} lists nothing", c.label);
        }
    }

    #[test]
    fn only_what_is_set_up_is_listed() {
        let names = |s: &Setup, keep: usize| visible_categories(s, keep).iter().map(|&i| CATEGORIES[i].label).collect::<Vec<_>>();
        let bare = names(&Setup::default(), 0);
        assert_eq!(bare, ["None", "Keyboard shortcut", "Media key", "Type text", "Computer"]);
        let obs = Setup { obs: true, pages: true, ..Setup::default() };
        assert!(names(&obs, 0).contains(&"OBS Studio") && names(&obs, 0).contains(&"Deck: change page"));
        assert!(!names(&obs, 0).contains(&"Philips Hue"));
        let hue = category_index(4, "hue.on");
        assert!(names(&Setup::default(), hue).contains(&"Philips Hue"), "a key keeps its own entry");
        let ids = |s: &Setup, keep: &str| visible_controls(&slider_kinds(), s, keep).iter().map(|k| k.id).collect::<Vec<_>>();
        assert_eq!(ids(&Setup::default(), ""), ["", "volume.master"]);
        assert_eq!(ids(&Setup::default(), "obs.input"), ["", "volume.master", "obs.input"]);
    }

    #[test]
    fn actions_find_their_dropdown_entry_and_back() {
        assert_eq!(CATEGORIES[category_index(0, "")].label, "None");
        assert_eq!(CATEGORIES[category_index(1, "")].label, "Keyboard shortcut");
        assert_eq!(CATEGORIES[category_index(5, "")].label, "Deck: change page");
        assert_eq!(CATEGORIES[category_index(4, "obs.record")].label, "OBS Studio");
        assert_eq!(CATEGORIES[category_index(4, "hue.on")].label, "Philips Hue");
        assert_eq!(CATEGORIES[category_index(4, "")].label, "Computer", "an unset PC action starts in Computer");
        let obs = kinds_in("obs");
        assert_eq!(obs[index_in_group("obs.mute")].id, "obs.mute");
        assert_eq!(index_in_group("launch"), 0);
    }

    #[test]
    fn optional_arguments_do_not_block_saving() {
        let get = |id: &str| KINDS.iter().find(|k| k.id == id).unwrap();
        assert!(get("obs.scene").needs_arg());
        assert!(get("ha.toggle").needs_arg());
        assert!(!get("keylight.toggle").needs_arg() && !get("keylight.toggle").hint.is_empty());
        assert!(!get("obs.record").needs_arg());
    }

    #[test]
    fn smart_actions_are_routed() {
        for id in ["keylight.toggle", "ha.scene", "hue.off", "system.lock"] {
            assert!(is_smart(id), "{id}");
        }
        for id in ["launch", "obs.scene", "discord.mute", "screen.back"] {
            assert!(!is_smart(id), "{id}");
        }
        let e = run_smart(&SmartSettings::default(), "keylight.toggle", "").unwrap_err();
        assert!(e.contains("address"), "{e}");
    }
}
