//! System output volume (the default speakers), driven by a slider or an encoder.
//!
//! A worker thread applies requests, merging whatever queued up while it was busy, so a fast slider or a
//! spinning encoder never builds a backlog.

use crate::calib::Calib;
use std::sync::mpsc::{self, Sender};

/// What to do to the volume.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    /// Go to this level (0.0 to 1.0).
    Set(f32),
    /// Change by this much (a fraction of the full range, positive or negative).
    Step(f32),
    /// Change by this much of a calibrated range: the current level is read first, so a minimum, maximum
    /// and logarithmic taper apply.
    Cal(f32, Calib),
}

/// Merges queued commands, in order, into one equivalent command. The newest `Set` wins; steps add up.
pub fn coalesce(cmds: &[Cmd]) -> Option<Cmd> {
    let mut cur: Option<Cmd> = None;
    for c in cmds {
        cur = Some(match (cur, *c) {
            (_, Cmd::Set(l)) => Cmd::Set(l),
            (Some(Cmd::Set(l)), Cmd::Step(d)) => Cmd::Set((l + d).clamp(0.0, 1.0)),
            (Some(Cmd::Set(l)), Cmd::Cal(d, c)) => Cmd::Set(c.step(l, d)),
            (Some(Cmd::Step(a)), Cmd::Step(d)) => Cmd::Step(a + d),
            (Some(Cmd::Step(a)), Cmd::Cal(d, c)) | (Some(Cmd::Cal(a, c)), Cmd::Step(d)) => Cmd::Cal(a + d, c),
            (Some(Cmd::Cal(a, _)), Cmd::Cal(d, c)) => Cmd::Cal(a + d, c),
            (None, c) => c,
        });
    }
    cur
}

/// 0.0 to 1.0 to a whole percent.
#[allow(dead_code)] // used on other platforms and in tests
pub fn percent(level: f32) -> u32 {
    (level.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// The commands tried in turn on Linux: PipeWire, PulseAudio, ALSA.
#[allow(dead_code)] // used on other platforms and in tests
pub fn linux_commands(level: f32) -> Vec<(&'static str, Vec<String>)> {
    let p = percent(level);
    vec![
        ("wpctl", vec!["set-volume".into(), "@DEFAULT_AUDIO_SINK@".into(), format!("{:.2}", p as f32 / 100.0)]),
        ("pactl", vec!["set-sink-volume".into(), "@DEFAULT_SINK@".into(), format!("{p}%")]),
        ("amixer", vec!["-q".into(), "set".into(), "Master".into(), format!("{p}%")]),
    ]
}

/// The same for a relative change.
#[allow(dead_code)] // used on other platforms and in tests
pub fn linux_step_commands(delta: f32) -> Vec<(&'static str, Vec<String>)> {
    let p = percent(delta.abs()).max(1);
    let sign = if delta >= 0.0 { '+' } else { '-' };
    vec![
        ("wpctl", vec!["set-volume".into(), "@DEFAULT_AUDIO_SINK@".into(), format!("{p}%{sign}")]),
        ("pactl", vec!["set-sink-volume".into(), "@DEFAULT_SINK@".into(), format!("{sign}{p}%")]),
        ("amixer", vec!["-q".into(), "set".into(), "Master".into(), format!("{p}%{sign}")]),
    ]
}

/// Reads a level from what `wpctl get-volume` prints: `Volume: 0.35` or `Volume: 0.35 [MUTED]`.
#[allow(dead_code)] // used on Linux and in tests
pub fn parse_wpctl(text: &str) -> Option<f32> {
    let v: f32 = text.split_whitespace().nth(1)?.parse().ok()?;
    Some(v.clamp(0.0, 1.0))
}

/// Reads a level from the first percentage in what `pactl get-sink-volume` or `amixer get` prints.
#[allow(dead_code)] // used on Linux and in tests
pub fn parse_first_percent(text: &str) -> Option<f32> {
    let end = text.find('%')?;
    let digits: String = text[..end].chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect();
    Some((digits.parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0))
}

/// The AppleScript line that sets the output volume on macOS.
#[allow(dead_code)] // used on other platforms and in tests
pub fn mac_script(level: f32) -> String {
    format!("set volume output volume {}", percent(level))
}

/// The AppleScript line that changes the output volume by a step.
#[allow(dead_code)] // used on other platforms and in tests
pub fn mac_step_script(delta: f32) -> String {
    let p = percent(delta.abs()).max(1) as i32 * if delta >= 0.0 { 1 } else { -1 };
    format!("set volume output volume ((output volume of (get volume settings)) + ({p}))")
}

/// Starts the worker. `changed` is told the level after every relative change (not after a slider moves it).
pub fn spawn(changed: impl Fn(f32) + Send + 'static) -> Sender<Cmd> {
    let (tx, rx) = mpsc::channel::<Cmd>();
    std::thread::spawn(move || {
        let mut out = Output::new();
        while let Ok(first) = rx.recv() {
            let mut queued = vec![first];
            while let Ok(more) = rx.try_recv() {
                queued.push(more);
            }
            let relative = match coalesce(&queued) {
                Some(Cmd::Set(l)) => {
                    out.set(l);
                    false
                }
                Some(Cmd::Step(d)) => {
                    out.step(d);
                    true
                }
                Some(Cmd::Cal(d, c)) => {
                    out.step_calibrated(d, c);
                    true
                }
                None => false,
            };
            if relative {
                if let Some(l) = out.level() {
                    changed(l);
                }
            }
        }
    });
    tx
}

#[cfg(windows)]
struct Output {
    vol: Option<windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume>,
}

#[cfg(windows)]
impl Output {
    fn new() -> Output {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        Output { vol: None }
    }

    /// The default speakers can change (headphones plugged in), so the endpoint is looked up again after a failure.
    fn acquire() -> Option<windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume> {
        use windows::Win32::Media::Audio::{eConsole, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator};
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
            dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
        }
    }

    fn set(&mut self, level: f32) {
        for attempt in 0..2 {
            if self.vol.is_none() || attempt == 1 {
                self.vol = Output::acquire();
            }
            let Some(v) = &self.vol else { return };
            if unsafe { v.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null()) }.is_ok() {
                return;
            }
            self.vol = None;
        }
    }

    fn step(&mut self, delta: f32) {
        for attempt in 0..2 {
            if self.vol.is_none() || attempt == 1 {
                self.vol = Output::acquire();
            }
            let Some(v) = &self.vol else { return };
            if let Ok(now) = unsafe { v.GetMasterVolumeLevelScalar() } {
                if unsafe { v.SetMasterVolumeLevelScalar((now + delta).clamp(0.0, 1.0), std::ptr::null()) }.is_ok() {
                    return;
                }
            }
            self.vol = None;
        }
    }

    fn level(&mut self) -> Option<f32> {
        if self.vol.is_none() {
            self.vol = Output::acquire();
        }
        unsafe { self.vol.as_ref()?.GetMasterVolumeLevelScalar().ok() }
    }

    fn step_calibrated(&mut self, delta: f32, cal: Calib) {
        for attempt in 0..2 {
            if self.vol.is_none() || attempt == 1 {
                self.vol = Output::acquire();
            }
            let Some(v) = &self.vol else { return };
            if let Ok(now) = unsafe { v.GetMasterVolumeLevelScalar() } {
                if unsafe { v.SetMasterVolumeLevelScalar(cal.step(now, delta), std::ptr::null()) }.is_ok() {
                    return;
                }
            }
            self.vol = None;
        }
    }
}

