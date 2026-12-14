//! Plugins: integrations people write themselves. A plugin is a folder holding `plugin.json`, which describes actions
//! for keys, dials and sliders; each one runs a program or calls a web address. See docs/PLUGINS.md.
//!
//! A plugin can run anything the user can, so none runs until it has been switched on, and it is switched off again
//! if its `plugin.json` changes.

use crate::integrations::{Category, Kind, SliderKind};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

/// How long a plugin's program or request may take.
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exec {
    /// A program and its arguments. No shell is involved.
    Run(Vec<String>),
    Http { method: String, url: String, headers: Vec<(String, String)>, body: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Act {
    pub id: String,
    pub label: String,
    pub short: String,
    /// Placeholder for the box a key, dial or slider fills in; empty means there is no box.
    pub hint: String,
    pub exec: Exec,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    pub id: String,
    pub label: String,
    /// Left out of exported backups.
    pub secret: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugin {
    /// The folder's name.
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub dir: PathBuf,
    /// Of `plugin.json`: what the user agreed to.
    pub hash: String,
    pub settings: Vec<Setting>,
    pub actions: Vec<Act>,
    pub dials: Vec<Act>,
    pub sliders: Vec<Act>,
}

impl Plugin {
    /// Everything it can run or call, one line each, for the question asked before it is switched on.
    pub fn what_it_does(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .actions
            .iter()
            .chain(&self.dials)
            .chain(&self.sliders)
            .map(|a| match &a.exec {
                Exec::Run(argv) => format!("runs {}", argv.join(" ")),
                Exec::Http { method, url, .. } => format!("{method} {url}"),
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

fn name_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_')
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").replace(['\t', '\r', '\n'], " ").trim().to_string()
}

fn parse_exec(v: &Value) -> Result<Exec, String> {
    match (v.get("run"), v.get("http")) {
        (Some(run), None) => {
            // Either one command, or one per system.
            let system = if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "macos" } else { "linux" };
            let run = if run.is_object() { run.get(system).or_else(|| run.get("default")).ok_or("\"run\" has nothing for this system")? } else { run };
            let argv: Option<Vec<String>> = run.as_array().map(|a| a.iter().map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or(None);
            match argv {
                Some(a) if a.first().is_some_and(|p| !p.trim().is_empty()) => {
                    if a[0].contains('{') {
                        return Err("the program in \"run\" cannot be a placeholder".into());
                    }
                    Ok(Exec::Run(a))
                }
                _ => Err("\"run\" must be a list of text, starting with the program".into()),
            }
        }
        (None, Some(h)) => {
            let url = text(h, "url");
            // The address must say where it goes; a setting may supply the start of it.
            if !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with('{')) {
                return Err("\"http\" needs a \"url\" starting with http:// or https://".into());
            }
            let method = Some(text(h, "method").to_ascii_uppercase()).filter(|m| !m.is_empty()).unwrap_or_else(|| "GET".into());
            if !["GET", "POST", "PUT", "PATCH", "DELETE"].contains(&method.as_str()) {
                return Err(format!("unknown method {method}"));
            }
            let headers = h.get("headers").and_then(Value::as_object).map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()).unwrap_or_default();
            let body = match h.get("body") {
                None => String::new(),
                Some(Value::String(s)) => s.clone(),
                Some(other) => other.to_string(),
            };
            Ok(Exec::Http { method, url, headers, body })
        }
        _ => Err("needs exactly one of \"run\" or \"http\"".into()),
    }
}

/// Reads a `plugin.json`. `id` is the folder's name.
pub fn parse(id: &str, dir: &Path, bytes: &[u8]) -> Result<Plugin, String> {
    if !name_ok(id) {
        return Err("The folder's name may only use a-z, 0-9, - and _ (40 at most).".into());
    }
    let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("plugin.json is not valid JSON: {e}"))?;
    let name = text(&v, "name");
    if name.is_empty() {
        return Err("plugin.json needs a \"name\".".into());
    }
    let settings = v
        .get("settings")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|s| {
            let id = text(s, "id");
            if !name_ok(&id) || ["arg", "value", "delta"].contains(&id.as_str()) {
                return Err(format!("A setting has a bad or reserved \"id\": {id:?}."));
            }
            let label = Some(text(s, "label")).filter(|l| !l.is_empty()).unwrap_or_else(|| id.clone());
            Ok(Setting { id, label, secret: s.get("secret").and_then(Value::as_bool).unwrap_or(false) })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let list = |key: &str| -> Result<Vec<Act>, String> {
        let mut seen = HashSet::new();
        v.get(key)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .map(|a| {
                let id = text(a, "id");
                if !name_ok(&id) || !seen.insert(id.clone()) {
                    return Err(format!("\"{key}\": every entry needs its own \"id\" (a-z, 0-9, - and _); got {id:?}."));
                }
                let label = Some(text(a, "label")).filter(|l| !l.is_empty()).ok_or_else(|| format!("{id} needs a \"label\"."))?;
                let short = Some(text(a, "short")).filter(|l| !l.is_empty()).unwrap_or_else(|| label.clone());
                let exec = parse_exec(a).map_err(|e| format!("{id}: {e}."))?;
                Ok(Act { id, label, short, hint: text(a, "arg"), exec })
            })
            .collect()
    };
    let (actions, dials, sliders) = (list("actions")?, list("dials")?, list("sliders")?);
    if actions.is_empty() && dials.is_empty() && sliders.is_empty() {
        return Err("plugin.json lists no \"actions\", \"dials\" or \"sliders\".".into());
    }
    let hash = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    Ok(Plugin { id: id.to_string(), name, description: text(&v, "description"), version: text(&v, "version"), dir: dir.to_path_buf(), hash, settings, actions, dials, sliders })
}

/// Every folder in `root`: a plugin, or why it could not be read.
pub fn load(root: &Path) -> Vec<Result<Plugin, (String, String)>> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    let mut dirs: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    dirs.iter()
        .map(|dir| {
            let id = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            std::fs::read(dir.join("plugin.json"))
                .map_err(|e| format!("No plugin.json could be read: {e}"))
                .and_then(|bytes| parse(&id, dir, &bytes))
                .map_err(|e| (id.clone(), e))
        })
        .collect()
}

/// Copies a plugin's folder into `root`. It arrives switched off.
pub fn install(root: &Path, from: &Path) -> Result<String, String> {
    let id = from.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let bytes = std::fs::read(from.join("plugin.json")).map_err(|_| "That folder has no plugin.json in it.".to_string())?;
    let plugin = parse(&id, from, &bytes)?;
    let to = root.join(&id);
    if to.exists() {
        return Err(format!("A plugin called {id} is already there. Remove its folder first."));
    }
    // A plugin is a few scripts; this keeps a wrongly chosen folder from being copied whole.
    let mut budget = (500usize, 20u64 * 1024 * 1024);
    let copied = copy_dir(from, &to, &mut budget);
    if copied.is_err() {
        let _ = std::fs::remove_dir_all(&to);
    }
    copied.map(|_| plugin.name)
}

fn copy_dir(from: &Path, to: &Path, budget: &mut (usize, u64)) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(from).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_dir(&entry.path(), &target, budget)?;
        } else if kind.is_file() {
            let size = entry.metadata().map_err(|e| e.to_string())?.len();
            if budget.0 == 0 || budget.1 < size {
                return Err("That folder is too big to be a plugin (500 files or 20 MB at most).".into());
            }
            *budget = (budget.0 - 1, budget.1 - size);
            std::fs::copy(entry.path(), target).map_err(|e| e.to_string())?;
        }
        // Links are not followed.
    }
    Ok(())
}

