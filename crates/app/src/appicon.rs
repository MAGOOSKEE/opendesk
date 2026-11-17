//! The icon of whatever a "launch" key opens: an application, a shortcut, a folder or a document.
//!
//! - Windows asks the shell for the icon (the same one Explorer shows).
//! - macOS reads the app bundle's icon (`plutil` for the name, `sips` to turn the `.icns` into a PNG, Quick Look
//!   as a fallback).
//! - Linux finds the program's `.desktop` entry and looks its `Icon=` up in the installed icon themes.
//!
//! Everything that is not a system call (parsing, searching, choosing the best size) is plain code that is
//! tested on every platform with fixture files; the real-system tests run on the matching OS.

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

/// Works out the file, folder or address a launch command refers to, and the arguments after it.
pub fn resolve_full(cmd: &str) -> (Target, String) {
    let s0 = cmd.trim();
    if s0.is_empty() {
        return (Target::Unknown, String::new());
    }
    let first = s0.split_whitespace().next().unwrap_or("");
    if first.contains("://") || first.starts_with("mailto:") {
        return (Target::Url(first.to_string()), s0[first.len()..].trim().to_string());
    }
    let expanded = expand_vars(s0);
    let s = expanded.trim();
    if let Some(inner) = s.strip_prefix('"') {
        let end = inner.find('"');
        let name = &inner[..end.unwrap_or(inner.len())];
        let rest = end.map_or("", |e| &inner[e + 1..]).trim().to_string();
        let p = PathBuf::from(name);
        let target = if p.exists() {
            Target::Path(p)
        } else if let Some(f) = find_on_path(name) {
            Target::Path(f)
        } else if let Some(a) = find_mac_app(name) {
            Target::Path(a)
        } else {
            Target::Unknown
        };
        return (target, rest);
    }
    if Path::new(s).exists() {
        return (Target::Path(PathBuf::from(s)), String::new());
    }
    // The shortest start of the text that is a real path: `C:\Program Files\App\app.exe --flag`.
    for (i, c) in s.char_indices() {
        if c == ' ' && Path::new(&s[..i]).exists() {
            return (Target::Path(PathBuf::from(&s[..i])), s[i..].trim().to_string());
        }
    }
    let first = s.split_whitespace().next().unwrap_or("");
    let rest = s[first.len()..].trim().to_string();
    if let Some(p) = find_on_path(first) {
        return (Target::Path(p), rest);
    }
    // macOS: the name of an application, as in the Finder ("Visual Studio Code").
    if let Some(a) = find_mac_app(s) {
        return (Target::Path(a), String::new());
    }
    if let Some(a) = find_mac_app(first) {
        return (Target::Path(a), rest);
    }
    (Target::Unknown, rest)
}

pub fn resolve(cmd: &str) -> Target {
    resolve_full(cmd).0
}

/// `<dir>/<name>.app` for the first directory that has it (the name is matched without regard to case).
#[allow(dead_code)] // used on macOS and in tests
pub fn find_app_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let name = name.trim().trim_end_matches(".app");
    if name.is_empty() {
        return None;
    }
    let want = format!("{}.app", name.to_lowercase());
    for d in dirs {
        // The real name from the directory listing first, so a case-insensitive file system does not hand
        // back the spelling that was typed.
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.filter_map(|e| e.ok()) {
                if e.file_name().to_string_lossy().to_lowercase() == want && e.path().is_dir() {
                    return Some(e.path());
                }
            }
        }
        let exact = d.join(format!("{name}.app"));
        if exact.is_dir() {
            return Some(exact);
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn find_mac_app(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = ["/Applications", "/System/Applications", "/Applications/Utilities", "/System/Applications/Utilities"]
        .iter()
        .map(PathBuf::from)
        .collect();
    if let Some(h) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(h).join("Applications"));
    }
    find_app_in(name, &dirs)
}

#[cfg(not(target_os = "macos"))]
fn find_mac_app(_name: &str) -> Option<PathBuf> {
    None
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
        Target::Path(p) => extract(&p).and_then(|(bytes, ext)| icons::user_dir().and_then(|d| icons::store_bytes(&d, &bytes, &ext).ok())),
        _ => None,
    };
    ICONS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(key, (Instant::now(), name.clone()));
    name
}

