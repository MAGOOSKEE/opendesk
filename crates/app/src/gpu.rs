//! GPU load for the System monitor lines of a Media Display.
//!
//! No single API exists on all systems, so a few sources are tried in turn and the first that answers is kept:
//!
//! * `nvidia-smi` (NVIDIA cards on Windows and Linux),
//! * Windows performance counters (`typeperf "\GPU Engine(*)\Utilization Percentage"`), which cover AMD and Intel,
//! * Linux `gpu_busy_percent` in sysfs (amdgpu, recent Intel),
//! * macOS `ioreg` (`Device Utilization %` of the accelerator).
//!
//! The text of each source is parsed by a plain function so it can be tested with captured output.

use std::collections::HashMap;
use std::process::{Command, Stdio};

/// `nvidia-smi --query-gpu=utilization.gpu --format=csv,noheader,nounits` prints one number per card. The busiest
/// card is reported.
pub fn parse_nvidia(text: &str) -> Option<f32> {
    text.lines().filter_map(|l| l.trim().parse::<f32>().ok()).fold(None, |m: Option<f32>, v| Some(m.map_or(v, |x| x.max(v)))).map(|v| v.clamp(0.0, 100.0))
}

/// The output of `typeperf "\GPU Engine(*)\Utilization Percentage" -sc 1`: a CSV with one column per engine of
/// every process. Like Task Manager, the load of an engine type is the sum over processes, and the GPU's load is
/// that of its busiest engine type.
pub fn parse_typeperf(text: &str) -> Option<f32> {
    let mut lines = text.lines().map(str::trim).filter(|l| l.starts_with('"'));
    let header = split_csv(lines.next()?);
    let values = split_csv(lines.next()?);
    let mut per_type: HashMap<String, f32> = HashMap::new();
    for (name, v) in header.iter().zip(values.iter()).skip(1) {
        let Some(ty) = name.split("engtype_").nth(1).and_then(|t| t.split(')').next()) else { continue };
        if let Ok(x) = v.trim().parse::<f32>() {
            *per_type.entry(ty.to_string()).or_insert(0.0) += x;
        }
    }
    per_type.values().copied().fold(None, |m: Option<f32>, v| Some(m.map_or(v, |x| x.max(v)))).map(|v| v.clamp(0.0, 100.0))
}

fn split_csv(line: &str) -> Vec<String> {
    line.trim().trim_matches('"').split("\",\"").map(str::to_string).collect()
}

/// A sysfs `gpu_busy_percent` file holds a whole number.
#[allow(dead_code)] // used on Linux and in tests
pub fn parse_sysfs(text: &str) -> Option<f32> {
    text.trim().parse::<f32>().ok().map(|v| v.clamp(0.0, 100.0))
}

/// `ioreg -r -d 1 -w0 -c IOAccelerator` lists `"PerformanceStatistics" = {... "Device Utilization %"=12 ...}`.
#[allow(dead_code)] // used on macOS and in tests
pub fn parse_ioreg(text: &str) -> Option<f32> {
    let i = text.find("\"Device Utilization %\"")?;
    let rest = &text[i + "\"Device Utilization %\"".len()..];
    let digits: String = rest.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<f32>().ok().map(|v| v.clamp(0.0, 100.0))
}

