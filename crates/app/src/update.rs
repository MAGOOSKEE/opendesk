//! Finding and installing newer versions from the project's GitHub releases.
//!
//! OpenDesk only ever asks; nothing is installed until the user says so. An installed Windows copy downloads the
//! new setup program, checks it against the digest GitHub publishes for it, and runs it. Any other copy (portable,
//! macOS, Linux) is sent to the release page instead.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const LATEST: &str = "https://api.github.com/repos/MAGOOSKEE/opendesk/releases/latest";
/// Downloads must come from this project's releases.
pub const DOWNLOADS: &str = "https://github.com/MAGOOSKEE/opendesk/releases/download/";
pub const RELEASES: &str = "https://github.com/MAGOOSKEE/opendesk/releases/latest";
/// Far more than any installer of ours; stops a wrong answer from filling the disk.
const LIMIT: u64 = 200 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installer {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// SHA-256 in lower case hex.
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// The Windows setup program, when the release has one that can be checked.
    pub installer: Option<Installer>,
}

/// `v1.2.3` or `1.2` as numbers; None for anything else.
fn numbers(v: &str) -> Option<(u32, u32, u32)> {
    let mut parts = v.trim().trim_start_matches('v').split('.');
    let mut next = |needed: bool| match parts.next() {
        Some(p) => p.parse::<u32>().ok(),
        None => (!needed).then_some(0),
    };
    let out = (next(true)?, next(true)?, next(false)?);
    parts.next().is_none().then_some(out)
}

pub fn newer(found: &str, current: &str) -> bool {
    matches!((numbers(found), numbers(current)), (Some(f), Some(c)) if f > c)
}

/// Reads GitHub's answer about the latest release. `from` is where its downloads must start.
pub fn parse(body: &str, current: &str, from: &str) -> Result<Option<Release>, String> {
    let v: Value = serde_json::from_str(body).map_err(|_| "GitHub's answer could not be read.".to_string())?;
    let tag = v.get("tag_name").and_then(Value::as_str).ok_or("GitHub's answer names no release.")?;
    if !newer(tag, current) {
        return Ok(None);
    }
    let version = tag.trim_start_matches('v').to_string();
    let wanted = format!("OpenDesk-{version}-windows-x86_64-setup.exe");
    let installer = v.get("assets").and_then(Value::as_array).into_iter().flatten().find_map(|a| {
        let text = |k: &str| a.get(k).and_then(Value::as_str);
        let (name, url) = (text("name")?, text("browser_download_url")?);
        let sha256 = text("digest")?.strip_prefix("sha256:")?.to_ascii_lowercase();
        let size = a.get("size").and_then(Value::as_u64)?;
        let sound = name == wanted && url.starts_with(from) && url.ends_with(&wanted) && sha256.len() == 64 && sha256.bytes().all(|c| c.is_ascii_hexdigit()) && size <= LIMIT;
        sound.then(|| Installer { name: wanted.clone(), url: url.to_string(), size, sha256 })
    });
    Ok(Some(Release { version, installer }))
}

fn agent() -> ureq::Agent {
    // Nothing about the user is sent: only which program is asking.
    ureq::AgentBuilder::new().timeout(Duration::from_secs(120)).user_agent(concat!("OpenDesk/", env!("CARGO_PKG_VERSION"))).build()
}

/// The newer release, if there is one.
pub fn check(url: &str, current: &str, from: &str) -> Result<Option<Release>, String> {
    match agent().get(url).set("Accept", "application/vnd.github+json").timeout(Duration::from_secs(15)).call() {
        Ok(r) => parse(&r.into_string().map_err(|_| "GitHub's answer could not be read.".to_string())?, current, from),
        // No release at all yet.
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(ureq::Error::Status(code, _)) => Err(format!("GitHub answered {code}. Try again later.")),
        Err(e) => Err(format!("Could not reach GitHub: {}", e.kind())),
    }
}

/// Downloads the installer into `dir` and returns it only if it is byte for byte what the release says.
pub fn download(installer: &Installer, dir: &Path) -> Result<PathBuf, String> {
    let response = agent().get(&installer.url).call().map_err(|e| format!("The download failed: {e}"))?;
    let mut data = Vec::new();
    response.into_reader().take(installer.size + 1).read_to_end(&mut data).map_err(|e| format!("The download failed: {e}"))?;
    let digest: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
    if data.len() as u64 != installer.size || digest != installer.sha256 {
        return Err("The download does not match the release, so it was thrown away. Try again later.".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join(&installer.name);
    std::fs::write(&path, &data).map_err(|e| format!("Could not save the download: {e}"))?;
    Ok(path)
}

/// Whether this copy was put here by the setup program (and so can be updated by one).
pub fn installed_copy() -> bool {
    cfg!(windows) && std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("unins000.exe").is_file())).unwrap_or(false)
}

