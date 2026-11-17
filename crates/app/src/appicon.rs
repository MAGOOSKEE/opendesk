//! The icon of whatever a "launch" key opens: an application, a shortcut, a folder or a document.
//!
//! Windows asks the shell for the icon (the same one Explorer shows). Other platforms fall back to a
//! generic glyph for now.

use crate::icons;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What a launch command points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Path(PathBuf),
    Url(String),
    Unknown,
}

fn expand_vars(s: &str) -> String {
    // %NAME% environment variables, as typed in the Windows Run box.
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                let name = &after[..end];
                match std::env::var(name) {
                    Ok(v) if !name.is_empty() => out.push_str(&v),
                    _ => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Looks for a bare command (`notepad`, `code`) on the PATH, trying the usual Windows extensions.
fn find_on_path(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains(['/', '\\']) {
        return None;
    }
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into()).split(';').map(|e| e.to_lowercase()).collect()
    } else {
        vec![String::new()]
    };
    for dir in std::env::split_paths(&std::env::var_os("PATH")?) {
        for ext in std::iter::once(&String::new()).chain(exts.iter()) {
            let p = dir.join(format!("{name}{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Works out the file, folder or address a launch command refers to, ignoring any arguments after it.
pub fn resolve(cmd: &str) -> Target {
    let s = cmd.trim();
    if s.is_empty() {
        return Target::Unknown;
    }
    let first = s.split_whitespace().next().unwrap_or("");
    if first.contains("://") || first.starts_with("mailto:") {
        return Target::Url(first.to_string());
    }
    let s = expand_vars(s);
    let s = s.trim();
    if let Some(inner) = s.strip_prefix('"') {
        let end = inner.find('"').unwrap_or(inner.len());
        let p = PathBuf::from(&inner[..end]);
        return if p.exists() { Target::Path(p) } else { find_on_path(&inner[..end]).map_or(Target::Unknown, Target::Path) };
    }
    if Path::new(s).exists() {
        return Target::Path(PathBuf::from(s));
    }
    // The longest start of the text that is a real path: `C:\Program Files\App\app.exe --flag`.
    let mut best: Option<&str> = None;
    for (i, c) in s.char_indices() {
        if c == ' ' && Path::new(&s[..i]).exists() {
            best = Some(&s[..i]);
            break;
        }
    }
    if let Some(b) = best {
        return Target::Path(PathBuf::from(b));
    }
    find_on_path(s.split_whitespace().next().unwrap_or("")).map_or(Target::Unknown, Target::Path)
}

/// A short readable name for the key: the application's name, the folder's name or the web site.
pub fn title(cmd: &str) -> String {
    let nice = |s: &str| {
        let mut c = s.chars();
        c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
    };
    match cached_resolve(cmd) {
        Target::Path(p) => {
            let name = if p.is_dir() { p.file_name() } else { p.file_stem() };
            name.and_then(|n| n.to_str()).map(nice).unwrap_or_else(|| cmd.trim().to_string())
        }
        Target::Url(u) => u
            .split("://")
            .nth(1)
            .and_then(|r| r.split(['/', '?', '#']).next())
            .map(|h| h.trim_start_matches("www.").to_string())
            .unwrap_or(u),
        Target::Unknown => cmd.split_whitespace().next().map(nice).unwrap_or_default(),
    }
}

// ---- caches: the window redraws often, the file system should not be asked every time ----

static RESOLVED: Mutex<Option<HashMap<String, (Instant, Target)>>> = Mutex::new(None);
static ICONS: Mutex<Option<HashMap<String, (Instant, Option<String>)>>> = Mutex::new(None);
const TTL: Duration = Duration::from_secs(30);

pub fn cached_resolve(cmd: &str) -> Target {
    let mut g = RESOLVED.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    if let Some((t, v)) = map.get(cmd) {
        if t.elapsed() < TTL {
            return v.clone();
        }
    }
    let v = resolve(cmd);
    map.insert(cmd.to_string(), (Instant::now(), v.clone()));
    v
}

/// The icon (`file:<name>`) of what a launch command opens, extracted once and stored with the other
/// images. `None` when there is none to show: use a generic glyph.
pub fn icon_for(cmd: &str) -> Option<String> {
    let key = cmd.trim().to_string();
    {
        let mut g = ICONS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((t, v)) = g.get_or_insert_with(HashMap::new).get(&key) {
            if t.elapsed() < Duration::from_secs(300) {
                return v.clone();
            }
        }
    }
    let name = match cached_resolve(cmd) {
        Target::Path(p) => extract(&p).and_then(|(rgba, w, h)| {
            let png = png_encode(&rgba, w, h);
            icons::user_dir().and_then(|d| icons::store_bytes(&d, &png, "png").ok())
        }),
        _ => None,
    };
    ICONS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(key, (Instant::now(), name.clone()));
    name
}

// ---- extraction ----

#[cfg(windows)]
fn extract(path: &Path) -> Option<(Vec<u8>, u32, u32)> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_SYSICONINDEX, SHIL_JUMBO};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let mut info = SHFILEINFOW::default();
        let r = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        );
        if r == 0 {
            return None;
        }
        // The 256 pixel "jumbo" size; Windows scales up smaller icons.
        let list: IImageList = SHGetImageList(SHIL_JUMBO as i32).ok()?;
        let hicon = list.GetIcon(info.iIcon, ILD_TRANSPARENT.0 as u32).ok()?;

        let mut ii = ICONINFO::default();
        let got = GetIconInfo(hicon, &mut ii);
        let result = if got.is_ok() {
            let mut bm = BITMAP::default();
            GetObjectW(ii.hbmColor.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut BITMAP as *mut c_void));
            let (w, h) = (bm.bmWidth, bm.bmHeight);
            let mut out = None;
            if w > 0 && h > 0 && w <= 512 && h <= 512 {
                let mut bi = BITMAPINFO::default();
                bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                bi.bmiHeader.biWidth = w;
                bi.bmiHeader.biHeight = -h; // top down
                bi.bmiHeader.biPlanes = 1;
                bi.bmiHeader.biBitCount = 32;
                bi.bmiHeader.biCompression = BI_RGB.0;
                let mut buf = vec![0u8; (w * h * 4) as usize];
                let hdc = GetDC(None);
                let lines = GetDIBits(hdc, ii.hbmColor, 0, h as u32, Some(buf.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
                ReleaseDC(None, hdc);
                if lines > 0 {
                    // BGRA to RGBA; an icon without an alpha channel is shown fully opaque.
                    let any_alpha = buf.chunks_exact(4).any(|p| p[3] != 0);
                    for p in buf.chunks_exact_mut(4) {
                        p.swap(0, 2);
                        if !any_alpha {
                            p[3] = 255;
                        }
                    }
                    out = Some((buf, w as u32, h as u32));
                }
            }
            let _ = DeleteObject(ii.hbmColor.into());
            let _ = DeleteObject(ii.hbmMask.into());
            out
        } else {
            None
        };
        let _ = DestroyIcon(hicon);
        result
    }
}

#[cfg(not(windows))]
fn extract(_path: &Path) -> Option<(Vec<u8>, u32, u32)> {
    None
}

// ---- a minimal PNG writer, so an extracted icon can be stored like any other image ----

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

/// Encodes 8 bit RGBA pixels as a PNG (stored, uncompressed deflate blocks).
pub fn png_encode(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let stride = (w * 4) as usize;
    let mut raw = Vec::with_capacity((stride + 1) * h as usize);
    for y in 0..h as usize {
        raw.push(0); // filter: none
        raw.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65_535).peekable();
    while let Some(c) = chunks.next() {
        z.push(u8::from(chunks.peek().is_none()));
        z.extend_from_slice(&(c.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        z.extend_from_slice(c);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("opendesk-appicon-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn resolves_paths_with_arguments_and_quotes() {
        let d = temp("resolve");
        let exe = d.join("My App.exe");
        std::fs::write(&exe, b"x").unwrap();
        let plain = d.join("tool.exe");
        std::fs::write(&plain, b"x").unwrap();
        let exe_s = exe.display().to_string();
        assert_eq!(resolve(&exe_s), Target::Path(exe.clone()));
        assert_eq!(resolve(&format!("\"{exe_s}\" --flag 1")), Target::Path(exe.clone()));
        assert_eq!(resolve(&format!("{exe_s} --flag")), Target::Path(exe.clone()));
        assert_eq!(resolve(&format!("{} /s", plain.display())), Target::Path(plain.clone()));
        assert_eq!(resolve(&d.display().to_string()), Target::Path(d.clone()));
        assert_eq!(resolve(""), Target::Unknown);
        assert_eq!(resolve("definitely-not-a-real-file-xyz"), Target::Unknown);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn urls_and_variables() {
        assert_eq!(resolve("https://www.example.com/a?b=1"), Target::Url("https://www.example.com/a?b=1".into()));
        assert_eq!(resolve("mailto:a@b.c"), Target::Url("mailto:a@b.c".into()));
        assert_eq!(expand_vars("100%"), "100%");
        assert_eq!(expand_vars("%OPENDESK_NOPE%"), "%OPENDESK_NOPE%");
        std::env::set_var("OPENDESK_TEST_VAR", "abc");
        assert_eq!(expand_vars("x\\%OPENDESK_TEST_VAR%\\y"), "x\\abc\\y");
    }

    #[test]
    fn titles_are_short_and_readable() {
        let d = temp("title");
        let exe = d.join("spotify.exe");
        std::fs::write(&exe, b"x").unwrap();
        assert_eq!(title(&exe.display().to_string()), "Spotify");
        assert_eq!(title(&format!("\"{}\" --x", exe.display())), "Spotify");
        assert_eq!(title("https://www.youtube.com/watch?v=1"), "youtube.com");
        assert_eq!(title("not-a-thing --x"), "Not-a-thing");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_png_writer_makes_files_that_decode() {
        // A 3x2 image with some transparency.
        let rgba: Vec<u8> = (0..6).flat_map(|i| [i * 40, 255 - i * 40, 128, if i % 2 == 0 { 255 } else { 90 }]).collect();
        let png = png_encode(&rgba, 3, 2);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let dir = temp("png");
        // store_bytes refuses anything the image loader cannot decode.
        let name = icons::store_bytes(&dir, &png, "png").expect("decodes");
        assert!(name.starts_with("file:"));
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn extracts_the_real_icon_of_an_application() {
        let notepad = Path::new(r"C:\Windows\System32\notepad.exe");
        if !notepad.exists() {
            return;
        }
        let (rgba, w, h) = extract(notepad).expect("an icon");
        assert!(w >= 32 && h >= 32, "{w}x{h}");
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        assert!(rgba.chunks_exact(4).any(|p| p[3] > 200), "has solid pixels");
        assert!(rgba.chunks_exact(4).any(|p| p[3] < 50), "has transparent pixels");
    }
}
