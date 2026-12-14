//! Media Display: a deck with a screen shows information about the computer. The app draws, the device
//! only reports input. Two encoders (0 = page, 1 = option) and two keys (0 = back, 1 = forward) navigate.

use crate::discord;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Most pages a screen can have, rows on a page, and characters in a page's name (the device shows 12).
pub const MAX_PAGES: usize = 8;
pub const MAX_ROWS: usize = 8;
pub const MAX_NAME: usize = 12;

/// One line of a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Widget {
    Text(String),
    Blank,
    /// A reading of the computer: CPU, memory or GPU load, as a value, a bar or both.
    Monitor { metric: Metric, style: MonStyle },
    Clock,
    ClockUptime,
    ObsStatus,
    /// A line the user can select and run: what it is called, the action kind (see `integrations::KINDS`), and its
    /// argument.
    Action { label: String, kind: String, arg: String },
}

/// What one screen of a Media Display shows when the device has several.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenMode {
    /// The page the controls have navigated to, with the selection marker: the interactive screen.
    Follow,
    /// Always this page (0 based), with no selection.
    Fixed(usize),
}

impl ScreenMode {
    /// The mode a screen has until the user chooses: the first follows the controls, the others each show a page
    /// of their own so the screens do not repeat one another.
    pub fn default_for(screen: usize, pages: usize) -> ScreenMode {
        if screen == 0 || pages == 0 {
            ScreenMode::Follow
        } else {
            ScreenMode::Fixed(screen % pages)
        }
    }

    /// The position to draw for this screen, given where the controls are.
    pub fn nav(self, controls: Nav, pages: usize) -> Nav {
        match self {
            ScreenMode::Follow => controls,
            // No option is chosen on a screen nobody navigates, so no line is marked.
            ScreenMode::Fixed(p) => Nav { page: p % pages.max(1), option: usize::MAX },
        }
    }
}

/// What a System monitor line measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    Cpu,
    Ram,
    Gpu,
}

impl Metric {
    pub const ALL: [Metric; 3] = [Metric::Cpu, Metric::Ram, Metric::Gpu];

    pub fn id(self) -> &'static str {
        match self {
            Metric::Cpu => "cpu",
            Metric::Ram => "ram",
            Metric::Gpu => "gpu",
        }
    }

    /// The short name drawn on the screen.
    pub fn label(self) -> &'static str {
        match self {
            Metric::Cpu => "CPU",
            Metric::Ram => "RAM",
            Metric::Gpu => "GPU",
        }
    }

    pub fn from_id(s: &str) -> Option<Metric> {
        Metric::ALL.into_iter().find(|m| m.id() == s)
    }

    pub fn index(self) -> usize {
        Metric::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }
}

/// How a System monitor line is drawn: the percentage, a bar, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonStyle {
    Value,
    Bar,
    Both,
}

impl MonStyle {
    pub const ALL: [MonStyle; 3] = [MonStyle::Value, MonStyle::Bar, MonStyle::Both];

    pub fn id(self) -> &'static str {
        match self {
            MonStyle::Value => "value",
            MonStyle::Bar => "bar",
            MonStyle::Both => "both",
        }
    }

    pub fn from_id(s: &str) -> Option<MonStyle> {
        MonStyle::ALL.into_iter().find(|m| m.id() == s)
    }

    pub fn index(self) -> usize {
        MonStyle::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }
}

/// A page the user can flip to: its name and its lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageDef {
    pub name: String,
    pub rows: Vec<Widget>,
}

impl PageDef {
    pub fn actions(&self) -> Vec<&Widget> {
        self.rows.iter().filter(|w| matches!(w, Widget::Action { .. })).collect()
    }
}

fn action(label: &str, kind: &str) -> Widget {
    Widget::Action { label: label.into(), kind: kind.into(), arg: String::new() }
}

fn mon(metric: Metric) -> Widget {
    Widget::Monitor { metric, style: MonStyle::Both }
}

/// The pages a Media Display has until the user changes them.
pub fn default_pages() -> Vec<PageDef> {
    vec![
        PageDef { name: "System".into(), rows: vec![mon(Metric::Cpu), mon(Metric::Ram), mon(Metric::Gpu), Widget::ClockUptime] },
        PageDef { name: "Discord".into(), rows: vec![action("Mic", "discord.mute"), action("Sound", "discord.deafen")] },
        PageDef {
            name: "OBS".into(),
            rows: vec![Widget::ObsStatus, action("Record", "obs.record"), action("Stream", "obs.stream"), action("Save replay", "obs.replay")],
        },
    ]
}

/// The kinds of line that are not actions, as (id stored in the settings file, name shown in the editor).
pub const FIXED_ROWS: [(&str, &str); 6] = [
    ("text", "Text"),
    ("blank", "Blank line"),
    ("monitor", "System monitor"),
    ("clock", "Clock"),
    ("clockup", "Clock and uptime"),
    ("obs", "OBS status"),
];

/// Every kind of line the editor offers, in order: the fixed ones, then each action.
pub fn row_type_names() -> Vec<String> {
    let mut v: Vec<String> = FIXED_ROWS.iter().map(|(_, n)| n.to_string()).collect();
    v.extend(action_kinds().iter().map(|k| action_name(k)));
    v
}

