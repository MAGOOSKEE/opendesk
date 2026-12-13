//! The project owner's GitHub picture for the Credits page. Fetched the first time the page is opened, then kept
//! next to the settings. Best effort: without it the page shows an initial instead.

use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

pub const OWNER: &str = "MAGOOSKEE";

fn folder() -> Option<PathBuf> {
    Some(crate::config::path()?.parent()?.to_path_buf())
}

/// GitHub serves PNG or JPEG; the file name has to say which for it to load.
fn extension(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else {
        None
    }
}

pub fn cached() -> Option<PathBuf> {
    ["png", "jpg"].iter().map(|e| folder().map(|f| f.join(format!("avatar-{OWNER}.{e}")))).flatten().find(|p| p.is_file())
}

pub fn fetch() -> Option<PathBuf> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(8)).build();
    let reply = agent.get(&format!("https://github.com/{OWNER}.png?size=128")).call().ok()?;
    let mut data = Vec::new();
    reply.into_reader().take(2_000_000).read_to_end(&mut data).ok()?;
    let path = folder()?.join(format!("avatar-{OWNER}.{}", extension(&data)?));
    std::fs::create_dir_all(path.parent()?).ok()?;
    std::fs::write(&path, data).ok()?;
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_are_kept() {
        assert_eq!(extension(b"\x89PNG\r\n\x1a\nrest"), Some("png"));
        assert_eq!(extension(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
        assert_eq!(extension(b"<html>not found</html>"), None);
    }
}