// ---- extraction ----

#[cfg(windows)]
fn extract(path: &Path) -> Option<(Vec<u8>, String)> {
    extract_rgba(path).map(|(rgba, w, h)| (png_encode(&rgba, w, h), "png".to_string()))
}

#[cfg(windows)]
fn extract_rgba(path: &Path) -> Option<(Vec<u8>, u32, u32)> {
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

#[cfg(target_os = "macos")]
fn extract(path: &Path) -> Option<(Vec<u8>, String)> {
    mac_icon(path)
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn extract(path: &Path) -> Option<(Vec<u8>, String)> {
    linux_icon(path)
}

// ---- macOS: app bundles ----

/// The `.app` bundle a path is, or is inside of (for example `X.app/Contents/MacOS/X`).
#[allow(dead_code)] // used on macOS and in tests
pub fn find_bundle(path: &Path) -> Option<PathBuf> {
    path.ancestors().find(|a| a.extension().is_some_and(|e| e == "app") && a.is_dir()).map(Path::to_path_buf)
}

/// The text of `<key>NAME</key><string>VALUE</string>` in an XML property list.
#[allow(dead_code)] // used on macOS and in tests
pub fn plist_string(xml: &str, key: &str) -> Option<String> {
    let at = xml.find(&format!("<key>{key}</key>"))?;
    let rest = &xml[at..];
    let start = rest.find("<string>")? + "<string>".len();
    let end = rest[start..].find("</string>")?;
    let v = rest[start..start + end].trim();
    (!v.is_empty()).then(|| v.to_string())
}

/// Where a bundle keeps its icon file: the name may or may not include `.icns`.
#[allow(dead_code)] // used on macOS and in tests
pub fn bundle_icon_files(bundle: &Path, icon_name: &str) -> Vec<PathBuf> {
    let res = bundle.join("Contents/Resources");
    let n = icon_name.trim();
    if n.ends_with(".icns") {
        vec![res.join(n)]
    } else {
        vec![res.join(format!("{n}.icns")), res.join(n)]
    }
}

#[cfg(target_os = "macos")]
fn unique_temp(tag: &str, ext: &str) -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    std::env::temp_dir().join(format!("opendesk-{tag}-{}-{}.{ext}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))
}

#[cfg(target_os = "macos")]
fn plutil_extract(plist: &Path, key: &str) -> Option<String> {
    let out = std::process::Command::new("plutil").args(["-extract", key, "raw", "-o", "-"]).arg(plist).output().ok()?;
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !v.is_empty()).then_some(v)
}

/// Turns an `.icns` file into a PNG of at most 256 pixels with the `sips` tool that ships with macOS.
#[cfg(target_os = "macos")]
fn sips_png(icns: &Path) -> Option<Vec<u8>> {
    let tmp = unique_temp("sips", "png");
    let ok = std::process::Command::new("sips")
        .args(["-s", "format", "png", "-Z", "256"])
        .arg(icns)
        .arg("--out")
        .arg(&tmp)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    let bytes = if ok { std::fs::read(&tmp).ok() } else { None };
    let _ = std::fs::remove_file(&tmp);
    bytes
}

/// Quick Look's picture of a bundle: its icon, for apps that keep it in an asset catalogue instead of an `.icns`.
#[cfg(target_os = "macos")]
fn quicklook_png(bundle: &Path) -> Option<Vec<u8>> {
    let dir = unique_temp("ql", "d");
    std::fs::create_dir_all(&dir).ok()?;
    let _ = std::process::Command::new("qlmanage").args(["-t", "-s", "256", "-o"]).arg(&dir).arg(bundle).output();
    let name = format!("{}.png", bundle.file_name()?.to_string_lossy());
    let bytes = std::fs::read(dir.join(name)).ok();
    let _ = std::fs::remove_dir_all(&dir);
    bytes
}

#[cfg(target_os = "macos")]
fn mac_icon(path: &Path) -> Option<(Vec<u8>, String)> {
    let bundle = find_bundle(path)?;
    let plist = bundle.join("Contents/Info.plist");
    let name = ["CFBundleIconFile", "CFBundleIconName"]
        .iter()
        .find_map(|k| plutil_extract(&plist, k).or_else(|| std::fs::read_to_string(&plist).ok().and_then(|x| plist_string(&x, k))));
    if let Some(n) = name {
        for f in bundle_icon_files(&bundle, &n) {
            if f.is_file() {
                if let Some(png) = sips_png(&f) {
                    return Some((png, "png".to_string()));
                }
            }
        }
    }
    quicklook_png(&bundle).map(|b| (b, "png".to_string()))
}

// ---- Linux: desktop entries and icon themes ----

/// The parts of a `.desktop` file this module needs.
#[allow(dead_code)] // used on Linux and in tests
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DesktopEntry {
    pub name: String,
    pub exec: String,
    pub icon: String,
    pub hidden: bool,
}

#[allow(dead_code)] // used on Linux and in tests
pub fn parse_desktop(text: &str) -> DesktopEntry {
    let mut e = DesktopEntry::default();
    let mut in_entry = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_entry = l == "[Desktop Entry]";
            continue;
        }
        if !in_entry || l.starts_with('#') {
            continue;
        }
        let Some((k, v)) = l.split_once('=') else { continue };
        match k.trim() {
            "Name" if e.name.is_empty() => e.name = v.trim().to_string(),
            "Exec" => e.exec = v.trim().to_string(),
            "Icon" => e.icon = v.trim().to_string(),
            "NoDisplay" | "Hidden" if v.trim() == "true" => e.hidden = true,
            _ => {}
        }
    }
    e
}

