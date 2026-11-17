//! System actions a key can run on this computer: lock it, put it to sleep.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Windows,
    Mac,
    Linux,
}

pub fn this_os() -> Os {
    if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::Mac
    } else {
        Os::Linux
    }
}

/// The program and arguments that perform an action on an operating system.
pub fn plan_for(kind: &str, os: Os) -> Option<(&'static str, Vec<&'static str>)> {
    Some(match (kind, os) {
        ("system.lock", Os::Windows) => ("rundll32.exe", vec!["user32.dll,LockWorkStation"]),
        ("system.lock", Os::Mac) => ("pmset", vec!["displaysleepnow"]),
        ("system.lock", Os::Linux) => ("loginctl", vec!["lock-session"]),
        ("system.sleep", Os::Windows) => ("rundll32.exe", vec!["powrprof.dll,SetSuspendState", "0,1,0"]),
        ("system.sleep", Os::Mac) => ("pmset", vec!["sleepnow"]),
        ("system.sleep", Os::Linux) => ("systemctl", vec!["suspend"]),
        _ => return None,
    })
}

pub fn run(kind: &str) -> Result<String, String> {
    let (prog, args) = plan_for(kind, this_os()).ok_or_else(|| format!("Unknown system action {kind}"))?;
    std::process::Command::new(prog)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not run {prog}: {e}"))?;
    Ok(if kind == "system.lock" { "Locking the computer".into() } else { "Going to sleep".into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_a_command_on_every_platform() {
        for kind in ["system.lock", "system.sleep"] {
            for os in [Os::Windows, Os::Mac, Os::Linux] {
                assert!(plan_for(kind, os).is_some(), "{kind} on {os:?}");
            }
        }
        assert_eq!(plan_for("system.lock", Os::Windows).unwrap().0, "rundll32.exe");
        assert_eq!(plan_for("system.sleep", Os::Linux).unwrap(), ("systemctl", vec!["suspend"]));
        assert!(plan_for("system.explode", Os::Mac).is_none());
        assert!(run("system.explode").is_err());
    }
}
