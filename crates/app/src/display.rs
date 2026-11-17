//! Media Display: a deck with a screen shows information about the computer. The app draws, the device
//! only reports input. Two encoders (0 = page, 1 = option) and two keys (0 = back, 1 = forward) navigate.

use crate::discord;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const PAGES: [&str; 3] = ["System", "Discord", "OBS"];

/// Things the display can do when the user presses forward on an option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activate {
    DiscordMute,
    DiscordDeafen,
    ObsRecord,
    ObsStream,
    ObsReplay,
}

impl Activate {
    /// The PC action kind this runs.
    pub fn kind(self) -> &'static str {
        match self {
            Activate::DiscordMute => "discord.mute",
            Activate::DiscordDeafen => "discord.deafen",
            Activate::ObsRecord => "obs.record",
            Activate::ObsStream => "obs.stream",
            Activate::ObsReplay => "obs.replay",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Metrics {
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub uptime_secs: u64,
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
    shared
}

pub struct Info<'a> {
    pub metrics: &'a Metrics,
    pub discord: &'a discord::State,
    pub obs_connected: bool,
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
    pub fn option_count(page: usize) -> usize {
        match page {
            1 => 2,
            2 => 3,
            _ => 0,
        }
    }

    pub fn turn_page(&mut self, delta: i32) {
        let n = PAGES.len() as i32;
        self.page = (self.page as i32 + delta.signum()).rem_euclid(n) as usize;
        self.option = 0;
    }

    pub fn turn_option(&mut self, delta: i32) {
        let n = Nav::option_count(self.page) as i32;
        if n > 0 {
            self.option = (self.option as i32 + delta.signum()).rem_euclid(n) as usize;
        }
    }

    /// Forward: do the selected option, if the page has one.
    pub fn forward(&self) -> Option<Activate> {
        match (self.page, self.option) {
            (1, 0) => Some(Activate::DiscordMute),
            (1, 1) => Some(Activate::DiscordDeafen),
            (2, 0) => Some(Activate::ObsRecord),
            (2, 1) => Some(Activate::ObsStream),
            (2, 2) => Some(Activate::ObsReplay),
            _ => None,
        }
    }

    /// Back: leave the option selection (first option).
    pub fn back(&mut self) {
        self.option = 0;
    }

    /// Runs a screen command. Returns what to do when it was "forward" on an option that does something.
    /// The second value says whether the page changed (the screen must be redrawn from scratch).
    pub fn apply(&mut self, c: ScreenCmd) -> (Option<Activate>, bool) {
        let before = self.page;
        let mut act = None;
        match c {
            ScreenCmd::Page(d) => self.turn_page(d),
            ScreenCmd::Option(d) => self.turn_option(d),
            ScreenCmd::Back => self.back(),
            ScreenCmd::Forward => act = self.forward(),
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

/// Draws the current page into `rows` rows of `cols` characters.
pub fn render(nav: &Nav, info: &Info, cols: usize, rows: usize) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    let header = two(&PAGES[nav.page % PAGES.len()].to_uppercase(), &format!("{}/{}", nav.page + 1, PAGES.len()), cols);
    out.push(Row::Text(fit(&header, cols)));
    let mark = |i: usize| if nav.option == i { ">" } else { " " };
    let cpu = info.metrics.cpu.round().clamp(0.0, 100.0) as u8;
    let mem = info.metrics.mem_percent();

    let tall = rows >= 6;
    match nav.page % PAGES.len() {
        0 => {
            out.push(Row::Text(fit(&two("CPU", &format!("{cpu}%"), cols), cols)));
            if tall {
                out.push(Row::Bar(cpu));
            }
            out.push(Row::Text(fit(&two("RAM", &format!("{mem}%"), cols), cols)));
            if tall {
                out.push(Row::Bar(mem));
            }
            out.push(Row::Text(fit(&two(&info.clock, &format!("up {}", uptime(info.metrics.uptime_secs)), cols), cols)));
        }
        1 => {
            if info.discord.connected {
                out.push(Row::Text(fit(&two(&format!("{} Mic", mark(0)), if info.discord.mute { "MUTED" } else { "live" }, cols), cols)));
                out.push(Row::Text(fit(&two(&format!("{} Sound", mark(1)), if info.discord.deaf { "OFF" } else { "on" }, cols), cols)));
            } else {
                out.push(Row::Text(fit("Discord offline", cols)));
            }
        }
        _ => {
            out.push(Row::Text(fit(&two("OBS", if info.obs_connected { "connected" } else { "offline" }, cols), cols)));
            if info.obs_connected {
                out.push(Row::Text(fit(&format!("{} Record", mark(0)), cols)));
                out.push(Row::Text(fit(&format!("{} Stream", mark(1)), cols)));
                out.push(Row::Text(fit(&format!("{} Save replay", mark(2)), cols)));
            }
        }
    }
    // A two row LCD shows the header and the selected line only.
    if rows <= 2 && out.len() > 2 {
        let pick = if nav.page == 0 { 1 } else { (1 + nav.option).min(out.len() - 1) };
        out = vec![out[0].clone(), out[pick].clone()];
    }
    out.truncate(rows);
    while out.len() < rows {
        out.push(Row::Text(" ".repeat(cols)));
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
        Info { metrics: m, discord: d, obs_connected: true, clock: "14:05".into() }
    }

    fn metrics() -> Metrics {
        Metrics { cpu: 45.4, mem_used: 6, mem_total: 16, uptime_secs: 3 * 3600 + 12 * 60 }
    }

    fn texts(rows: &[Row]) -> Vec<String> {
        rows.iter().map(|r| if let Row::Text(t) = r { t.clone() } else { "<bar>".into() }).collect()
    }

    #[test]
    fn system_page_on_a_tall_screen() {
        let m = metrics();
        let d = discord::State::default();
        let r = render(&Nav::default(), &info(&m, &d), 16, 8);
        assert_eq!(r.len(), 8);
        let t = texts(&r);
        assert_eq!(t[0], "SYSTEM       1/3");
        assert_eq!(t[1], "CPU          45%");
        assert_eq!(r[2], Row::Bar(45));
        assert_eq!(t[3], "RAM          38%");
        assert_eq!(r[4], Row::Bar(38));
        assert_eq!(t[5], "14:05   up 3h12m");
        assert!(t.iter().all(|x| x == "<bar>" || x.len() == 16));
    }

    #[test]
    fn small_lcd_shows_header_and_one_line() {
        let m = metrics();
        let d = discord::State::default();
        let r = render(&Nav::default(), &info(&m, &d), 16, 2);
        assert_eq!(r.len(), 2);
        assert!(texts(&r)[0].starts_with("SYSTEM"));
        assert!(texts(&r)[1].starts_with("CPU"));
        let nav = Nav { page: 1, option: 1 };
        let d = discord::State { connected: true, mute: true, deaf: false, status: String::new(), ..Default::default() };
        let r = render(&nav, &info(&m, &d), 16, 2);
        assert!(texts(&r)[1].contains("Sound"), "{:?}", texts(&r));
    }

    #[test]
    fn discord_page_marks_the_selected_option() {
        let m = metrics();
        let d = discord::State { connected: true, mute: true, deaf: false, status: String::new(), ..Default::default() };
        let r = texts(&render(&Nav { page: 1, option: 0 }, &info(&m, &d), 16, 8));
        assert_eq!(r[1], "> Mic      MUTED");
        assert_eq!(r[2], "  Sound       on");
        let off = discord::State::default();
        assert_eq!(texts(&render(&Nav { page: 1, option: 0 }, &info(&m, &off), 16, 8))[1], "Discord offline ");
    }

    #[test]
    fn navigation_wraps_and_activates() {
        let mut n = Nav::default();
        n.turn_page(-1);
        assert_eq!(n.page, 2);
        n.turn_page(1);
        assert_eq!(n.page, 0);
        assert_eq!(n.forward(), None);
        n.turn_page(1);
        n.turn_option(1);
        assert_eq!(n.forward(), Some(Activate::DiscordDeafen));
        n.turn_option(1);
        assert_eq!(n.option, 0);
        n.turn_page(1);
        n.turn_option(-1);
        assert_eq!(n.forward(), Some(Activate::ObsReplay));
        n.back();
        assert_eq!(n.forward(), Some(Activate::ObsRecord));
        assert_eq!(Activate::ObsRecord.kind(), "obs.record");
    }

    #[test]
    fn screen_commands_drive_the_navigation() {
        let mut n = Nav::default();
        assert_eq!(n.apply(ScreenCmd::Page(1)), (None, true));
        assert_eq!(n.page, 1);
        assert_eq!(n.apply(ScreenCmd::Option(1)), (None, false));
        assert_eq!(n.option, 1);
        assert_eq!(n.apply(ScreenCmd::Forward), (Some(Activate::DiscordDeafen), false));
        assert_eq!(n.apply(ScreenCmd::Back), (None, false));
        assert_eq!(n.option, 0);
        assert_eq!(n.apply(ScreenCmd::Page(-1)), (None, true));
        assert_eq!(n.page, 0);
        // Page 0 has no options: choosing one does nothing.
        assert_eq!(n.apply(ScreenCmd::Option(1)), (None, false));
        assert_eq!(n.option, 0);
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
        let first = render(&Nav::default(), &info(&m, &d), 16, 8);
        // Nothing on screen yet: everything is drawn after a clear.
        let all = diff(&[], &first, 16, true);
        assert_eq!(all[0], Op::Clear);
        assert!(all.len() > 4);
        // Same frame again: nothing to send.
        assert!(diff(&first, &first, 16, false).is_empty());
        // CPU changes: only the CPU text row and its bar.
        let m2 = Metrics { cpu: 80.0, ..metrics() };
        let next = render(&Nav::default(), &info(&m2, &d), 16, 8);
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
