//! What a "PC" key can do. Runs on its own thread so a slow program never freezes the window or the deck.

use crate::config::ObsSettings;
use crate::discord;
use crate::obs::{self, Obs};
use std::sync::mpsc::{self, Sender};

pub struct Kind {
    pub id: &'static str,
    pub label: &'static str,
    /// Short name for key tiles.
    pub short: &'static str,
    /// Placeholder for the argument box. Empty means the action takes no argument.
    pub hint: &'static str,
}

pub const KINDS: &[Kind] = &[
    Kind { id: "launch", label: "Open program, folder or link", short: "Open", hint: "Path or web address" },
    Kind { id: "obs.scene", label: "OBS: switch scene", short: "Scene", hint: "Scene name" },
    Kind { id: "obs.record", label: "OBS: start / stop recording", short: "Record", hint: "" },
    Kind { id: "obs.stream", label: "OBS: start / stop streaming", short: "Stream", hint: "" },
    Kind { id: "obs.mute", label: "OBS: mute / unmute an input", short: "Mute input", hint: "Input name, for example Mic/Aux" },
    Kind { id: "obs.replay", label: "OBS: save replay buffer", short: "Replay", hint: "" },
    Kind { id: "obs.vcam", label: "OBS: start / stop virtual camera", short: "Camera", hint: "" },
    Kind { id: "screen.back", label: "Screen: back", short: "Back", hint: "" },
    Kind { id: "screen.forward", label: "Screen: select / forward", short: "Select", hint: "" },
    Kind { id: "screen.page.next", label: "Screen: next page", short: "Next page", hint: "" },
    Kind { id: "screen.page.prev", label: "Screen: previous page", short: "Prev page", hint: "" },
    Kind { id: "screen.option.next", label: "Screen: next option", short: "Next option", hint: "" },
    Kind { id: "screen.option.prev", label: "Screen: previous option", short: "Prev option", hint: "" },
    Kind { id: "discord.mute", label: "Discord: mute / unmute", short: "Mic", hint: "" },
    Kind { id: "discord.deafen", label: "Discord: deafen / undeafen", short: "Deafen", hint: "" },
];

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

pub fn encoder_index(id: &str) -> usize {
    ENCODER_KINDS.iter().position(|k| k.id == id).unwrap_or(0)
}

/// Text under an encoder in the window: what turning it does.
pub fn encoder_summary(kind: &str, arg: &str, step: u8) -> String {
    let label = ENCODER_KINDS.iter().find(|k| k.id == kind).map(|k| k.label).unwrap_or("Not mapped");
    let volume = matches!(kind, "volume.master" | "obs.input" | "discord.output" | "discord.input");
    let mut s = if arg.trim().is_empty() { label.to_string() } else { format!("{label} ({})", arg.trim()) };
    if volume {
        s.push_str(&format!(", {step}% a click"));
    }
    s
}

/// True for a volume the encoder nudges (as opposed to a screen it navigates).
pub fn is_volume_kind(kind: &str) -> bool {
    matches!(kind, "volume.master" | "obs.input" | "discord.output" | "discord.input")
}

pub fn slider_index(id: &str) -> usize {
    SLIDER_KINDS.iter().position(|k| k.id == id).unwrap_or(0)
}

/// Text under a slider in the window: what it controls.
pub fn slider_summary(kind: &str, arg: &str) -> String {
    let label = SLIDER_KINDS.iter().find(|k| k.id == kind).map(|k| k.label).unwrap_or("Not mapped");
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

pub fn kind_index(id: &str) -> usize {
    KINDS.iter().position(|k| k.id == id).unwrap_or(0)
}

pub fn describe(kind: &str, arg: &str) -> String {
    // A launch key is named after what it opens: "Spotify", not "Open: C:\...\Spotify.exe".
    if kind == "launch" && !arg.trim().is_empty() {
        return crate::appicon::title(arg);
    }
    let label = KINDS.iter().find(|k| k.id == kind).map(|k| k.short).unwrap_or("Not set");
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
    ObsVolumeStep { input: String, delta: f32 },
    DiscordVolumeStep { output: bool, delta: f32 },
    DiscordVolume { output: bool, level: f32 },
}

/// What the runner reports back to the window.
pub enum Report {
    Done(String),
    Failed(String),
    /// Result of connecting to OBS: connected or not, and a message.
    Obs(bool, String),
    Discord(discord::State),
}

pub fn spawn(notify: impl Fn(Report) + Send + Sync + 'static, initial: ObsSettings, initial_discord: discord::Settings) -> Sender<Job> {
    let notify = std::sync::Arc::new(notify);
    let discord_tx = {
        let n = notify.clone();
        discord::spawn(
            move |e| match e {
                discord::Event::State(s) => n(Report::Discord(s)),
                discord::Event::Failed(t) => n(Report::Failed(t)),
            },
            initial_discord,
        )
    };
    let (tx, rx) = mpsc::channel::<Job>();
    std::thread::spawn(move || {
        let mut settings = initial;
        let mut client: Option<Obs> = None;
        let mut last_volume_error: Option<std::time::Instant> = None;
        while let Ok(job) = rx.recv() {
            match job {
                Job::Settings(s) => {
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
                Job::DiscordConfigure(s) => drop(discord_tx.send(discord::Job::Configure(s))),
                Job::DiscordVolume { output, level } => drop(discord_tx.send(discord::Job::Volume { output, level })),
                Job::DiscordVolumeStep { output, delta } => drop(discord_tx.send(discord::Job::VolumeStep { output, delta })),
                Job::ObsVolumeStep { input, delta } => {
                    let result = with_obs(&mut client, &settings, |o| obs::volume_step(o, &input, delta));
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