#[cfg(target_os = "macos")]
struct Output;

#[cfg(target_os = "macos")]
impl Output {
    fn new() -> Output {
        Output
    }

    fn set(&mut self, level: f32) {
        let _ = std::process::Command::new("osascript").arg("-e").arg(mac_script(level)).status();
    }

    fn step(&mut self, delta: f32) {
        let _ = std::process::Command::new("osascript").arg("-e").arg(mac_step_script(delta)).status();
    }

    fn level(&mut self) -> Option<f32> {
        let out = std::process::Command::new("osascript").arg("-e").arg("output volume of (get volume settings)").output().ok()?;
        Some((String::from_utf8_lossy(&out.stdout).trim().parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0))
    }

    fn step_calibrated(&mut self, delta: f32, cal: Calib) {
        let Some(now) = self.level() else { return };
        self.set(cal.step(now, delta));
    }
}

#[cfg(all(not(windows), not(target_os = "macos")))]
struct Output {
    /// Index into the command lists of the first one that worked.
    working: Option<usize>,
}

#[cfg(all(not(windows), not(target_os = "macos")))]
impl Output {
    fn new() -> Output {
        Output { working: None }
    }

    fn run(&mut self, cmds: Vec<(&'static str, Vec<String>)>) {
        let order: Vec<usize> = match self.working {
            Some(i) => vec![i],
            None => (0..cmds.len()).collect(),
        };
        for i in order {
            let (prog, args) = &cmds[i];
            if std::process::Command::new(prog).args(args).status().map(|s| s.success()).unwrap_or(false) {
                self.working = Some(i);
                return;
            }
        }
        self.working = None;
    }

    fn set(&mut self, level: f32) {
        self.run(linux_commands(level));
    }

    fn step(&mut self, delta: f32) {
        self.run(linux_step_commands(delta));
    }

    fn level(&mut self) -> Option<f32> {
        let tries: [(&str, &[&str], fn(&str) -> Option<f32>); 3] = [
            ("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"], parse_wpctl),
            ("pactl", &["get-sink-volume", "@DEFAULT_SINK@"], parse_first_percent),
            ("amixer", &["get", "Master"], parse_first_percent),
        ];
        tries.iter().find_map(|(prog, args, parse)| {
            let o = std::process::Command::new(prog).args(*args).output().ok().filter(|o| o.status.success())?;
            parse(&String::from_utf8_lossy(&o.stdout))
        })
    }