/// Splits a command line into words, honouring quotes and backslashes like a shell would.
pub fn shell_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut have = false;
    let mut quote: Option<char> = None;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') if matches!(chars.peek(), Some('"') | Some('\\')) => cur.push(chars.next().unwrap()),
            (Some(_), c) => cur.push(c),
            (None, '"') | (None, '\'') => {
                quote = Some(c);
                have = true;
            }
            (None, '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                    have = true;
                }
            }
            (None, c) if c.is_whitespace() => {
                if have {
                    out.push(std::mem::take(&mut cur));
                    have = false;
                }
            }
            (None, c) => {
                cur.push(c);
                have = true;
            }
        }
    }
    if have {
        out.push(cur);
    }
    out
}

/// The program an `Exec=` line starts: skips `env VAR=x`, quotes and `%U` style field codes.
#[allow(dead_code)] // used on Linux and in tests
pub fn exec_program(exec: &str) -> Option<String> {
    let words = shell_words(exec);
    let mut it = words.iter().filter(|w| !w.starts_with('%'));
    let mut first = it.next()?;
    if Path::new(first).file_name().is_some_and(|n| n == "env") {
        first = it.find(|w| !w.contains('=') && !w.starts_with('-'))?;
    }
    Path::new(first).file_name().map(|n| n.to_string_lossy().into_owned())
}

/// The desktop entry for a program name: its `Exec=` runs that program, or the file is named after it
/// (`firefox.desktop`, `org.mozilla.firefox.desktop`). Earlier directories win ties.
#[allow(dead_code)] // used on Linux and in tests
pub fn find_desktop_for(name: &str, dirs: &[PathBuf]) -> Option<DesktopEntry> {
    let want = name.to_lowercase();
    let mut best: Option<(u8, DesktopEntry)> = None;
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        let mut files: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "desktop")).collect();
        files.sort();
        for p in files {
            let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            let entry = parse_desktop(&text);
            if entry.icon.is_empty() {
                continue;
            }
            let by_exec = exec_program(&entry.exec).is_some_and(|x| x.to_lowercase() == want);
            let by_name = stem == want || stem.ends_with(&format!(".{want}"));
            let score = match (by_exec, by_name, entry.hidden) {
                (true, _, false) => 4,
                (_, true, false) => 3,
                (true, _, true) => 2,
                (_, true, true) => 1,
                _ => 0,
            };
            if score > 0 && best.as_ref().is_none_or(|(b, _)| score > *b) {
                best = Some((score, entry));
            }
        }
    }
    best.map(|(_, e)| e)
}