/// Starts the setup program a few seconds from now, giving this copy time to close. It installs without asking
/// questions and opens OpenDesk again.
#[cfg(windows)]
pub fn run_installer(setup: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let path = setup.to_str().filter(|p| !p.contains('"') && !p.contains('%')).ok_or("The download's folder name cannot be used.")?;
    std::process::Command::new("cmd")
        .raw_arg(format!("/C \"ping -n 4 127.0.0.1 >nul & \"{path}\" /SILENT /SUPPRESSMSGBOXES /NORESTART /RELAUNCH=1\""))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not start the installer: {e}"))
}

#[cfg(not(windows))]
pub fn run_installer(_setup: &Path) -> Result<(), String> {
    Err("Updating in place is only for Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"; // "hello"

    fn answer(tag: &str, url: &str, digest: &str) -> String {
        let v = tag.trim_start_matches('v');
        format!(r#"{{"tag_name":"{tag}","assets":[{{"name":"other.zip","size":1,"browser_download_url":"{url}other.zip","digest":"sha256:{digest}"}},
            {{"name":"OpenDesk-{v}-windows-x86_64-setup.exe","size":5,"browser_download_url":"{url}{tag}/OpenDesk-{v}-windows-x86_64-setup.exe","digest":"sha256:{digest}"}}]}}"#)
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(newer("v0.10.0", "0.9.3") && newer("1.0", "0.99.99") && newer("v0.2.1", "0.2.0"));
        assert!(!newer("v0.2.0", "0.2.0") && !newer("v0.1.9", "0.2.0"));
        assert!(!newer("v1.0.0-beta", "0.2.0") && !newer("latest", "0.2.0") && !newer("v1.2.3.4", "0.2.0"));
    }

    #[test]
    fn only_a_checkable_installer_from_this_project_is_taken() {
        let good = parse(&answer("v0.3.0", DOWNLOADS, DIGEST), "0.2.0", DOWNLOADS).unwrap().unwrap();
        assert_eq!(good.version, "0.3.0");
        assert_eq!(good.installer.unwrap().name, "OpenDesk-0.3.0-windows-x86_64-setup.exe");
        assert_eq!(parse(&answer("v0.2.0", DOWNLOADS, DIGEST), "0.2.0", DOWNLOADS).unwrap(), None);
        for bad in [answer("v0.3.0", "https://example.com/", DIGEST), answer("v0.3.0", DOWNLOADS, "nothex")] {
            assert_eq!(parse(&bad, "0.2.0", DOWNLOADS).unwrap().unwrap().installer, None, "still announced, not installed");
        }
        assert!(parse("<html>", "0.2.0", DOWNLOADS).is_err());
    }

    #[test]
    fn a_download_is_kept_only_when_it_matches() {
        let dir = std::env::temp_dir().join(format!("opendesk-update-{}", std::process::id()));
        for (body, ok) in [("hello", true), ("jello", false), ("hello!", false)] {
            let (port, server) = crate::testhttp::serve(vec![(200, body)]);
            let installer = Installer { name: "setup.exe".into(), url: format!("http://127.0.0.1:{port}/setup.exe"), size: 5, sha256: DIGEST.into() };
            assert_eq!(download(&installer, &dir).is_ok(), ok, "{body}");
            server.join().unwrap();
            let _ = std::fs::remove_file(dir.join("setup.exe"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Against the real release: `cargo test -p opendesk the_published_release -- --ignored --nocapture`.
    #[test]
    #[ignore = "asks GitHub"]
    fn the_published_release_can_be_found_and_downloaded() {
        let release = check(LATEST, "0.0.1", DOWNLOADS).unwrap().expect("a release");
        let installer = release.installer.expect("an installer with a digest");
        let dir = std::env::temp_dir().join("opendesk-update-live");
        let path = download(&installer, &dir).unwrap();
        println!("{} {} bytes, verified", release.version, std::fs::metadata(&path).unwrap().len());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