/// A small plugin to start from: one key, one dial and one slider, calling nothing but the computer itself.
pub const EXAMPLE_JSON: &str = include_str!("../../../docs/examples/plugins/hello/plugin.json");

// ---- the plugins in use ----

#[derive(Default)]
struct Registry {
    plugins: Vec<Arc<Plugin>>,
    on: HashSet<String>,
    settings: HashMap<String, HashMap<String, String>>,
    categories: Vec<&'static Category>,
    kinds: Vec<&'static Kind>,
    dials: Vec<&'static SliderKind>,
    sliders: Vec<&'static SliderKind>,
}

fn registry() -> &'static RwLock<Registry> {
    static R: OnceLock<RwLock<Registry>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// The rest of OpenDesk names actions with fixed text; a plugin's names are kept once each for as long as it runs.
fn keep(s: &str) -> &'static str {
    static SEEN: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut seen = SEEN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&k) = seen.get(s) {
        return k;
    }
    let k: &'static str = Box::leak(s.to_string().into_boxed_str());
    seen.insert(k);
    k
}

pub const PREFIX: &str = "plugin:";

fn kind_id(plugin: &str, act: &str) -> String {
    format!("{PREFIX}{plugin}/{act}")
}

/// Makes these the plugins in use. `agreed` holds the hash the user agreed to for each plugin that is switched on.
pub fn activate(plugins: Vec<Plugin>, agreed: &BTreeMap<String, String>, settings: &BTreeMap<(String, String), String>) {
    let mut r = registry().write().unwrap_or_else(|e| e.into_inner());
    let mut next = Registry::default();
    for p in plugins {
        if agreed.get(&p.id) == Some(&p.hash) {
            next.on.insert(p.id.clone());
        }
        let group = keep(&format!("{PREFIX}{}", p.id));
        if !p.actions.is_empty() {
            next.categories.push(Box::leak(Box::new(Category { label: keep(&p.name), ty: 4, group })));
        }
        for a in &p.actions {
            next.kinds.push(Box::leak(Box::new(Kind { id: keep(&kind_id(&p.id, &a.id)), group, label: keep(&a.label), short: keep(&a.short), hint: keep(&a.hint) })));
        }
        for (list, out) in [(&p.dials, &mut next.dials), (&p.sliders, &mut next.sliders)] {
            for a in list {
                out.push(Box::leak(Box::new(SliderKind { id: keep(&kind_id(&p.id, &a.id)), label: keep(&format!("{}: {}", p.name, a.label)), hint: keep(&a.hint) })));
            }
        }
        next.plugins.push(Arc::new(p));
    }
    for ((plugin, key), v) in settings {
        next.settings.entry(plugin.clone()).or_default().insert(key.clone(), v.clone());
    }
    *r = next;
}