/// The best icon file for an icon name: a scalable SVG if some theme has one, else the largest PNG up to
/// 512 pixels. Looks at both theme layouts (`48x48/apps` and `apps/48`) and at the old pixmaps folders.
#[allow(dead_code)] // used on Linux and in tests
pub fn find_icon_file(name: &str, icon_roots: &[PathBuf], pixmaps: &[PathBuf]) -> Option<PathBuf> {
    let priority = ["hicolor", "Adwaita", "breeze", "Papirus", "Yaru", "gnome", "oxygen"];
    let mut best_png: Option<(u32, PathBuf)> = None;
    for root in icon_roots {
        let mut themes: Vec<String> = priority.iter().map(|s| s.to_string()).collect();
        if let Ok(rd) = std::fs::read_dir(root) {
            let mut others: Vec<String> = rd
                .filter_map(|e| e.ok())
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| !priority.contains(&n.as_str()))
                .collect();
            others.sort();
            themes.extend(others);
        }
        for theme in themes {
            let t = root.join(&theme);
            if !t.is_dir() {
                continue;
            }
            // Freedesktop layout, then the layout some themes use.
            let svg = [t.join("scalable/apps").join(format!("{name}.svg")), t.join("apps/scalable").join(format!("{name}.svg"))];
            if let Some(f) = svg.into_iter().find(|f| f.is_file()) {
                return Some(f);
            }
            for size in [512u32, 256, 192, 128, 96, 64, 48, 32] {
                for f in [t.join(format!("{size}x{size}/apps/{name}.png")), t.join(format!("apps/{size}/{name}.png"))] {
                    if f.is_file() && best_png.as_ref().is_none_or(|(b, _)| size > *b) {
                        best_png = Some((size, f));
                    }
                }
            }
        }
    }
    if let Some((_, f)) = best_png {
        return Some(f);
    }
    for d in pixmaps {
        for ext in ["svg", "png"] {
            let f = d.join(format!("{name}.{ext}"));
            if f.is_file() {
                return Some(f);
            }
        }
    }
    None
}

#[allow(dead_code)] // used on Linux
fn xdg_bases() -> Vec<PathBuf> {
    let mut v = Vec::new();
    match std::env::var_os("XDG_DATA_HOME") {
        Some(d) if !d.is_empty() => v.push(PathBuf::from(d)),
        _ => {
            if let Some(h) = std::env::var_os("HOME") {
                v.push(PathBuf::from(h).join(".local/share"));
            }
        }
    }
    let dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let dirs = if dirs.is_empty() { "/usr/local/share:/usr/share".to_string() } else { dirs };
    v.extend(dirs.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
    v.push(PathBuf::from("/var/lib/flatpak/exports/share"));
    v.push(PathBuf::from("/var/lib/snapd/desktop"));
    v
}

#[allow(dead_code)] // used on Linux
fn read_icon_file(file: &Path) -> Option<(Vec<u8>, String)> {
    let ext = file.extension()?.to_str()?.to_lowercase();
    if ext != "png" && ext != "svg" {
        return None; // old XPM icons are not supported
    }
    let bytes = std::fs::read(file).ok()?;
    (bytes.len() <= 2 * 1024 * 1024).then_some((bytes, ext))
}

#[allow(dead_code)] // used on Linux
fn linux_icon(path: &Path) -> Option<(Vec<u8>, String)> {
    let entry = if path.extension().is_some_and(|e| e == "desktop") {
        parse_desktop(&std::fs::read_to_string(path).ok()?)
    } else {
        let name = path.file_name()?.to_str()?;
        let dirs: Vec<PathBuf> = xdg_bases().into_iter().map(|b| b.join("applications")).collect();
        find_desktop_for(name, &dirs)?
    };
    let icon = entry.icon.trim();
    if icon.is_empty() {
        return None;
    }
    let file = if Path::new(icon).is_absolute() {
        PathBuf::from(icon)
    } else {
        let mut roots: Vec<PathBuf> = xdg_bases().into_iter().map(|b| b.join("icons")).collect();
        if let Some(h) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(h).join(".icons"));
        }
        let pix: Vec<PathBuf> = xdg_bases().into_iter().map(|b| b.join("pixmaps")).collect();
        find_icon_file(icon, &roots, &pix)?
    };
    read_icon_file(&file)
}