/// Actions a line can run: everything except the choices that only move around on a screen.
fn action_kinds() -> Vec<&'static crate::integrations::Kind> {
    crate::integrations::KINDS.iter().filter(|k| k.group != "screen").collect()
}

fn action_name(k: &crate::integrations::Kind) -> String {
    let cat = crate::integrations::CATEGORIES.iter().find(|c| c.ty == 4 && c.group == k.group).map_or("", |c| c.label);
    format!("{cat}: {}", k.label)
}

impl Widget {
    /// Index into `row_type_names()`.
    pub fn type_index(&self) -> usize {
        let fixed = |id: &str| FIXED_ROWS.iter().position(|(i, _)| *i == id).unwrap_or(0);
        match self {
            Widget::Text(_) => fixed("text"),
            Widget::Blank => fixed("blank"),
            Widget::Monitor { .. } => fixed("monitor"),
            Widget::Clock => fixed("clock"),
            Widget::ClockUptime => fixed("clockup"),
            Widget::ObsStatus => fixed("obs"),
            Widget::Action { kind, .. } => FIXED_ROWS.len() + action_kinds().iter().position(|k| k.id == kind).unwrap_or(0),
        }
    }

    /// A line of the kind at `index` in `row_type_names()`, keeping the text, label or argument it had where that makes sense.
    pub fn of_type(index: usize, old: &Widget) -> Widget {
        let (old_text, old_arg) = match old {
            Widget::Text(t) => (t.clone(), String::new()),
            Widget::Action { label, arg, .. } => (label.clone(), arg.clone()),
            _ => (String::new(), String::new()),
        };
        if index < FIXED_ROWS.len() {
            return match FIXED_ROWS[index].0 {
                "text" => Widget::Text(old_text),
                "blank" => Widget::Blank,
                "monitor" => if matches!(old, Widget::Monitor { .. }) { old.clone() } else { mon(Metric::Cpu) },
                "clock" => Widget::Clock,
                "clockup" => Widget::ClockUptime,
                _ => Widget::ObsStatus,
            };
        }
        let kinds = action_kinds();
        let k = kinds.get(index - FIXED_ROWS.len()).copied().unwrap_or(kinds[0]);
        Widget::Action { label: if old_text.is_empty() { k.short.to_string() } else { old_text }, kind: k.id.to_string(), arg: old_arg }
    }

    /// The text box of the editor: the words of a Text line or the label of an action. None for the others.
    pub fn text(&self) -> Option<&str> {
        match self {
            Widget::Text(t) => Some(t),
            Widget::Action { label, .. } => Some(label),
            _ => None,
        }
    }

    pub fn set_text(&mut self, s: &str) {
        let s: String = s.chars().filter(|c| (' '..='~').contains(c)).take(32).collect();
        match self {
            Widget::Text(t) => *t = s,
            Widget::Action { label, .. } => *label = s,
            _ => {}
        }
    }

    /// The argument box (what a Scene line switches to, for example) when the action takes one.
    pub fn arg_hint(&self) -> &'static str {
        match self {
            Widget::Action { kind, .. } => crate::integrations::KINDS.iter().find(|k| k.id == *kind).map_or("", |k| k.hint),
            _ => "",
        }
    }
}

/// The settings file form of a line: (type id, action kind, argument, text or label).
pub fn widget_to_fields(w: &Widget) -> (&'static str, String, String, String) {
    let fixed = |id: &'static str| (id, String::new(), String::new(), String::new());
    match w {
        Widget::Text(t) => ("text", String::new(), String::new(), t.clone()),
        Widget::Blank => fixed("blank"),
        Widget::Monitor { metric, style } => ("monitor", metric.id().to_string(), style.id().to_string(), String::new()),
        Widget::Clock => fixed("clock"),
        Widget::ClockUptime => fixed("clockup"),
        Widget::ObsStatus => fixed("obs"),
        Widget::Action { label, kind, arg } => ("action", kind.clone(), arg.clone(), label.clone()),
    }
}

pub fn widget_from_fields(ty: &str, kind: &str, arg: &str, text: &str) -> Option<Widget> {
    Some(match ty {
        "text" => Widget::Text(text.to_string()),
        "blank" => Widget::Blank,
        "monitor" => Widget::Monitor { metric: Metric::from_id(kind)?, style: MonStyle::from_id(arg).unwrap_or(MonStyle::Both) },
        // Settings written before the System monitor line existed.
        "cpu" => Widget::Monitor { metric: Metric::Cpu, style: MonStyle::Value },
        "cpubar" => Widget::Monitor { metric: Metric::Cpu, style: MonStyle::Bar },
        "ram" => Widget::Monitor { metric: Metric::Ram, style: MonStyle::Value },
        "rambar" => Widget::Monitor { metric: Metric::Ram, style: MonStyle::Bar },
        "clock" => Widget::Clock,
        "clockup" => Widget::ClockUptime,
        "obs" => Widget::ObsStatus,
        "action" if crate::integrations::KINDS.iter().any(|k| k.id == kind) => {
            Widget::Action { label: text.to_string(), kind: kind.to_string(), arg: arg.to_string() }
        }
        _ => return None,
    })
}