fn read<T>(f: impl FnOnce(&Registry) -> T) -> T {
    f(&registry().read().unwrap_or_else(|e| e.into_inner()))
}

pub fn categories() -> Vec<&'static Category> {
    read(|r| r.categories.clone())
}

pub fn kinds() -> Vec<&'static Kind> {
    read(|r| r.kinds.clone())
}

pub fn dials() -> Vec<&'static SliderKind> {
    read(|r| r.dials.clone())
}

pub fn sliders() -> Vec<&'static SliderKind> {
    read(|r| r.sliders.clone())
}

/// Whether the plugin an action id or category belongs to is switched on.
pub fn is_on(id: &str) -> bool {
    let plugin = id.strip_prefix(PREFIX).unwrap_or(id).split('/').next().unwrap_or("");
    read(|r| r.on.contains(plugin))
}

// ---- running ----

/// Puts values where `{name}` stands. Anything else in braces (JSON, say) is left alone, and what is put in is not
/// looked at again.
pub fn fill(template: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}').and_then(|close| value(&after[..close]).map(|v| (v, close))) {
            Some((v, close)) => {
                out.push_str(&v);
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn percent_encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The text of a JSON string, without its quotes.
fn json_escape(s: &str) -> String {
    let quoted = Value::String(s.to_string()).to_string();
    quoted[1..quoted.len() - 1].to_string()
}

/// What a key, dial or slider passes on.
#[derive(Clone, Debug, Default)]
pub struct Given {
    pub arg: String,
    /// A slider's position in percent.
    pub value: Option<i32>,
    /// How far a dial moved, in percent; negative is anticlockwise.
    pub delta: Option<i32>,
}

impl Given {
    fn lookup(&self, settings: &HashMap<String, String>, name: &str) -> Option<String> {
        match name {
            "arg" => Some(self.arg.trim().to_string()),
            "value" => self.value.map(|v| v.to_string()),
            "delta" => self.delta.map(|v| v.to_string()),
            _ => settings.get(name).cloned(),
        }
    }
}

fn run_program(dir: &Path, argv: &[String], settings: &HashMap<String, String>, given: &Given) -> Result<String, String> {
    let filled: Vec<String> = argv.iter().map(|a| fill(a, |n| given.lookup(settings, n))).collect();
    // A file of the plugin's own comes before a program of the same name elsewhere.
    let own = dir.join(&filled[0]);
    let program = if own.is_file() { own } else { PathBuf::from(&filled[0]) };
    let mut cmd = std::process::Command::new(&program);
    cmd.args(&filled[1..]).current_dir(dir).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| format!("Could not start {}: {e}", filled[0]))?;
    // Read as it runs, so a talkative program is not left waiting for someone to listen.
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut kept = Vec::new();
            if let Some(mut p) = pipe {
                let mut buf = [0u8; 4096];
                while let Ok(n @ 1..) = p.read(&mut buf) {
                    let room = 4096usize.saturating_sub(kept.len());
                    kept.extend_from_slice(&buf[..n.min(room)]);
                }
            }
            let _ = tx.send(String::from_utf8_lossy(&kept).into_owned());
        });
        rx
    };
    let out = reader(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = reader(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let started = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None if started.elapsed() > TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{} took too long and was stopped.", filled[0]));
            }
            None => std::thread::sleep(Duration::from_millis(15)),
        }
    };
    // Something the program started may hold the pipe open; do not wait for that.
    let line = |rx: std::sync::mpsc::Receiver<String>| rx.recv_timeout(Duration::from_millis(500)).unwrap_or_default().lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").chars().take(120).collect::<String>();
    if status.success() {
        Ok(line(out))
    } else {
        let why = line(err);
        Err(if why.is_empty() { format!("{} failed ({status}).", filled[0]) } else { why })
    }
}