fn run(prog: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(prog);
    cmd.args(args).stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    let out = cmd.output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn from_nvidia() -> Option<f32> {
    parse_nvidia(&run("nvidia-smi", &["--query-gpu=utilization.gpu", "--format=csv,noheader,nounits"])?)
}

#[cfg(windows)]
fn from_system() -> Option<f32> {
    parse_typeperf(&run("typeperf", &["\\GPU Engine(*)\\Utilization Percentage", "-sc", "1"])?)
}

#[cfg(target_os = "macos")]
fn from_system() -> Option<f32> {
    parse_ioreg(&run("ioreg", &["-r", "-d", "1", "-w0", "-c", "IOAccelerator"])?)
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn from_system() -> Option<f32> {
    let mut best: Option<f32> = None;
    for e in std::fs::read_dir("/sys/class/drm").ok()?.flatten() {
        let p = e.path().join("device/gpu_busy_percent");
        if let Some(v) = std::fs::read_to_string(p).ok().and_then(|t| parse_sysfs(&t)) {
            best = Some(best.map_or(v, |b: f32| b.max(v)));
        }
    }
    best
}

/// Remembers which source works, so a computer without a given tool is not asked again every second.
pub struct Sampler {
    /// 0 NVIDIA, 1 the system's own counters; None until one answers.
    working: Option<usize>,
    misses: u32,
}

impl Sampler {
    pub fn new() -> Sampler {
        Sampler { working: None, misses: 0 }
    }

    /// The load in percent, or None when this computer offers no way to read it.
    pub fn sample(&mut self) -> Option<f32> {
        let sources: [fn() -> Option<f32>; 2] = [from_nvidia, from_system];
        if let Some(i) = self.working {
            if let Some(v) = sources[i]() {
                self.misses = 0;
                return Some(v);
            }
            self.misses += 1;
            if self.misses < 3 {
                return None;
            }
            self.working = None;
        }
        for (i, f) in sources.iter().enumerate() {
            if let Some(v) = f() {
                self.working = Some(i);
                self.misses = 0;
                return Some(v);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_smi_output() {
        assert_eq!(parse_nvidia("37\n"), Some(37.0));
        assert_eq!(parse_nvidia("12\n85\n"), Some(85.0), "the busiest card");
        assert_eq!(parse_nvidia("N/A\n"), None);
        assert_eq!(parse_nvidia(""), None);
        assert_eq!(parse_nvidia("140"), Some(100.0));
    }

    #[test]
    fn windows_gpu_engine_counters() {
        let text = concat!(
            "\"(PDH-CSV 4.0)\",\"\\\\PC\\GPU Engine(pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D)\\Utilization Percentage\",",
            "\"\\\\PC\\GPU Engine(pid_2_luid_0x0_0x1_phys_0_eng_0_engtype_3D)\\Utilization Percentage\",",
            "\"\\\\PC\\GPU Engine(pid_1_luid_0x0_0x1_phys_0_eng_3_engtype_Copy)\\Utilization Percentage\",",
            "\"\\\\PC\\GPU Engine(pid_1_luid_0x0_0x1_phys_0_eng_5_engtype_VideoDecode)\\Utilization Percentage\"\r\n",
            "\"11/18/2026 20:37:24.898\",\"20.5\",\"15.0\",\"60.0\",\"0.000000\"\r\n",
            "\r\nThe command completed successfully.\r\n"
        );
        // 3D: 35.5 in all, Copy: 60. The busiest engine type decides, as in Task Manager.
        assert_eq!(parse_typeperf(text), Some(60.0));
        let idle = text.replace("\"20.5\",\"15.0\",\"60.0\"", "\"0\",\"0\",\"0\"");
        assert_eq!(parse_typeperf(&idle), Some(0.0));
        assert_eq!(parse_typeperf("The command failed."), None);
        // Several processes can add up past 100: kept in range.
        assert_eq!(parse_typeperf(&text.replace("\"20.5\",\"15.0\"", "\"90\",\"80\"")), Some(100.0));
    }

    #[test]
    fn linux_and_mac_sources() {
        assert_eq!(parse_sysfs("42\n"), Some(42.0));
        assert_eq!(parse_sysfs("nope"), None);
        let io = "\"PerformanceStatistics\" = {\"Alloc system memory\"=1,\"Device Utilization %\"=23,\"Renderer Utilization %\"=20}";
        assert_eq!(parse_ioreg(io), Some(23.0));
        assert_eq!(parse_ioreg("nothing here"), None);
    }

    /// Reads this computer's real GPU load. Run with `cargo test -p opendesk -- --ignored real_gpu --nocapture`.
    #[test]
    #[ignore]
    fn real_gpu_load_is_readable() {
        let v = Sampler::new().sample();
        println!("GPU load: {v:?}");
        assert!(v.is_some_and(|v| (0.0..=100.0).contains(&v)));
    }
}