/// Something the display runs when the user presses forward on a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activate {
    pub kind: String,
    pub arg: String,
}

#[derive(Clone, Debug, Default)]
pub struct Metrics {
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub uptime_secs: u64,
    /// GPU load in percent; None when this computer offers no way to read it.
    pub gpu: Option<f32>,
}

impl Metrics {
    pub fn mem_percent(&self) -> u8 {
        if self.mem_total == 0 {
            0
        } else {
            ((self.mem_used as f64 / self.mem_total as f64) * 100.0).round().clamp(0.0, 100.0) as u8
        }
    }
}

/// Samples the computer once a second on its own thread.
pub fn spawn_metrics() -> Arc<Mutex<Metrics>> {
    let shared = Arc::new(Mutex::new(Metrics::default()));
    let out = shared.clone();
    std::thread::spawn(move || {
        let mut sys = sysinfo::System::new();
        loop {
            sys.refresh_cpu_usage();
            sys.refresh_memory();
            if let Ok(mut m) = out.lock() {
                m.cpu = sys.global_cpu_usage();
                m.mem_used = sys.used_memory();
                m.mem_total = sys.total_memory();
                m.uptime_secs = sysinfo::System::uptime();
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    // The GPU is read on its own thread: asking for it can take a second, and not every computer can answer.
    let out = shared.clone();
    std::thread::spawn(move || {
        let mut sampler = crate::gpu::Sampler::new();
        loop {
            let g = sampler.sample();
            if let Ok(mut m) = out.lock() {
                m.gpu = g;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    shared
}

pub struct Info<'a> {
    pub metrics: &'a Metrics,
    pub discord: &'a discord::State,
    pub obs_connected: bool,
    pub recording: crate::obs::Recording,
    /// Alternates, for anything that flashes.
    pub blink: bool,
    /// Local time as `HH:MM`.
    pub clock: String,
}

/// Something that moves around on a screen: from an encoder turn, a key, or an encoder push.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenCmd {
    /// Next (positive) or previous (negative) page.
    Page(i32),
    /// Next or previous option on the page.
    Option(i32),
    Back,
    Forward,
}

/// The screen command a key or encoder push runs when its action is a "Screen: ..." PC action.
pub fn screen_cmd_for_kind(kind: &str) -> Option<ScreenCmd> {
    match kind {
        "screen.back" => Some(ScreenCmd::Back),
        "screen.forward" => Some(ScreenCmd::Forward),
        "screen.page.next" => Some(ScreenCmd::Page(1)),
        "screen.page.prev" => Some(ScreenCmd::Page(-1)),
        "screen.option.next" => Some(ScreenCmd::Option(1)),
        "screen.option.prev" => Some(ScreenCmd::Option(-1)),
        _ => None,
    }
}

/// The screen command an encoder turn runs when the encoder is mapped to "Screen: choose page / option".
/// `clicks` is the signed number of detents.
pub fn encoder_screen_cmd(kind: &str, clicks: i32) -> Option<ScreenCmd> {
    match kind {
        "screen.page" => Some(ScreenCmd::Page(clicks.signum())),
        "screen.option" => Some(ScreenCmd::Option(clicks.signum())),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nav {
    pub page: usize,
    pub option: usize,
}

impl Nav {
    /// Lines on the page that can be selected.
    pub fn option_count(pages: &[PageDef], page: usize) -> usize {
        pages.get(page).map_or(0, |p| p.actions().len())
    }

    /// Pulls the position back inside the pages, which may have been edited since.
    pub fn fix(&mut self, pages: &[PageDef]) {
        if pages.is_empty() {
            *self = Nav::default();
            return;
        }
        self.page %= pages.len();
        let n = Nav::option_count(pages, self.page);
        if self.option >= n.max(1) {
            self.option = 0;
        }
    }

    pub fn turn_page(&mut self, delta: i32, pages: &[PageDef]) {
        let n = pages.len().max(1) as i32;
        self.page = (self.page as i32 + delta.signum()).rem_euclid(n) as usize;
        self.option = 0;
    }

    pub fn turn_option(&mut self, delta: i32, pages: &[PageDef]) {
        let n = Nav::option_count(pages, self.page) as i32;
        if n > 0 {
            self.option = (self.option as i32 + delta.signum()).rem_euclid(n) as usize;
        }
    }

    /// Forward: do the selected line, if the page has one.
    pub fn forward(&self, pages: &[PageDef]) -> Option<Activate> {
        match pages.get(self.page)?.actions().get(self.option)? {
            Widget::Action { kind, arg, .. } => Some(Activate { kind: kind.clone(), arg: arg.clone() }),
            _ => None,
        }
    }

    /// Back: leave the selection (first option).
    pub fn back(&mut self) {
        self.option = 0;
    }

    /// Runs a screen command. Returns what to do when it was "forward" on a line that does something.
    /// The second value says whether the page changed (the screen must be redrawn from scratch).
    pub fn apply(&mut self, c: ScreenCmd, pages: &[PageDef]) -> (Option<Activate>, bool) {
        let before = self.page;
        let mut act = None;
        match c {
            ScreenCmd::Page(d) => self.turn_page(d, pages),
            ScreenCmd::Option(d) => self.turn_option(d, pages),
            ScreenCmd::Back => self.back(),
            ScreenCmd::Forward => act = self.forward(pages),
        }
        (act, self.page != before)
    }
}

/// One row of the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Text(String),
    /// A bar filled to a percentage across the row.
    Bar(u8),
}

/// What to send to the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Clear,
    Text(usize, usize, String),
    Bar(usize, usize, usize, u8),
}

fn fit(s: &str, cols: usize) -> String {
    let t: String = s.chars().filter(|c| (' '..='~').contains(c)).take(cols).collect();
    format!("{t:<cols$}")
}

fn two(left: &str, right: &str, cols: usize) -> String {
    let l: String = left.chars().take(cols.saturating_sub(right.len() + 1)).collect();
    let pad = cols.saturating_sub(l.len() + right.len());
    format!("{l}{}{right}", " ".repeat(pad))
}

fn uptime(secs: u64) -> String {
    let (d, h, m) = (secs / 86_400, secs / 3600 % 24, secs / 60 % 60);
    if d > 0 {
        format!("{d}d{h:02}h")
    } else {
        format!("{h}h{m:02}m")
    }
}

/// True when the screen's own controls take the encoders of its deck: the page being shown has lines to select and is
/// not the first page, which is Home. On Home and on pages with nothing to select (System, say) the encoders keep
/// their own mappings, such as volume.
pub fn screen_takes_encoders(pages: &[PageDef], page: usize) -> bool {
    if pages.is_empty() {
        return false;
    }
    let page = page % pages.len();
    page != 0 && !pages[page].actions().is_empty()
}

/// What a line that runs something says on its right: the live state for Discord, "offline" when the program it
/// talks to is not connected.
fn action_status(kind: &str, info: &Info) -> String {
    match kind {
        "discord.mute" if info.discord.connected => if info.discord.mute { "MUTED" } else { "live" }.into(),
        "discord.deafen" if info.discord.connected => if info.discord.deaf { "OFF" } else { "on" }.into(),
        k if k.starts_with("discord.") => "offline".into(),
        k if k.starts_with("obs.") && !info.obs_connected => "offline".into(),
        _ => String::new(),
    }
}

/// Draws the current page into `rows` rows of `cols` characters.
pub fn render(nav: &Nav, pages: &[PageDef], info: &Info, cols: usize, rows: usize) -> Vec<Row> {
    let blank = || Row::Text(" ".repeat(cols));
    let mut out: Vec<Row> = Vec::new();
    let Some(page) = pages.get(nav.page % pages.len().max(1)) else {
        out.resize(rows, blank());
        return out;
    };
    let header = two(&page.name.to_uppercase(), &format!("{}/{}", nav.page % pages.len() + 1, pages.len()), cols);
    out.push(Row::Text(fit(&header, cols)));
    let cpu = info.metrics.cpu.round().clamp(0.0, 100.0) as u8;
    let mem = info.metrics.mem_percent();
    let tall = rows >= 6;
    let mut option = 0usize;
    // Where each selectable line landed, for a screen too short to show them all.
    let mut at: Vec<usize> = Vec::new();
    for w in &page.rows {
        match w {
            Widget::Text(t) => out.push(Row::Text(fit(t, cols))),
            Widget::Blank => out.push(blank()),
            Widget::Monitor { metric, style } => {
                let value: Option<u8> = match metric {
                    Metric::Cpu => Some(cpu),
                    Metric::Ram => Some(mem),
                    Metric::Gpu => info.metrics.gpu.map(|g| g.round().clamp(0.0, 100.0) as u8),
                };
                // A bar needs room (and a reading); without either the value is shown so the line is never empty.
                let bar = value.filter(|_| tall && *style != MonStyle::Value);
                if *style != MonStyle::Bar || bar.is_none() {
                    let text = value.map_or("n/a".to_string(), |v| format!("{v}%"));
                    out.push(Row::Text(fit(&two(metric.label(), &text, cols), cols)));
                }
                if let Some(v) = bar {
                    out.push(Row::Bar(v));
                }
            }
            Widget::Clock => out.push(Row::Text(fit(&info.clock, cols))),
            Widget::ClockUptime => out.push(Row::Text(fit(&two(&info.clock, &format!("up {}", uptime(info.metrics.uptime_secs)), cols), cols))),
            Widget::ObsStatus => out.push(Row::Text(fit(&two("OBS", if info.obs_connected { "connected" } else { "offline" }, cols), cols))),
            Widget::Action { label, kind, .. } => {
                let mark = if nav.option == option { ">" } else { " " };
                at.push(out.len());
                // A flashing dot beside the line that records; two bars while paused.
                let dot = match (kind.as_str(), info.obs_connected, info.recording) {
                    ("obs.record", true, crate::obs::Recording::On) => if info.blink { " *" } else { "  " },
                    ("obs.record", true, crate::obs::Recording::Paused) => " ||",
                    _ => "",
                };
                out.push(Row::Text(fit(&two(&format!("{mark} {label}{dot}"), &action_status(kind, info), cols), cols)));
                option += 1;
            }
        }
    }
    // A two row LCD shows the header and one line only: the selected one, or the first.
    if rows <= 2 && out.len() > 2 {
        let pick = at.get(nav.option).copied().unwrap_or(1).min(out.len() - 1);
        out = vec![out[0].clone(), out[pick].clone()];
    }
    out.truncate(rows);
    while out.len() < rows {
        out.push(blank());
    }
    out
}

/// What the screen shows for a moment after an encoder changed a value: its name, the percentage and a bar.
/// A short screen has no room for a bar, so the name and the percentage share the first row.
pub fn value_rows(label: &str, percent: u8, cols: usize, rows: usize) -> Vec<Row> {
    let p = percent.min(100);
    let mut out: Vec<Row> = Vec::new();
    if rows >= 6 {
        out.push(Row::Text(fit(label, cols)));
        out.push(Row::Text(fit(&format!("{p}%"), cols)));
        out.push(Row::Bar(p));
    } else {
        out.push(Row::Text(fit(&two(label, &format!("{p}%"), cols), cols)));
    }
    out.truncate(rows);
    while out.len() < rows {
        out.push(Row::Text(" ".repeat(cols)));
    }
    out
}

/// The operations that turn what is on screen (`prev`) into `next`. Empty when nothing changed.
pub fn diff(prev: &[Row], next: &[Row], cols: usize, page_changed: bool) -> Vec<Op> {
    let mut ops = Vec::new();
    if page_changed || prev.len() != next.len() {
        ops.push(Op::Clear);
    }
    for (i, row) in next.iter().enumerate() {
        let same = !page_changed && prev.len() == next.len() && prev[i] == *row;
        if same {
            continue;
        }
        match row {
            Row::Text(t) => ops.push(Op::Text(i, 0, t.clone())),
            Row::Bar(p) => {
                // Clear whatever text was there before drawing the bar.
                if matches!(prev.get(i), Some(Row::Text(_))) && !page_changed {
                    ops.push(Op::Text(i, 0, " ".repeat(cols)));
                }
                ops.push(Op::Bar(i, 0, cols, *p));
            }
        }
    }
    if ops == [Op::Clear] && prev == next {
        return Vec::new();
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info<'a>(m: &'a Metrics, d: &'a discord::State) -> Info<'a> {
        Info { metrics: m, discord: d, obs_connected: true, recording: Default::default(), blink: false, clock: "14:05".into() }
    }

    fn metrics() -> Metrics {
        Metrics { cpu: 45.4, mem_used: 6, mem_total: 16, uptime_secs: 3 * 3600 + 12 * 60, gpu: None }
    }

    fn texts(rows: &[Row]) -> Vec<String> {
        rows.iter().map(|r| if let Row::Text(t) = r { t.clone() } else { "<bar>".into() }).collect()
    }

    fn pages() -> Vec<PageDef> {
        default_pages()
    }

    #[test]
    fn recording_flashes_a_dot_beside_record() {
        let (m, d) = (metrics(), discord::State::default());
        let p = pages();
        let obs = p.iter().position(|x| x.name == "OBS").unwrap();
        let nav = Nav { page: obs, option: 0 };
        let line = |recording, blink| {
            let i = Info { recording, blink, ..info(&m, &d) };
            texts(&render(&nav, &p, &i, 16, 8)).into_iter().find(|t| t.contains("Record")).unwrap().trim_end().to_string()
        };
        use crate::obs::Recording::{Off, On, Paused};
        assert_eq!(line(On, true), "> Record *");
        assert_eq!(line(On, false), "> Record");
        assert_eq!(line(Paused, false), "> Record ||");
        assert_eq!(line(Off, true), "> Record");
    }

    #[test]
    fn system_page_on_a_tall_screen() {
        let m = metrics();
        let d = discord::State::default();
        let r = render(&Nav::default(), &pages(), &info(&m, &d), 16, 8);
        assert_eq!(r.len(), 8);
        let t = texts(&r);
        assert_eq!(t[0], "SYSTEM       1/3");
        assert_eq!(t[1], "CPU          45%");
        assert_eq!(r[2], Row::Bar(45));
        assert_eq!(t[3], "RAM          38%");
        assert_eq!(r[4], Row::Bar(38));
        // No GPU reading on this computer: the line says so instead of vanishing.
        assert_eq!(t[5], "GPU          n/a");
        assert_eq!(t[6], "14:05   up 3h12m");
        assert!(t.iter().all(|x| x == "<bar>" || x.len() == 16));
        // With a reading it gets a bar like the others.
        let g = Metrics { gpu: Some(61.6), ..metrics() };
        let r = render(&Nav::default(), &pages(), &info(&g, &d), 16, 8);
        assert_eq!(texts(&r)[5], "GPU          62%");
        assert_eq!(r[6], Row::Bar(62));
        assert_eq!(texts(&r)[7], "14:05   up 3h12m");
    }

    #[test]
    fn a_system_monitor_line_adapts_to_its_style_and_the_screen() {
        let d = discord::State::default();
        let g = Metrics { gpu: Some(40.0), ..metrics() };
        let line = |metric, style| PageDef { name: "M".into(), rows: vec![Widget::Monitor { metric, style }] };
        let draw = |p: &PageDef, rows| texts(&render(&Nav::default(), std::slice::from_ref(p), &info(&g, &d), 16, rows));
        // Value only: one text row, no bar even on a tall screen.
        assert_eq!(draw(&line(Metric::Gpu, MonStyle::Value), 8)[1], "GPU          40%");
        assert_eq!(draw(&line(Metric::Gpu, MonStyle::Value), 8)[2], " ".repeat(16));
        // Bar only: the bar replaces the value on a tall screen...
        let bar = render(&Nav::default(), &[line(Metric::Ram, MonStyle::Bar)], &info(&g, &d), 16, 8);
        assert_eq!(bar[1], Row::Bar(38));
        // ...and a short screen, which cannot draw one, shows the value instead.
        assert_eq!(draw(&line(Metric::Ram, MonStyle::Bar), 4)[1], "RAM          38%");
        // A bar of something that cannot be read falls back to its text.
        let none = Metrics { gpu: None, ..metrics() };
        let r = texts(&render(&Nav::default(), &[line(Metric::Gpu, MonStyle::Bar)], &info(&none, &d), 16, 8));
        assert_eq!(r[1], "GPU          n/a");
    }

    #[test]
    fn older_settings_become_monitor_lines() {
        assert_eq!(widget_from_fields("cpu", "", "", ""), Some(Widget::Monitor { metric: Metric::Cpu, style: MonStyle::Value }));
        assert_eq!(widget_from_fields("rambar", "", "", ""), Some(Widget::Monitor { metric: Metric::Ram, style: MonStyle::Bar }));
        let w = Widget::Monitor { metric: Metric::Gpu, style: MonStyle::Both };
        let (ty, kind, arg, text) = widget_to_fields(&w);
        assert_eq!(widget_from_fields(ty, &kind, &arg, &text), Some(w));
        assert_eq!(widget_from_fields("monitor", "disk", "bar", ""), None);
        // Picking System monitor in the editor keeps an existing monitor and makes a new one start on the CPU.
        let i = FIXED_ROWS.iter().position(|(id, _)| *id == "monitor").unwrap();
        let keep = Widget::Monitor { metric: Metric::Gpu, style: MonStyle::Bar };
        assert_eq!(Widget::of_type(i, &keep), keep);
        assert_eq!(Widget::of_type(i, &Widget::Blank), Widget::Monitor { metric: Metric::Cpu, style: MonStyle::Both });
    }

    #[test]
    fn small_lcd_shows_header_and_one_line() {
        let m = metrics();
        let d = discord::State::default();
        let r = render(&Nav::default(), &pages(), &info(&m, &d), 16, 2);
        assert_eq!(r.len(), 2);
        assert!(texts(&r)[0].starts_with("SYSTEM"));
        assert!(texts(&r)[1].starts_with("CPU"));
        let nav = Nav { page: 1, option: 1 };
        let d = discord::State { connected: true, mute: true, deaf: false, status: String::new(), ..Default::default() };
        let r = render(&nav, &pages(), &info(&m, &d), 16, 2);
        assert!(texts(&r)[1].contains("Sound"), "{:?}", texts(&r));
    }

    #[test]
    fn discord_page_marks_the_selected_option() {
        let m = metrics();
        let d = discord::State { connected: true, mute: true, deaf: false, status: String::new(), ..Default::default() };
        let r = texts(&render(&Nav { page: 1, option: 0 }, &pages(), &info(&m, &d), 16, 8));
        assert_eq!(r[1], "> Mic      MUTED");
        assert_eq!(r[2], "  Sound       on");
        let off = discord::State::default();
        assert_eq!(texts(&render(&Nav { page: 1, option: 0 }, &pages(), &info(&m, &off), 16, 8))[1], "> Mic    offline");
    }

    #[test]
    fn navigation_wraps_and_activates() {
        let p = pages();
        let act = |kind: &str| Some(Activate { kind: kind.into(), arg: String::new() });
        let mut n = Nav::default();
        n.turn_page(-1, &p);
        assert_eq!(n.page, 2);
        n.turn_page(1, &p);
        assert_eq!(n.page, 0);
        assert_eq!(n.forward(&p), None);
        n.turn_page(1, &p);
        n.turn_option(1, &p);
        assert_eq!(n.forward(&p), act("discord.deafen"));
        n.turn_option(1, &p);
        assert_eq!(n.option, 0);
        n.turn_page(1, &p);
        n.turn_option(-1, &p);
        assert_eq!(n.forward(&p), act("obs.replay"));
        n.back();
        assert_eq!(n.forward(&p), act("obs.record"));
    }

    #[test]
    fn screen_commands_drive_the_navigation() {
        let p = pages();
        let deafen = Some(Activate { kind: "discord.deafen".into(), arg: String::new() });
        let mut n = Nav::default();
        assert_eq!(n.apply(ScreenCmd::Page(1), &p), (None, true));
        assert_eq!(n.page, 1);
        assert_eq!(n.apply(ScreenCmd::Option(1), &p), (None, false));
        assert_eq!(n.option, 1);
        assert_eq!(n.apply(ScreenCmd::Forward, &p), (deafen, false));
        assert_eq!(n.apply(ScreenCmd::Back, &p), (None, false));
        assert_eq!(n.option, 0);
        assert_eq!(n.apply(ScreenCmd::Page(-1), &p), (None, true));
        assert_eq!(n.page, 0);
        // Page 0 has no options: choosing one does nothing.
        assert_eq!(n.apply(ScreenCmd::Option(1), &p), (None, false));
        assert_eq!(n.option, 0);
    }

    #[test]
    fn edited_pages_are_drawn_and_navigated() {
        let m = metrics();
        let d = discord::State::default();
        let custom = vec![
            PageDef { name: "Lights".into(), rows: vec![Widget::Text("Studio".into()), action("Desk", "hue.toggle"), Widget::Blank, action("Key", "keylight.toggle")] },
            PageDef { name: "Empty".into(), rows: vec![] },
        ];
        let mut nav = Nav::default();
        let t = texts(&render(&nav, &custom, &info(&m, &d), 16, 8));
        assert_eq!(t[0], "LIGHTS       1/2");
        assert_eq!(t[1], "Studio          ");
        assert_eq!(t[2], "> Desk          ");
        assert_eq!(t[3], " ".repeat(16));
        assert_eq!(t[4], "  Key           ");
        nav.turn_option(1, &custom);
        assert_eq!(nav.forward(&custom), Some(Activate { kind: "keylight.toggle".into(), arg: String::new() }));
        // A page with nothing on it still shows its header.
        nav.turn_page(1, &custom);
        let e = texts(&render(&nav, &custom, &info(&m, &d), 16, 4));
        assert_eq!(e[0], "EMPTY        2/2");
        assert_eq!(nav.forward(&custom), None);
    }

    #[test]
    fn every_screen_has_a_mode_and_a_fixed_one_marks_nothing() {
        assert_eq!(ScreenMode::default_for(0, 3), ScreenMode::Follow);
        assert_eq!(ScreenMode::default_for(1, 3), ScreenMode::Fixed(1));
        assert_eq!(ScreenMode::default_for(3, 3), ScreenMode::Fixed(0), "wraps around the pages");
        assert_eq!(ScreenMode::default_for(1, 0), ScreenMode::Follow);
        let controls = Nav { page: 2, option: 1 };
        assert_eq!(ScreenMode::Follow.nav(controls, 3), controls);
        let fixed = ScreenMode::Fixed(1).nav(controls, 3);
        assert_eq!(fixed.page, 1);
        // The Discord page on a fixed screen shows its lines without the > marker.
        let m = metrics();
        let d = discord::State { connected: true, ..Default::default() };
        let t = texts(&render(&fixed, &pages(), &info(&m, &d), 16, 8));
        assert_eq!(t[1], "  Mic       live");
        assert_eq!(t[2], "  Sound       on");
        assert_eq!(ScreenMode::Fixed(7).nav(controls, 3).page, 1);
    }

    #[test]
    fn only_interactive_pages_other_than_home_take_the_encoders() {
        let p = default_pages(); // System (home, nothing to select), Discord, OBS
        assert!(!screen_takes_encoders(&p, 0));
        assert!(screen_takes_encoders(&p, 1));
        assert!(screen_takes_encoders(&p, 2));
        assert!(screen_takes_encoders(&p, 4), "wraps like the page does");
        // Home keeps the knobs even when it has lines to select; a page with nothing to select keeps them too.
        let mine = vec![
            PageDef { name: "Home".into(), rows: vec![action("Mic", "discord.mute")] },
            PageDef { name: "Clock".into(), rows: vec![Widget::Clock] },
            PageDef { name: "Lights".into(), rows: vec![action("Desk", "hue.toggle")] },
        ];
        assert!(!screen_takes_encoders(&mine, 0));
        assert!(!screen_takes_encoders(&mine, 1));
        assert!(screen_takes_encoders(&mine, 2));
        assert!(!screen_takes_encoders(&[], 0));
    }

    #[test]
    fn a_position_left_over_from_before_an_edit_is_pulled_back() {
        let custom = vec![PageDef { name: "One".into(), rows: vec![action("A", "obs.record")] }];
        let mut nav = Nav { page: 5, option: 3 };
        nav.fix(&custom);
        assert_eq!(nav, Nav { page: 0, option: 0 });
        nav.fix(&[]);
        assert_eq!(nav, Nav::default());
        // No pages at all still draws something sensible.
        let m = metrics();
        let d = discord::State::default();
        assert_eq!(render(&nav, &[], &info(&m, &d), 16, 4).len(), 4);
    }

    #[test]
    fn line_kinds_round_trip_through_the_editor_and_the_settings_file() {
        let names = row_type_names();
        assert!(names.len() > FIXED_ROWS.len() + 10);
        assert!(names.iter().any(|n| n == "OBS Studio: Start / stop recording"), "{names:?}");
        assert!(!names.iter().any(|n| n.starts_with("Deck screen")), "moving around is not a line");
        for page in default_pages() {
            for w in &page.rows {
                let i = w.type_index();
                assert_eq!(&Widget::of_type(i, w).type_index(), &i);
                let (ty, kind, arg, text) = widget_to_fields(w);
                assert_eq!(widget_from_fields(ty, &kind, &arg, &text).as_ref(), Some(w));
            }
        }
        // Changing the kind keeps the words, and a new action takes its own short name.
        let t = Widget::Text("hello".into());
        let i = FIXED_ROWS.len() + action_kinds().iter().position(|k| k.id == "obs.scene").unwrap();
        assert_eq!(Widget::of_type(i, &t), Widget::Action { label: "hello".into(), kind: "obs.scene".into(), arg: String::new() });
        assert_eq!(Widget::of_type(i, &Widget::Blank), Widget::Action { label: "Scene".into(), kind: "obs.scene".into(), arg: String::new() });
        assert_eq!(widget_from_fields("action", "nope", "", ""), None);
        assert_eq!(widget_from_fields("what", "", "", ""), None);
        let mut x = Widget::Text(String::new());
        x.set_text("caf\u{e9} ok");
        assert_eq!(x.text(), Some("caf ok"));
    }

    #[test]
    fn kinds_map_to_commands() {
        assert_eq!(screen_cmd_for_kind("screen.back"), Some(ScreenCmd::Back));
        assert_eq!(screen_cmd_for_kind("screen.forward"), Some(ScreenCmd::Forward));
        assert_eq!(screen_cmd_for_kind("screen.page.prev"), Some(ScreenCmd::Page(-1)));
        assert_eq!(screen_cmd_for_kind("screen.option.next"), Some(ScreenCmd::Option(1)));
        assert_eq!(screen_cmd_for_kind("obs.record"), None);
        assert_eq!(encoder_screen_cmd("screen.page", 3), Some(ScreenCmd::Page(1)));
        assert_eq!(encoder_screen_cmd("screen.option", -2), Some(ScreenCmd::Option(-1)));
        assert_eq!(encoder_screen_cmd("volume.master", 1), None);
    }

    #[test]
    fn a_changed_value_fills_the_screen_whatever_its_size() {
        // OLED, 16 characters by 8 rows: name, percentage and a bar.
        let r = value_rows("Volume", 73, 16, 8);
        assert_eq!(r.len(), 8);
        assert_eq!(r[0], Row::Text("Volume          ".into()));
        assert_eq!(r[1], Row::Text("73%             ".into()));
        assert_eq!(r[2], Row::Bar(73));
        assert_eq!(r[3], Row::Text(" ".repeat(16)));
        // A 16x2 character LCD: name and percentage on one row, nothing that needs a bar.
        let lcd = value_rows("Volume", 5, 16, 2);
        assert_eq!(lcd, vec![Row::Text("Volume        5%".into()), Row::Text(" ".repeat(16))]);
        // 20x4.
        let big = value_rows("OBS Mic/Aux", 100, 20, 4);
        assert_eq!(big[0], Row::Text("OBS Mic/Aux     100%".into()));
        assert_eq!(big.len(), 4);
        // Nonsense stays in range, and a long name is cut to fit.
        assert_eq!(value_rows("x", 250, 16, 8)[2], Row::Bar(100));
        let cut = value_rows("A very long input name", 50, 16, 2);
        assert_eq!(cut[0], Row::Text("A very long  50%".into()));
    }

    #[test]
    fn diff_sends_only_what_changed() {
        let m = metrics();
        let d = discord::State::default();
        let first = render(&Nav::default(), &pages(), &info(&m, &d), 16, 8);
        // Nothing on screen yet: everything is drawn after a clear.
        let all = diff(&[], &first, 16, true);
        assert_eq!(all[0], Op::Clear);
        assert!(all.len() > 4);
        // Same frame again: nothing to send.
        assert!(diff(&first, &first, 16, false).is_empty());
        // CPU changes: only the CPU text row and its bar.
        let m2 = Metrics { cpu: 80.0, ..metrics() };
        let next = render(&Nav::default(), &pages(), &info(&m2, &d), 16, 8);
        let ops = diff(&first, &next, 16, false);
        assert_eq!(ops.len(), 2, "{ops:?}");
        assert!(matches!(ops[0], Op::Text(1, 0, _)));
        assert_eq!(ops[1], Op::Bar(2, 0, 16, 80));
    }

    #[test]
    fn text_is_padded_and_clamped() {
        assert_eq!(fit("abc", 6), "abc   ");
        assert_eq!(fit("abcdefgh", 4), "abcd");
        assert_eq!(fit("é\u{7f}x", 4), "x   ");
        assert_eq!(uptime(90_000), "1d01h");
        assert_eq!(Metrics { mem_used: 1, mem_total: 3, ..Metrics::default() }.mem_percent(), 33);
        assert_eq!(Metrics::default().mem_percent(), 0);
    }
}