fn run_http(method: &str, url: &str, headers: &[(String, String)], body: &str, settings: &HashMap<String, String>, given: &Given) -> Result<String, String> {
    // What a key or slider passes is data, so it cannot change where the request goes; a setting may be a whole address.
    let url = fill(url, |n| match n {
        "arg" | "value" | "delta" => given.lookup(settings, n).map(|v| percent_encode(&v)),
        _ => settings.get(n).cloned(),
    });
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("The address is not set. Check the plugin's settings.".into());
    }
    let agent = ureq::AgentBuilder::new().timeout(TIMEOUT).redirects(0).build();
    let mut req = agent.request(method, &url);
    for (k, v) in headers {
        let v = fill(v, |n| given.lookup(settings, n)).replace(['\r', '\n'], " ");
        req = req.set(k, &v);
    }
    let json = matches!(body.trim_start().chars().next(), Some('{' | '['));
    let body = fill(body, |n| given.lookup(settings, n).map(|v| if json { json_escape(&v) } else { v }));
    if json && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
        req = req.set("Content-Type", "application/json");
    }
    let answer = if body.is_empty() { req.call() } else { req.send_string(&body) };
    match answer {
        Ok(_) => Ok(String::new()),
        Err(ureq::Error::Status(code, _)) => Err(format!("The server answered {code}.")),
        Err(e) => Err(format!("Could not reach the server: {}", e.kind())),
    }
}

pub fn execute(plugin: &Plugin, act: &Act, settings: &HashMap<String, String>, given: &Given) -> Result<String, String> {
    match &act.exec {
        Exec::Run(argv) => run_program(&plugin.dir, argv, settings, given),
        Exec::Http { method, url, headers, body } => run_http(method, url, headers, body, settings, given),
    }
}

/// Which list of a plugin an action id is looked up in.
#[derive(Clone, Copy, Debug)]
pub enum From {
    Key,
    Dial,
    Slider,
}

/// Runs the action with this id (`plugin:<plugin>/<action>`), if its plugin is switched on.
pub fn run(id: &str, from: From, given: &Given) -> Result<String, String> {
    let (plugin, act) = id.strip_prefix(PREFIX).and_then(|s| s.split_once('/')).ok_or("Not a plugin action.")?;
    let (found, settings) = read(|r| {
        let p = r.plugins.iter().find(|p| p.id == plugin).cloned();
        (p.filter(|p| r.on.contains(&p.id)), r.settings.get(plugin).cloned().unwrap_or_default())
    });
    let p = found.ok_or_else(|| format!("The {plugin} plugin is off or missing. See Integrations, Plugins."))?;
    let list = match from {
        From::Key => &p.actions,
        From::Dial => &p.dials,
        From::Slider => &p.sliders,
    };
    let a = list.iter().find(|a| a.id == act).ok_or_else(|| format!("{} has no action called {act}.", p.name))?;
    let said = execute(&p, a, &settings, given)?;
    Ok(if said.is_empty() { format!("{}: {}", p.name, a.label) } else { said })
}

