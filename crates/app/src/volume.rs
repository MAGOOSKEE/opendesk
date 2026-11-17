//! System output volume (the default speakers), driven by a slider.
//!
//! A worker thread applies the latest requested level, so a fast slider never queues up work.

use std::sync::mpsc::{self, Sender};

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

/// The AppleScript line that sets the output volume on macOS.
#[allow(dead_code)] // used on other platforms and in tests
pub fn mac_script(level: f32) -> String {
    format!("set volume output volume {}", percent(level))
}

/// Starts the worker. Send levels from 0.0 to 1.0.
pub fn spawn() -> Sender<f32> {
    let (tx, rx) = mpsc::channel::<f32>();
    std::thread::spawn(move || {
        let mut out = Output::new();
        while let Ok(mut level) = rx.recv() {
            // Only the newest request matters.
            while let Ok(newer) = rx.try_recv() {
                level = newer;
            }
            out.set(level);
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
}

#[cfg(all(not(windows), not(target_os = "macos")))]
struct Output {
    /// Index into `linux_commands` of the first one that worked.
    working: Option<usize>,
}

#[cfg(all(not(windows), not(target_os = "macos")))]
impl Output {
    fn new() -> Output {
        Output { working: None }
    }

    fn set(&mut self, level: f32) {
        let cmds = linux_commands(level);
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
}