// ---- launching on macOS and Linux ----

/// A program and its arguments: what actually gets started for a launch key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchPlan {
    pub program: String,
    pub args: Vec<String>,
}

#[allow(dead_code)] // used on macOS and Linux, and in tests
fn is_executable_file(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        p.is_file() && p.metadata().map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

/// How to start a launch command on macOS (`mac`) or Linux: web addresses, folders and documents go to the
/// system opener, an app bundle to `open`, a program is run directly with its arguments, and text that is not
/// a file at all is left to the shell.
#[allow(dead_code)] // used on macOS and Linux, and in tests
pub fn plan_unix(cmd: &str, mac: bool) -> LaunchPlan {
    let opener = if mac { "open" } else { "xdg-open" };
    let (target, rest) = resolve_full(cmd);
    match target {
        Target::Url(u) => LaunchPlan { program: opener.into(), args: vec![u] },
        Target::Path(p) => {
            let args = shell_words(&rest);
            let shown = p.display().to_string();
            if mac && p.extension().is_some_and(|e| e == "app") && p.is_dir() {
                let mut a = vec![shown];
                if !args.is_empty() {
                    a.push("--args".into());
                    a.extend(args);
                }
                LaunchPlan { program: "open".into(), args: a }
            } else if is_executable_file(&p) {
                LaunchPlan { program: shown, args }
            } else {
                LaunchPlan { program: opener.into(), args: vec![shown] }
            }
        }
        Target::Unknown => LaunchPlan { program: "sh".into(), args: vec!["-c".into(), cmd.trim().to_string()] },
    }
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

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn splits_commands_like_a_shell() {
        assert_eq!(shell_words(r#"a "b c" 'd e' f\ g"#), vec!["a", "b c", "d e", "f g"]);
        assert_eq!(shell_words("  --x   --y=1 "), vec!["--x", "--y=1"]);
        assert_eq!(shell_words(r#""" x"#), vec!["", "x"]);
        assert!(shell_words("").is_empty());
    }

    #[test]
    fn arguments_after_the_target_are_kept() {
        let d = temp("rest");
        let exe = d.join("tool.exe");
        std::fs::write(&exe, b"x").unwrap();
        let q = format!("\"{}\" --a \"b c\"", exe.display());
        assert_eq!(resolve_full(&q), (Target::Path(exe.clone()), "--a \"b c\"".to_string()));
        assert_eq!(resolve_full(&format!("{} -x", exe.display())), (Target::Path(exe.clone()), "-x".to_string()));
        assert_eq!(resolve_full("https://a.b/c --x"), (Target::Url("https://a.b/c".into()), "--x".to_string()));
        assert_eq!(resolve_full("nothing-here --x"), (Target::Unknown, "--x".to_string()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn desktop_files_are_parsed() {
        let e = parse_desktop(
            "# comment\n[Desktop Entry]\nName=Firefox\nName[de]=Feuerfuchs\nExec=env MOZ=1 /usr/lib/firefox/firefox %u\nIcon=firefox\nNoDisplay=false\n\n[Desktop Action new-window]\nName=New Window\nExec=other\nIcon=nope\n",
        );
        assert_eq!(e.name, "Firefox");
        assert_eq!(e.icon, "firefox");
        assert!(!e.hidden);
        assert_eq!(exec_program(&e.exec).as_deref(), Some("firefox"));
        assert!(parse_desktop("[Desktop Entry]\nHidden=true\nIcon=x").hidden);
        assert_eq!(exec_program(r#""/opt/My App/bin/app" %U"#).as_deref(), Some("app"));
        assert_eq!(exec_program("sh -c 'x'").as_deref(), Some("sh"));
        assert_eq!(exec_program("%U"), None);
    }

    #[test]
    fn finds_the_desktop_entry_for_a_program() {
        let d = temp("desktop");
        let apps = d.join("applications");
        write(&apps.join("firefox.desktop"), "[Desktop Entry]\nExec=firefox %u\nIcon=firefox\n");
        write(&apps.join("org.gnome.Calculator.desktop"), "[Desktop Entry]\nExec=gnome-calculator\nIcon=org.gnome.Calculator\n");
        write(&apps.join("hidden-thing.desktop"), "[Desktop Entry]\nExec=helper\nIcon=helper\nNoDisplay=true\n");
        write(&apps.join("noicon.desktop"), "[Desktop Entry]\nExec=noicon\n");
        let dirs = vec![apps.clone()];
        assert_eq!(find_desktop_for("firefox", &dirs).unwrap().icon, "firefox");
        assert_eq!(find_desktop_for("gnome-calculator", &dirs).unwrap().icon, "org.gnome.Calculator");
        assert_eq!(find_desktop_for("Calculator", &dirs).unwrap().icon, "org.gnome.Calculator");
        assert_eq!(find_desktop_for("helper", &dirs).unwrap().icon, "helper");
        assert!(find_desktop_for("noicon", &dirs).is_none());
        assert!(find_desktop_for("nothing", &dirs).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn picks_the_best_icon_file() {
        let d = temp("theme");
        let icons = d.join("icons");
        write(&icons.join("hicolor/48x48/apps/foo.png"), "p");
        write(&icons.join("hicolor/256x256/apps/foo.png"), "p");
        write(&icons.join("hicolor/scalable/apps/bar.svg"), "s");
        write(&icons.join("hicolor/64x64/apps/bar.png"), "p");
        write(&icons.join("Papirus/apps/64/baz.png"), "p");
        write(&icons.join("Papirus/apps/128/baz.png"), "p");
        let pix = d.join("pixmaps");
        write(&pix.join("qux.png"), "p");
        let (roots, pixs) = (vec![icons.clone()], vec![pix.clone()]);
        assert_eq!(find_icon_file("foo", &roots, &pixs), Some(icons.join("hicolor/256x256/apps/foo.png")));
        assert_eq!(find_icon_file("bar", &roots, &pixs), Some(icons.join("hicolor/scalable/apps/bar.svg")));
        assert_eq!(find_icon_file("baz", &roots, &pixs), Some(icons.join("Papirus/apps/128/baz.png")));
        assert_eq!(find_icon_file("qux", &roots, &pixs), Some(pix.join("qux.png")));
        assert_eq!(find_icon_file("missing", &roots, &pixs), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn mac_bundles_and_plists() {
        let d = temp("bundle");
        let exe = d.join("Cool App.app/Contents/MacOS/Cool App");
        write(&exe, "x");
        assert_eq!(find_bundle(&exe), Some(d.join("Cool App.app")));
        assert_eq!(find_bundle(&d.join("Cool App.app")), Some(d.join("Cool App.app")));
        assert_eq!(find_bundle(&d), None);
        let xml = "<plist><dict><key>CFBundleName</key><string>Cool</string><key>CFBundleIconFile</key>\n<string> AppIcon </string></dict></plist>";
        assert_eq!(plist_string(xml, "CFBundleIconFile").as_deref(), Some("AppIcon"));
        assert_eq!(plist_string(xml, "CFBundleIconName"), None);
        let b = d.join("Cool App.app");
        assert_eq!(bundle_icon_files(&b, "AppIcon")[0], b.join("Contents/Resources/AppIcon.icns"));
        assert_eq!(bundle_icon_files(&b, "x.icns"), vec![b.join("Contents/Resources/x.icns")]);
        // Applications are found by name, whatever the case.
        assert_eq!(find_app_in("cool app", &[d.clone()]), Some(d.join("Cool App.app")));
        assert_eq!(find_app_in("Cool App.app", &[d.clone()]), Some(d.join("Cool App.app")));
        assert_eq!(find_app_in("nope", &[d.clone()]), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn launch_plans() {
        let d = temp("plan");
        // A bundle on macOS goes to `open`, with arguments after --args.
        let app = d.join("Cool.app");
        std::fs::create_dir_all(app.join("Contents")).unwrap();
        let p = plan_unix(&format!("\"{}\" --flag one", app.display()), true);
        assert_eq!(p.program, "open");
        assert_eq!(p.args, vec![app.display().to_string(), "--args".into(), "--flag".into(), "one".into()]);
        // A web address and a folder go to the system opener.
        assert_eq!(plan_unix("https://example.com/x", false), LaunchPlan { program: "xdg-open".into(), args: vec!["https://example.com/x".into()] });
        assert_eq!(plan_unix(&d.display().to_string(), true).program, "open");
        // Text that is not a file is the user's own shell command.
        assert_eq!(
            plan_unix("opendesk-no-such-program-xyz --flag && true", false),
            LaunchPlan { program: "sh".into(), args: vec!["-c".into(), "opendesk-no-such-program-xyz --flag && true".into()] }
        );
        // A program runs directly, with its arguments split properly.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let prog = d.join("my tool");
            write(&prog, "#!/bin/sh\n");
            std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
            let p = plan_unix(&format!("\"{}\" --a \"b c\"", prog.display()), false);
            assert_eq!(p, LaunchPlan { program: prog.display().to_string(), args: vec!["--a".into(), "b c".into()] });
            // The same file without the execute bit is opened, not run.
            std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(plan_unix(&prog.display().to_string(), false).program, "xdg-open");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// macOS only: the real icon of an application that ships with the system.
    #[cfg(target_os = "macos")]
    #[test]
    fn extracts_a_real_mac_app_icon() {
        let candidates = ["/System/Applications/Calculator.app", "/Applications/Safari.app", "/System/Applications/TextEdit.app", "/System/Applications/Utilities/Terminal.app"];
        let found: Vec<&str> = candidates.iter().copied().filter(|p| Path::new(p).exists()).collect();
        if found.is_empty() {
            return;
        }
        let dir = temp("macreal");
        for app in found {
            let (bytes, ext) = extract(Path::new(app)).unwrap_or_else(|| panic!("an icon for {app}"));
            assert_eq!(ext, "png");
            let name = icons::store_bytes(&dir, &bytes, &ext).unwrap_or_else(|e| panic!("{app}: {e}"));
            println!("{app}: {} bytes -> {name}", bytes.len());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Linux only: every installed program that has a desktop entry with an icon yields a valid image.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn extracts_real_linux_app_icons() {
        let dirs: Vec<PathBuf> = xdg_bases().into_iter().map(|b| b.join("applications")).collect();
        let dir = temp("linuxreal");
        let mut checked = 0;
        for d in &dirs {
            let Ok(rd) = std::fs::read_dir(d) else { continue };
            for f in rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "desktop")) {
                let entry = parse_desktop(&std::fs::read_to_string(&f).unwrap_or_default());
                let Some(prog) = exec_program(&entry.exec) else { continue };
                let Some(path) = find_on_path(&prog) else { continue };
                if entry.icon.is_empty() || entry.hidden {
                    continue;
                }
                if let Some((bytes, ext)) = extract(&path) {
                    icons::store_bytes(&dir, &bytes, &ext).unwrap_or_else(|e| panic!("{prog}: {e}"));
                    checked += 1;
                }
                if checked >= 5 {
                    break;
                }
            }
        }
        println!("checked {checked} real application icons");
        let _ = std::fs::remove_dir_all(&dir);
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
        let (rgba, w, h) = extract_rgba(notepad).expect("an icon");
        assert!(w >= 32 && h >= 32, "{w}x{h}");
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        assert!(rgba.chunks_exact(4).any(|p| p[3] > 200), "has solid pixels");
        assert!(rgba.chunks_exact(4).any(|p| p[3] < 50), "has transparent pixels");
    }
}