/// Dials and sliders move faster than a program can start. While one run is going, later moves are gathered into the
/// next: a slider keeps its newest position, a dial adds its clicks up.
pub fn run_coalesced(id: String, from: From, given: Given, done: impl Fn(Result<String, String>) + Send + 'static) {
    static WAITING: OnceLock<Mutex<HashMap<String, Option<Given>>>> = OnceLock::new();
    let waiting = WAITING.get_or_init(Default::default);
    let key = format!("{id}\u{1}{}", given.arg);
    {
        let mut w = waiting.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(next) = w.get_mut(&key) {
            let delta = next.as_ref().and_then(|g| g.delta).zip(given.delta).map(|(a, b)| a + b).or(given.delta);
            *next = Some(Given { delta, ..given });
            return;
        }
        w.insert(key.clone(), None);
    }
    std::thread::spawn(move || {
        let mut now = given;
        loop {
            done(run(&id, from, &now));
            let mut w = waiting.lock().unwrap_or_else(|e| e.into_inner());
            match w.get_mut(&key).and_then(Option::take) {
                Some(next) => now = next,
                None => {
                    w.remove(&key);
                    return;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_json(json: &str) -> Result<Plugin, String> {
        parse("demo", Path::new("."), json.as_bytes())
    }

    #[test]
    fn the_example_in_the_docs_is_a_working_plugin() {
        let p = parse("hello", Path::new("."), EXAMPLE_JSON.as_bytes()).unwrap();
        assert!(!p.actions.is_empty() && !p.dials.is_empty() && !p.sliders.is_empty());
    }

    #[test]
    fn mistakes_are_named() {
        let err = |j: &str| read_json(j).unwrap_err();
        assert!(err("nonsense").contains("JSON"));
        assert!(err("{}").contains("name"));
        assert!(err(r#"{"name":"x"}"#).contains("actions"));
        assert!(err(r#"{"name":"x","actions":[{"id":"a","label":"A"}]}"#).contains("run"));
        assert!(err(r#"{"name":"x","actions":[{"id":"a","label":"A","run":["{arg}"]}]}"#).contains("placeholder"));
        assert!(err(r#"{"name":"x","actions":[{"id":"a","label":"A","http":{"url":"file:///etc"}}]}"#).contains("http"));
        assert!(err(r#"{"name":"x","settings":[{"id":"arg"}],"actions":[]}"#).contains("reserved"));
        assert!(err(r#"{"name":"x","actions":[{"id":"a","label":"A","run":["x"]},{"id":"a","label":"B","run":["x"]}]}"#).contains("id"));
        assert!(parse("Bad Name", Path::new("."), b"{}").is_err());
    }

    #[test]
    fn only_known_names_are_filled_in_and_only_once() {
        let v = |n: &str| (n == "arg").then(|| "{arg}!".to_string());
        assert_eq!(fill(r#"{"on": true, "name": "{arg}", "x": {other}} {"#, v), r#"{"on": true, "name": "{arg}!", "x": {other}} {"#);
    }

    #[test]
    fn a_request_carries_the_values_without_letting_them_change_it() {
        let (port, server) = crate::testhttp::serve(vec![(200, "")]);
        let p = read_json(r#"{"name":"x","actions":[{"id":"a","label":"A","http":{"method":"post","url":"{base}/set/{arg}","headers":{"X-Key":"{key}"},"body":{"name":"{arg}"}}}]}"#).unwrap();
        let settings: HashMap<String, String> = [("base".to_string(), format!("http://127.0.0.1:{port}")), ("key".to_string(), "secret".to_string())].into();
        let given = Given { arg: "a/b \"c\"".into(), ..Given::default() };
        execute(&p, &p.actions[0], &settings, &given).unwrap();
        let seen = server.join().unwrap();
        assert_eq!(seen[0].method, "POST");
        assert_eq!(seen[0].path, "/set/a%2Fb%20%22c%22");
        assert_eq!(serde_json::from_str::<Value>(&seen[0].body).unwrap()["name"], "a/b \"c\"");
        assert!(seen[0].headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("x-key") && v == "secret"));
    }

    #[test]
    fn a_program_gets_its_arguments_as_they_are_and_reports_back() {
        let echo: &[&str] = if cfg!(windows) { &["cmd", "/C", "echo", "{arg}"] } else { &["echo", "{arg}"] };
        let argv: Vec<String> = echo.iter().map(|s| s.to_string()).collect();
        let said = run_program(Path::new("."), &argv, &HashMap::new(), &Given { arg: "hello".into(), ..Given::default() }).unwrap();
        assert_eq!(said, "hello");
        assert!(run_program(Path::new("."), &["opendesk-no-such-program".into()], &HashMap::new(), &Given::default()).is_err());
    }

    #[test]
    fn a_plugin_is_copied_in_once() {
        let base = std::env::temp_dir().join(format!("opendesk-plugin-{}", std::process::id()));
        let (from, root) = (base.join("src").join("Demo"), base.join("plugins"));
        std::fs::create_dir_all(from.join("lib")).unwrap();
        std::fs::write(from.join("plugin.json"), EXAMPLE_JSON).unwrap();
        std::fs::write(from.join("lib").join("x.txt"), "x").unwrap();
        install(&root, &from).unwrap();
        assert!(root.join("demo").join("lib").join("x.txt").is_file());
        assert!(install(&root, &from).unwrap_err().contains("already"));
        assert_eq!(load(&root).iter().filter(|r| r.is_ok()).count(), 1);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