    fn step_calibrated(&mut self, delta: f32, cal: Calib) {
        if let Some(now) = self.level() {
            self.set(cal.step(now, delta));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads the real system volume and writes the same value back, so it changes nothing.
    /// Run with `cargo test -p opendesk -- --ignored system_volume`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn system_volume_round_trip_changes_nothing() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let vol = Output::acquire().expect("a default output device");
        let before = unsafe { vol.GetMasterVolumeLevelScalar() }.expect("read volume");
        let mut out = Output::new();
        out.set(before);
        out.step(0.0);
        let after = unsafe { vol.GetMasterVolumeLevelScalar() }.expect("read volume again");
        println!("volume before {before:.3}, after {after:.3}");
        assert!((before - after).abs() < 0.011, "{before} vs {after}");
    }

    #[test]
    fn percent_is_clamped_and_rounded() {
        assert_eq!(percent(0.0), 0);
        assert_eq!(percent(0.504), 50);
        assert_eq!(percent(1.0), 100);
        assert_eq!(percent(2.0), 100);
        assert_eq!(percent(-1.0), 0);
    }

    #[test]
    fn commands_for_every_platform() {
        assert_eq!(mac_script(0.35), "set volume output volume 35");
        let c = linux_commands(0.35);
        assert_eq!(c[0].0, "wpctl");
        assert_eq!(c[0].1, vec!["set-volume", "@DEFAULT_AUDIO_SINK@", "0.35"]);
        assert_eq!(c[1].1[2], "35%");
        assert_eq!(c[2].1, vec!["-q", "set", "Master", "35%"]);
    }

    #[test]
    fn relative_commands_for_every_platform() {
        let up = linux_step_commands(0.05);
        assert_eq!(up[0].1, vec!["set-volume", "@DEFAULT_AUDIO_SINK@", "5%+"]);
        assert_eq!(up[1].1[2], "+5%");
        assert_eq!(up[2].1[3], "5%+");
        let down = linux_step_commands(-0.02);
        assert_eq!(down[0].1[2], "2%-");
        assert_eq!(down[1].1[2], "-2%");
        assert_eq!(mac_step_script(0.05), "set volume output volume ((output volume of (get volume settings)) + (5))");
        assert_eq!(mac_step_script(-0.1), "set volume output volume ((output volume of (get volume settings)) + (-10))");
        // A step smaller than one percent still moves.
        assert_eq!(linux_step_commands(0.001)[1].1[2], "+1%");
    }

    #[test]
    fn linux_volume_readings_are_parsed() {
        assert_eq!(parse_wpctl("Volume: 0.35\n"), Some(0.35));
        assert_eq!(parse_wpctl("Volume: 0.50 [MUTED]\n"), Some(0.5));
        assert_eq!(parse_wpctl("nonsense"), None);
        assert_eq!(parse_first_percent("Volume: front-left: 22937 /  35% / -27.00 dB,   front-right: 22937 /  35% / -27.00 dB"), Some(0.35));
        assert_eq!(parse_first_percent("  Front Left: Playback 38 [58%] [on]"), Some(0.58));
        assert_eq!(parse_first_percent("no percent here"), None);
    }

    #[test]
    fn queued_commands_are_merged_in_order() {
        use Cmd::*;
        assert_eq!(coalesce(&[]), None);
        assert_eq!(coalesce(&[Set(0.2), Set(0.7)]), Some(Set(0.7)));
        assert_eq!(coalesce(&[Step(0.02), Step(0.02), Step(-0.01)]), Some(Step(0.03)));
        // A step after a set that has not been applied yet is applied to that level.
        assert_eq!(coalesce(&[Set(0.5), Step(0.1)]), Some(Set(0.6)));
        assert_eq!(coalesce(&[Set(0.95), Step(0.1)]), Some(Set(1.0)));
        // A set after steps replaces them.
        assert_eq!(coalesce(&[Step(0.3), Set(0.1)]), Some(Set(0.1)));
        // Calibrated steps add up and keep their calibration; after a set they are applied to that level.
        let c = Calib::new(0, 50, false);
        assert_eq!(coalesce(&[Cal(0.02, c), Cal(0.02, c)]), Some(Cal(0.04, c)));
        assert_eq!(coalesce(&[Step(0.01), Cal(0.02, c)]), Some(Cal(0.03, c)));
        assert_eq!(coalesce(&[Set(0.48), Cal(0.05, c)]), Some(Set(0.5)));
        assert_eq!(coalesce(&[Cal(0.3, c), Set(0.1)]), Some(Set(0.1)));
    }
}
