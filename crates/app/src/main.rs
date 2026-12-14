#![windows_subsystem = "windows"]

mod appicon;
mod avatar;
mod backup;
mod board;
mod calib;
mod config;
mod devices;
mod discord;
mod discovery;
mod display;
mod flasher;
mod gpu;
mod icons;
mod integrations;
mod keys;
mod learn;
mod plugins;
mod prefab;
mod update;
mod obs;
mod printsheet;
mod tray;
#[cfg(test)]
mod testhttp;
mod keylight;
mod screenview;
mod homeassistant;
mod hue;
mod system;
mod volume;
mod wizard;

use config::{Config, PcAction};
use devices::{Cmd, Found, Msg as DevMsg};
use integrations::{Job, Report};
use opendesk_device::descriptor::NONE;
use opendesk_device::{Chip, Descriptor as Desc};
use opendesk_device::{
    max_text, Action, Caps, Descriptor, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN, PAGE_GOTO, PAGE_NEXT, PAGE_PREV,
};
use slint::{CloseRequestResponse, ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

slint::include_modules!();

enum Msg {
    Device(DevMsg),
    Report(Report),
    /// The answer to looking for a newer version, and whether the user asked for it just now.
    Update(Result<Option<update::Release>, String>, bool),
    /// The new setup program is here and checked.
    Downloaded(Result<std::path::PathBuf, String>),
    Avatar(std::path::PathBuf),
}

/// A connected deck as the window knows it.
struct Dev {
    id: String,
    port: String,
    caps: Caps,
    desc: Descriptor,
    slots: Vec<Action>,
    pending: HashMap<usize, Action>,
    /// Changes made in the window and not yet written to the deck: slot to the action it will get.
    draft: HashMap<usize, Action>,
    /// What each edited slot looked like before the first edit (label, icon, PC action), so Discard can restore it.
    draft_orig: HashMap<usize, (String, Option<icons::IconSpec>, PcAction)>,
    page: usize,
    down: Vec<bool>,
    sliders: Vec<u16>,
    /// How far each encoder has been turned since it connected, for the input test.
    turned: Vec<i32>,
    /// Media Display state: where the user is, what is on the screen now, and whether it must be redrawn.
    nav: display::Nav,
    /// What each screen shows now.
    shown: Vec<Vec<display::Row>>,
    redraw: bool,
    /// A value to show on the screen for a moment: what it is, the percentage, and until when.
    flash: Option<(String, u8, Instant)>,
    showing_flash: bool,
}

impl Dev {
    fn new(f: Found) -> Dev {
        let keys = f.caps.keys;
        let sliders = f.caps.sliders;
        Dev {
            id: f.id,
            port: f.port,
            caps: f.caps,
            desc: f.desc,
            slots: f.slots,
            pending: HashMap::new(),
            draft: HashMap::new(),
            draft_orig: HashMap::new(),
            page: 0,
            down: vec![false; keys],
            sliders: vec![0; sliders],
            turned: Vec::new(),
            nav: display::Nav::default(),
            shown: Vec::new(),
            redraw: true,
            flash: None,
            showing_flash: false,
        }
    }

    /// A deck whose screen the app draws (the Media Display role).
    fn is_display(&self) -> bool {
        self.caps.role & 2 != 0 && self.caps.has_screen()
    }

    fn slot(&self, input: usize) -> usize {
        self.caps.slot_index(self.page, input)
    }

    /// What the window shows for an input: the unsaved change if there is one, else what the deck has.
    fn action(&self, input: usize) -> Action {
        let s = self.slot(input);
        self.draft.get(&s).cloned().or_else(|| self.slots.get(s).cloned()).unwrap_or_default()
    }

    /// What the deck really does for an input right now.
    fn live_action(&self, input: usize) -> Action {
        self.slots.get(self.slot(input)).cloned().unwrap_or_default()
    }

    /// Key index of each encoder's push button, in encoder order.
    fn encoder_buttons(&self) -> Vec<Option<usize>> {
        let mut next = self.desc.grid_keys();
        self.desc
            .encoders
            .iter()
            .map(|e| {
                if e.button != NONE {
                    next += 1;
                    Some(next - 1)
                } else {
                    None
                }
            })
            .collect()
    }

    fn input_name(&self, input: usize) -> String {
        let grid = self.desc.grid_keys();
        if input < grid {
            return format!("Key {}", input + 1);
        }
        if input < self.caps.keys {
            let e = self.encoder_buttons().iter().position(|b| *b == Some(input)).unwrap_or(0);
            return format!("Encoder {} push", e + 1);
        }
        let rel = input - self.caps.keys;
        format!("Encoder {} {}", rel / 2 + 1, if rel % 2 == 0 { "clockwise" } else { "counter-clockwise" })
    }
}

struct State {
    devs: Vec<Dev>,
    cur: usize,
    /// Input selected for editing on the current page.
    sel: Option<usize>,
    toast_until: Option<Instant>,
    discord: discord::State,
    cfg: Config,
    /// Deck to switch to once it has connected (the `--device` option).
    want_dev: Option<usize>,
    /// Slot writes from an import still to be confirmed; their toasts are held back.
    quiet_saves: usize,
    /// What to say when the held-back saves are all confirmed.
    quiet_done: String,
    /// Page of a Media Display being edited on the Devices page.
    sp_sel: usize,
    /// The line chosen in the virtual screen of the pages editor.
    sp_opt: usize,
    /// The screen of a device with several that the pages editor is showing.
    sp_scr: usize,
    /// Devices page: designs made in the app, working copies of the forms, and what is selected.
    designs: Vec<Design>,
    forms: HashMap<String, wizard::Form>,
    wiz_sel: usize,
    wiz_write_to: usize,
    /// The pin field last clicked in: (section, index). Clicked board pins go there.
    wiz_focus: Option<(usize, usize)>,
    metrics: std::sync::Arc<std::sync::Mutex<display::Metrics>>,
    obs_connected: bool,
    recording: obs::Recording,
    watching_recording: bool,
    /// What the integrations say they have, which sources are being asked, and what went wrong last time.
    catalog: discovery::Catalog,
    finding: Vec<discovery::Source>,
    find_errors: Vec<(discovery::Source, String)>,
    /// What each filtered dropdown lists, so a position in it can be turned back into the thing.
    cats: Vec<usize>,
    sl_ids: Vec<&'static str>,
    enc_ids: Vec<&'static str>,
    pc_choices: Vec<discovery::Choice>,
    /// Keycaps that are not single size on the printout: input to (width, height) in caps.
    cap_sizes: HashMap<usize, (u8, u8)>,
    learn: Option<Learn>,
    /// The newer version that was found.
    update: Option<update::Release>,
    style: Option<Style>,
    /// The board to open the test on when it next connects.
    test_after: Option<String>,
    /// A new board being given firmware, to be taken through the guided setup.
    pending_guided: Option<Chip>,
    /// Boards running the setup firmware. They are not decks and are not listed with them.
    setup_boards: Vec<(String, Chip)>,
    /// What the plugins folder held when last read: a plugin, or the folder's name and why it could not be read.
    plugins: Vec<Result<plugins::Plugin, (String, String)>>,
    /// A slider being taught its shape: which one, and the readings so far.
    teach: Option<(String, usize, Vec<u16>)>,
    /// The deck being tested, and the draft the guided setup made for itself.
    test_dev: Option<String>,
    guided_draft: Option<String>,
    /// Icon being edited for the selected key: `None` means automatic.
    ed_icon: Option<icons::IconSpec>,
    /// Slider selected for editing, and its latest unsent value (sent at most ten times a second).
    picker_tab: usize,
    sel_slider: Option<usize>,
    sel_encoder: Option<usize>,
    /// Detents turned on mapped volume encoders since the last send (sent at most ten times a second).
    enc_pending: HashMap<(String, usize), i32>,
    slider_pending: HashMap<(String, usize), u16>,
    volume: Sender<volume::Cmd>,
}

/// A deck style being set up.
struct Style {
    detect: prefab::Detect,
    board: String,
    chip: Chip,
    /// The board's room for actions, when it was running the normal firmware.
    slots: Option<usize>,
    phase: StylePhase,
    /// What to write once the normal firmware is back.
    result: Option<Desc>,
}

#[derive(Clone, PartialEq, Eq)]
enum StylePhase {
    Installing,
    Watching,
    Restoring,
    Failed(String),
}

/// Buttons being pressed one at a time so the app learns which is which.
struct Learn {
    dev: String,
    /// The pins of the temporary setup, when the pins themselves are being found.
    probe: Option<Vec<u8>>,
    places: Vec<(u8, u8)>,
    got: learn::Got,
    /// The board's own setup, put back if learning with a temporary one is given up.
    original: Desc,
    /// Every place has been asked for; what is left is writing the result.
    done: bool,
}

/// A device made in the app. It may or may not have been written to a board.
struct Design {
    id: String,
    chip: Chip,
}

impl State {
    fn dev(&self) -> Option<&Dev> {
        self.devs.get(self.cur)
    }

    fn test_dev(&self) -> Option<&Dev> {
        let id = self.test_dev.as_ref()?;
        self.devs.iter().find(|d| &d.id == id)
    }

    fn dev_mut(&mut self) -> Option<&mut Dev> {
        self.devs.get_mut(self.cur)
    }
}

/// Everything the window needs to draw one icon.
struct Look {
    image: slint::Image,
    is_image: bool,
    fg: slint::Color,
    bg: slint::Color,
    has_bg: bool,
    bg2: slint::Color,
    has_grad: bool,
    border: slint::Color,
    has_border: bool,
    scale: f32,
}

struct App {
    ui: slint::Weak<MainWindow>,
    st: RefCell<State>,
    table: Vec<(String, u8)>,
    cmd: Sender<Cmd>,
    jobs: Sender<Job>,
    tray: Option<tray::Tray>,
    /// Decoded icon images by name (decoding an SVG on every redraw would be wasteful).
    icon_cache: RefCell<HashMap<String, slint::Image>>,
    /// The small window that shows a value on the monitor, and the timer that hides it again.
    overlay: ValueOverlay,
    overlay_timer: Timer,
    /// For work done on other threads to report back.
    messages: Sender<Msg>,
}

impl App {
    fn ui(&self) -> MainWindow {
        self.ui.upgrade().expect("window alive")
    }

    fn toast(&self, text: &str) {
        self.st.borrow_mut().toast_until = Some(Instant::now() + Duration::from_millis(2600));
        self.ui().global::<Backend>().set_toast(text.into());
    }

    fn set_message(&self, m: &str) {
        self.ui().global::<Backend>().set_message(m.into());
    }

    // ---- building what the window shows ----

    fn tile(&self, st: &State, dev: &Dev, input: usize, caption: String) -> KeyInfo {
        let slot = dev.slot(input);
        let action = dev.action(input);
        let pc = st.cfg.pc_action(&dev.id, slot);
        let (title, sub, kind) = keys::summary(&self.table, &action, &pc);
        let label = st.cfg.label(&dev.id, slot).trim();
        // Discord keys show the live state instead of the action name.
        let (live, warn) = match (&action, pc.kind.as_str(), st.discord.connected) {
            (Action::App, "discord.mute", true) => (Some(if st.discord.mute { "Mic muted" } else { "Mic live" }), st.discord.mute),
            (Action::App, "discord.deafen", true) => (Some(if st.discord.deaf { "Deafened" } else { "Hearing" }), st.discord.deaf),
            _ => (None, false),
        };
        let title = live.map(str::to_string).unwrap_or(title);
        let (row, col) = dev.desc.positions().get(input).copied().unwrap_or((0, 0));
        let look = self.effective_icon(st, dev, input).and_then(|s| self.look(&s));
        KeyInfo {
            row: row as i32,
            col: col as i32,
            title: if label.is_empty() { title } else { label.to_string() }.into(),
            subtitle: sub.into(),
            kind,
            pressed: dev.down.get(input).copied().unwrap_or(false),
            selected: st.sel == Some(input),
            draft: dev.draft_orig.contains_key(&slot),
            warn,
            caption: caption.into(),
            input: input as i32,
            icon: look.as_ref().map_or_else(slint::Image::default, |l| l.image.clone()),
            has_icon: look.is_some(),
            icon_is_image: look.as_ref().is_some_and(|l| l.is_image),
            icon_fg: look.as_ref().map_or(icons::color("FFFFFF"), |l| l.fg),
            icon_bg: look.as_ref().map_or(icons::color("1B1E24"), |l| l.bg),
            icon_has_bg: look.as_ref().is_some_and(|l| l.has_bg),
            icon_bg2: look.as_ref().map_or(icons::color("1B1E24"), |l| l.bg2),
            icon_has_grad: look.as_ref().is_some_and(|l| l.has_grad),
            icon_border: look.as_ref().map_or(icons::color("FFFFFF"), |l| l.border),
            icon_has_border: look.as_ref().is_some_and(|l| l.has_border),
            icon_scale: look.as_ref().map_or(0.4, |l| l.scale),
            icon_text: self.effective_icon(st, dev, input).map(|s| s.text).unwrap_or_default().into(),
        }
    }

    /// Everything the window needs to draw one icon.
    fn look(&self, spec: &icons::IconSpec) -> Option<Look> {
        let image = self.image_for(&spec.name)?;
        let has_bg = icons::valid_hex(&spec.bg);
        Some(Look {
            image,
            is_image: spec.is_image(),
            fg: icons::color(if icons::valid_hex(&spec.fg) { &spec.fg } else { "FFFFFF" }),
            bg: icons::color(if has_bg { &spec.bg } else { "1B1E24" }),
            has_bg,
            bg2: icons::color(if icons::valid_hex(&spec.bg2) { &spec.bg2 } else { "1B1E24" }),
            has_grad: has_bg && icons::valid_hex(&spec.bg2),
            border: icons::color(if icons::valid_hex(&spec.border) { &spec.border } else { "FFFFFF" }),
            has_border: icons::valid_hex(&spec.border),
            scale: spec.scale(),
        })
    }

    // ---- icons ----

    fn image_for(&self, name: &str) -> Option<slint::Image> {
        let mut cache = self.icon_cache.borrow_mut();
        if let Some(i) = cache.get(name) {
            return Some(i.clone());
        }
        let img = icons::load(name)?;
        cache.insert(name.to_string(), img.clone());
        Some(img)
    }

    /// The automatic icon for an action.
    fn default_icon(&self, action: &Action, pc: &PcAction, discord: &discord::State) -> Option<icons::IconSpec> {
        // A key that launches something shows that application's own icon (or a globe for a web address).
        if matches!(action, Action::App) && pc.kind == "launch" && !pc.arg.trim().is_empty() {
            match appicon::cached_resolve(&pc.arg) {
                appicon::Target::Path(p) => {
                    if let Some(name) = appicon::icon_for(&pc.arg) {
                        return Some(icons::IconSpec::new(&name, "FFFFFF"));
                    }
                    if p.is_dir() {
                        return Some(icons::IconSpec::new("folder", "FFFFFF"));
                    }
                }
                appicon::Target::Url(_) => return Some(icons::IconSpec::new("public", "FFFFFF")),
                appicon::Target::Unknown => {}
            }
        }
        icons::default_for(action, pc, discord)
    }

    /// The icon a key shows: the one the user chose, else an automatic one, else none.
    fn effective_icon(&self, st: &State, dev: &Dev, input: usize) -> Option<icons::IconSpec> {
        let slot = dev.slot(input);
        match st.cfg.icon(&dev.id, slot) {
            Some(s) if s.name == "none" => None,
            Some(s) => Some(s.clone()),
            None => self.default_icon(&dev.action(input), &st.cfg.pc_action(&dev.id, slot), &st.discord),
        }
    }

    /// Shows the icon being edited (or the automatic one) in the editor.
    fn refresh_icon_props(&self) {
        let st = self.st.borrow();
        let ui = self.ui();
        let b = ui.global::<Backend>();
        let spec = match (&st.ed_icon, st.dev(), st.sel) {
            (Some(s), _, _) if s.name == "none" => None,
            (Some(s), _, _) => Some(s.clone()),
            (None, Some(d), Some(i)) => self.default_icon(&d.action(i), &st.cfg.pc_action(&d.id, d.slot(i)), &st.discord),
            _ => None,
        };
        let index_of = |hex: &str| icons::PALETTE.iter().position(|p| p.eq_ignore_ascii_case(hex)).map_or(-1, |i| i as i32);
        match spec.and_then(|s| self.look(&s).map(|l| (s, l))) {
            Some((s, l)) => {
                b.set_ed_has_icon(true);
                b.set_ed_icon(l.image);
                b.set_ed_icon_is_image(l.is_image);
                b.set_ed_icon_fg(l.fg);
                b.set_ed_icon_has_bg(l.has_bg);
                b.set_ed_icon_bg(l.bg);
                b.set_ed_icon_has_grad(l.has_grad);
                b.set_ed_icon_bg2(l.bg2);
                b.set_ed_icon_has_border(l.has_border);
                b.set_ed_icon_border(l.border);
                b.set_ed_icon_scale(l.scale);
                b.set_ed_icon_size(s.size.min(2) as i32);
                b.set_ed_icon_text(s.text.as_str().into());
                b.set_ed_icon_fg_index(index_of(&s.fg));
                b.set_ed_icon_bg_index(index_of(&s.bg));
                b.set_ed_icon_bg2_index(index_of(&s.bg2));
                b.set_ed_icon_border_index(index_of(&s.border));
            }
            None => {
                b.set_ed_has_icon(false);
                b.set_ed_icon_text(SharedString::new());
                b.set_ed_icon(slint::Image::default());
                b.set_ed_icon_is_image(false);
                b.set_ed_icon_has_bg(false);
                b.set_ed_icon_has_grad(false);
                b.set_ed_icon_has_border(false);
                b.set_ed_icon_fg_index(-1);
                b.set_ed_icon_bg_index(-1);
                b.set_ed_icon_bg2_index(-1);
                b.set_ed_icon_border_index(-1);
            }
        }
    }

    fn fill_picker(&self, query: &str) {
        let tab = self.st.borrow().picker_tab;
        let names: Vec<String> = if tab == 0 { icons::search(query).into_iter().map(String::from).collect() } else { icons::list_user() };
        let list: Vec<IconInfo> = names
            .into_iter()
            .filter_map(|n| self.image_for(&n).map(|image| IconInfo { name: n.as_str().into(), image }))
            .collect();
        self.ui().global::<Backend>().set_picker_icons(ModelRc::from(Rc::new(VecModel::from(list))));
    }

    fn icon_open(&self) {
        self.fill_picker("");
        self.ui().global::<Backend>().set_picker_open(true);
    }

    fn icon_close(&self) {
        self.ui().global::<Backend>().set_picker_open(false);
    }

    fn icon_tab(&self, tab: i32) {
        self.st.borrow_mut().picker_tab = tab.clamp(0, 1) as usize;
        self.ui().global::<Backend>().set_picker_tab(tab.clamp(0, 1));
        self.fill_picker("");
    }

    /// The icon to change colours on: the one being edited, else the automatic one.
    fn icon_base(&self) -> Option<icons::IconSpec> {
        let st = self.st.borrow();
        match (&st.ed_icon, st.dev(), st.sel) {
            (Some(s), _, _) if s.name == "none" => None,
            (Some(s), _, _) => Some(s.clone()),
            (None, Some(d), Some(i)) => self.default_icon(&d.action(i), &st.cfg.pc_action(&d.id, d.slot(i)), &st.discord),
            _ => None,
        }
    }

    fn icon_pick(&self, name: &str) {
        let base = self.icon_base();
        {
            let mut st = self.st.borrow_mut();
            let mut spec = base.unwrap_or_else(|| icons::IconSpec::new(name, "FFFFFF"));
            spec.name = name.to_string();
            if spec.fg.is_empty() {
                spec.fg = "FFFFFF".into();
            }
            st.ed_icon = Some(spec);
        }
        self.on_changed();
        self.refresh_icon_props();
    }

    /// Lets the user pick a picture and uses it as this key's icon.
    fn icon_import(&self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Choose an image for this key")
            .add_filter("Images", &["png", "jpg", "jpeg", "svg", "bmp", "gif"])
            .pick_file()
        else {
            return;
        };
        match icons::import_image(&path) {
            Ok(name) => {
                // A picture replaces the glyph but keeps the key's background, border and size.
                self.icon_pick(&name);
                self.toast("Image imported");
            }
            Err(e) => self.toast(&e),
        }
    }

    fn icon_clear(&self) {
        self.st.borrow_mut().ed_icon = Some(icons::IconSpec::new("none", ""));
        self.on_changed();
        self.refresh_icon_props();
    }

    /// Sets one colour of the icon being edited: 0 icon, 1 background, 2 gradient end, 3 border.
    /// A negative index clears it (not possible for the icon colour itself).
    fn icon_color(&self, which: u8, index: i32) {
        let Some(mut spec) = self.icon_base() else { return self.toast("Choose an icon first.") };
        let hex = if index < 0 { String::new() } else { icons::PALETTE.get(index as usize).map_or(String::new(), |h| h.to_string()) };
        match which {
            0 => {
                if hex.is_empty() {
                    return;
                }
                spec.fg = hex;
            }
            1 => {
                spec.bg = hex;
                if spec.bg.is_empty() {
                    spec.bg2.clear();
                }
            }
            2 => spec.bg2 = hex,
            _ => spec.border = hex,
        }
        self.st.borrow_mut().ed_icon = Some(spec);
        self.on_changed();
        self.refresh_icon_props();
    }

    /// The badge text typed in the editor. A key with no icon gets an empty icon that only carries the text.
    fn icon_text(&self, text: &str) {
        let mut spec = self.icon_base().or_else(|| self.st.borrow().ed_icon.clone()).unwrap_or_default();
        spec.text = icons::IconSpec::clean_text(text);
        self.st.borrow_mut().ed_icon = Some(spec);
        self.on_changed();
        self.refresh_icon_props();
    }

    fn icon_size(&self, size: i32) {
        let Some(mut spec) = self.icon_base() else { return };
        spec.size = size.clamp(0, 2) as u8;
        self.st.borrow_mut().ed_icon = Some(spec);
        self.on_changed();
        self.refresh_icon_props();
    }

    fn refresh_ui(&self) {
        let st = self.st.borrow();
        let ui = self.ui();
        let b = ui.global::<Backend>();

        let infos: Vec<DeviceInfo> = st
            .devs
            .iter()
            .enumerate()
            .map(|(i, d)| DeviceInfo {
                name: st.cfg.display_name(&d.id, &d.caps.name).into(),
                detail: if d.caps.protocol >= 2 {
                    format!("{} {} {}", d.port, d.caps.chip, d.caps.fw)
                } else {
                    format!("{} v1 firmware", d.port)
                }
                .into(),
                render: 0,
                selected: i == st.cur,
            })
            .collect();
        show_rows(b.get_devices(), infos, |model| b.set_devices(model));
        b.set_connected(!st.devs.is_empty());
        b.set_has_device(!st.devs.is_empty());
        b.set_draft_count(st.dev().map_or(0, |d| d.draft_orig.len()) as i32);
        b.set_has_screen(st.devs.iter().any(|d| d.desc.screen.is_some()));
        b.set_status(
            match st.devs.len() {
                0 => "Looking for a deck...".to_string(),
                1 => format!("{} connected on {}", st.cfg.display_name(&st.devs[0].id, &st.devs[0].caps.name), st.devs[0].port),
                n => format!("{n} decks connected"),
            }
            .into(),
        );

        let Some(dev) = st.dev() else {
            self.refresh_home_with(&st);
            for f in [
                |b: &Backend| b.set_keys(ModelRc::default()),
                |b: &Backend| b.set_extras(ModelRc::default()),
                |b: &Backend| b.set_sliders(ModelRc::default()),
                |b: &Backend| b.set_pages(ModelRc::default()),
            ] {
                f(&b);
            }
            b.set_multi_page(false);
            b.set_selected(-1);
            return;
        };

        let (rows, cols) = dev.desc.grid;
        b.set_rows(rows as i32);
        b.set_cols(cols as i32);
        b.set_multi_page(dev.caps.pages > 1);
        b.set_text_limit(max_text(dev.caps.slot_size) as i32);

        let grid = dev.desc.grid_keys();
        let keys: Vec<KeyInfo> = (0..grid).map(|i| self.tile(&st, dev, i, (i + 1).to_string())).collect();
        show_rows(b.get_keys(), keys, |model| b.set_keys(model));

        // Each encoder: counter-clockwise, push (when it has a button), clockwise.
        let buttons = dev.encoder_buttons();
        let mut extras = Vec::new();
        for (e, btn) in buttons.iter().enumerate().take(dev.desc.encoders.len()) {
            let n = e + 1;
            extras.push(self.tile(&st, dev, dev.caps.keys + 2 * e + 1, format!("E{n} L")));
            if let Some(k) = btn {
                extras.push(self.tile(&st, dev, *k, format!("E{n} PUSH")));
            } else {
                // Keep three tiles per encoder so the rows line up: a quiet placeholder.
                extras.push(KeyInfo { row: 0, col: 0, title: "No button".into(), subtitle: "".into(), kind: 0, pressed: false, selected: false, draft: false, warn: false, caption: format!("E{n}").into(), input: -1, icon_text: "".into(), icon: slint::Image::default(), has_icon: false, icon_is_image: false, icon_fg: icons::color("FFFFFF"), icon_bg: icons::color("1B1E24"), icon_has_bg: false, icon_bg2: icons::color("1B1E24"), icon_has_grad: false, icon_border: icons::color("FFFFFF"), icon_has_border: false, icon_scale: 0.4 });
            }
            extras.push(self.tile(&st, dev, dev.caps.keys + 2 * e, format!("E{n} R")));
        }
        show_rows(b.get_extras(), extras, |model| b.set_extras(model));

        let pages: Vec<PageInfo> = (0..dev.caps.pages)
            .map(|p| PageInfo { label: format!("Page {}", p + 1).into(), active: p == dev.page })
            .collect();
        show_rows(b.get_pages(), pages, |model| b.set_pages(model));
        let mut targets: Vec<SharedString> = vec!["Next page".into(), "Previous page".into()];
        targets.extend((0..dev.caps.pages).map(|p| SharedString::from(format!("Go to page {}", p + 1))));
        show_rows(b.get_page_targets(), targets, |model| b.set_page_targets(model));

        b.set_selected(st.sel.map_or(-1, |i| i as i32));
        b.set_selected_name(st.sel.map(|i| dev.input_name(i)).unwrap_or_default().into());
        b.set_selected_slider(st.sel_slider.map_or(-1, |i| i as i32));
        b.set_selected_encoder(st.sel_encoder.map_or(-1, |i| i as i32));
        let enc_rows: Vec<EncoderInfo> = (0..dev.desc.encoders.len())
            .map(|e| {
                let m = st.cfg.encoder(&dev.id, e);
                EncoderInfo {
                    name: format!("Encoder {}", e + 1).into(),
                    mapping: integrations::encoder_summary(&m.kind, &m.arg, m.step).into(),
                    selected: st.sel_encoder == Some(e),
                }
            })
            .collect();
        show_rows(b.get_encoder_rows(), enc_rows, |model| b.set_encoder_rows(model));
        drop(st);
        drop(ui);
        self.refresh_sliders();
        self.refresh_home();
        self.refresh_test();
    }

    fn refresh_sliders(&self) {
        let st = self.st.borrow();
        let ui = self.ui();
        let list: Vec<SliderInfo> = st
            .dev()
            .map(|d| {
                d.sliders
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        let m = st.cfg.slider(&d.id, i);
                        SliderInfo {
                            name: format!("Slider {}", i + 1).into(),
                            value: st.cfg.travel.get(&(d.id.clone(), i)).copied().unwrap_or_default().position(*v),
                            selected: st.sel_slider == Some(i),
                            mapping: integrations::slider_summary(&m.kind, &m.arg).into(),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        show_rows(ui.global::<Backend>().get_sliders(), list, |model| ui.global::<Backend>().set_sliders(model));
    }

    // ---- deck styles: a ready made shape, with the wiring found from the controls themselves ----

    fn style_note(&self, text: &str) {
        self.ui().global::<Backend>().set_style_note(text.into());
    }

    /// The board a deck style would be set up on: one already on the setup firmware, else the connected deck chosen
    /// on the Devices page, else the first one.
    fn style_board(st: &State) -> Option<(String, Chip, bool)> {
        if let Some((id, chip)) = st.setup_boards.first() {
            return Some((id.clone(), *chip, true));
        }
        let d = st.devs.get(st.wiz_sel).or_else(|| st.devs.first()).filter(|d| d.caps.protocol >= 2)?;
        Some((d.id.clone(), d.caps.chip_kind()?, false))
    }

    fn style_show(&self) {
        {
            let st = self.st.borrow();
            let ui = self.ui();
            let b = ui.global::<Backend>();
            if st.style.is_none() {
                let stranded = !st.setup_boards.is_empty();
                b.set_style_range(-1);
                b.set_style_stage(0);
                b.set_style_stranded(stranded);
                b.set_style_note(if stranded { "A board is still on the setup firmware. Pick its model to carry on, or put the normal firmware back." } else { "" }.into());
                let ranges: Vec<RangeRow> = prefab::RANGES
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        let render = prefab::PREFABS.iter().find(|p| p.range == i).map_or(0, |p| p.render);
                        RangeRow { name: r.name.into(), detail: r.detail.into(), render: render as i32 }
                    })
                    .collect();
                let mut ranges = ranges;
                ranges.push(RangeRow { name: "Custom".into(), detail: "Anything you wire yourself".into(), render: prefab::UNKNOWN_RENDER as i32 });
                b.set_style_ranges(ModelRc::from(Rc::new(VecModel::from(ranges))));
            }
            b.set_style_open(true);
        }
        self.style_refresh();
    }

    /// The chip of a board waiting in its bootloader, so never used with OpenDesk or being repaired.
    fn waiting_board() -> Option<Chip> {
        if flasher::busy() {
            None
        } else {
            flasher::waiting_board()
        }
    }

    /// Shows the two models of a range (the one past the last is Custom), and what can be done with each now.
    fn style_pick_range(&self, range: i32) {
        let st = self.st.borrow();
        let ui = self.ui();
        let b = ui.global::<Backend>();
        let board = Self::style_board(&st);
        let waiting = Self::waiting_board();
        let note = |chip: Chip, custom: bool| -> (String, bool) {
            if waiting == Some(chip) {
                ("A new board is waiting. Set it up.".to_string(), true)
            } else if board.as_ref().is_some_and(|(_, c, _)| *c == chip) {
                ("Set up on the connected board".to_string(), true)
            } else {
                let how = if chip == Chip::ProMicro { "Plug in a Pro Micro. A new one: double-tap reset first." } else { "Plug in a Pico. A new one: hold BOOTSEL while plugging it in." };
                (if custom { "No board yet: design it now, write it later.".to_string() } else { how.to_string() }, custom)
            }
        };
        let row = |index: i32, name: &str, detail: &str, render: usize, chip: Chip| {
            let (note, ok) = note(chip, index < 0);
            ModelRow { index, name: name.into(), detail: detail.into(), note: note.into(), render: render as i32, ok }
        };
        let models: Vec<ModelRow> = if range as usize == prefab::RANGES.len() {
            vec![
                row(-1, "Pro Micro", "Your own layout. Guided setup takes you through the buttons, knobs, sliders, lights and screen.", prefab::UNKNOWN_RENDER, Chip::ProMicro),
                row(-2, "Raspberry Pi Pico", "Your own layout, with more pins and room for bigger screens.", prefab::UNKNOWN_RENDER, Chip::Pico),
            ]
        } else {
            prefab::PREFABS.iter().enumerate().filter(|(_, p)| p.range as i32 == range).map(|(i, p)| row(i as i32, p.name, p.detail, p.render, p.chip)).collect()
        };
        b.set_style_models(ModelRc::from(Rc::new(VecModel::from(models))));
        b.set_style_range(range);
    }

    fn confirm_new_board(chip: Chip) -> bool {
        let kind = if chip == Chip::ProMicro { "Pro Micro" } else { "Pico" };
        rfd::MessageDialog::new()
            .set_title("Set up a new board")
            .set_description(format!("Install OpenDesk firmware on the {kind} that is waiting in its bootloader? Do not unplug it until it is back."))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            == rfd::MessageDialogResult::Yes
    }

    /// Custom: a new board gets the firmware first; then the guided setup.
    fn create_custom(&self, chip: Chip) {
        if Self::waiting_board() == Some(chip) {
            if !Self::confirm_new_board(chip) {
                return;
            }
            self.st.borrow_mut().pending_guided = Some(chip);
            let _ = self.cmd.send(Cmd::FlashNew);
            self.toast("Installing OpenDesk firmware. The guided setup opens when the board is back.");
            self.ui().global::<Backend>().set_style_open(false);
            return;
        }
        {
            let ui = self.ui();
            let b = ui.global::<Backend>();
            b.set_style_open(false);
            b.set_page(2);
        }
        // The board is already chosen, so the guided setup opens on its second step.
        self.guided_start(i32::from(chip == Chip::Pico));
        self.ui().global::<Backend>().set_device_step(2);
    }

    fn style_start(&self, i: i32) {
        if i < 0 {
            return self.create_custom(if i == -1 { Chip::ProMicro } else { Chip::Pico });
        }
        let Some(p) = prefab::PREFABS.get(i as usize) else { return };
        if self.st.borrow().style.is_some() {
            return;
        }
        // A board waiting in its bootloader is the one meant; it gets the setup firmware straight away.
        let new = Self::waiting_board() == Some(p.chip);
        let board = Self::style_board(&self.st.borrow()).filter(|(_, chip, _)| *chip == p.chip);
        let (id, on_setup) = match (new, board) {
            (true, _) => (String::new(), false),
            (false, Some((id, _, on_setup))) => (id, on_setup),
            (false, None) => return,
        };
        if new {
            if !Self::confirm_new_board(p.chip) {
                return;
            }
        } else if !on_setup {
            let answer = rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Info)
                .set_title("Set up by pressing each control")
                .set_description("OpenDesk will put a setup firmware on the board, have you press, turn and move each control, then put the normal firmware back. The keys stored on the board are kept. Do not unplug it meanwhile.\n\nStart?")
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if answer != rfd::MessageDialogResult::Yes {
                return;
            }
        }
        {
            let mut st = self.st.borrow_mut();
            let slots = st.devs.iter().find(|d| d.id == id).map(|d| d.caps.slots);
            st.style = Some(Style {
                detect: prefab::Detect::new(p),
                board: id.clone(),
                chip: p.chip,
                slots,
                phase: if on_setup { StylePhase::Watching } else { StylePhase::Installing },
                result: None,
            });
        }
        if on_setup {
            let mode = self.st.borrow().style.as_ref().map_or(0, |s| s.detect.mode());
            let _ = self.cmd.send(Cmd::Probe { dev: id, mode });
        } else {
            let _ = self.cmd.send(if new { Cmd::FlashNewSetup } else { Cmd::FlashSetup(id) });
        }
        self.style_note("");
        self.style_refresh();
    }

    /// Draws the window for where the setup has got to.
    fn style_refresh(&self) {
        let st = self.st.borrow();
        let Some(s) = &st.style else { return };
        let ui = self.ui();
        let b = ui.global::<Backend>();
        let d = &s.detect;
        let done = d.step().is_none();
        let (stage, text) = match &s.phase {
            StylePhase::Installing => (1, "Installing the setup firmware...".to_string()),
            StylePhase::Watching if done => (3, "That is everything. Write it to the board?".to_string()),
            StylePhase::Watching => (2, d.instruction()),
            StylePhase::Restoring => (1, "Putting the normal firmware back...".to_string()),
            StylePhase::Failed(e) => (4, e.clone()),
        };
        b.set_style_stage(stage);
        b.set_style_text(text.into());
        let p = d.prefab;
        let found = |step: prefab::Step| {
            let at = d.steps.iter().position(|s| *s == step)?;
            d.got.get(at).filter(|g| **g != prefab::Got::Skipped)
        };
        let mut progress = Vec::new();
        if p.sliders > 0 {
            progress.push(format!("Sliders {} of {}", (0..p.sliders).filter(|&i| found(prefab::Step::Slider(i)).is_some()).count(), p.sliders));
        }
        if p.encoders > 0 {
            progress.push(format!("Knobs {} of {}", (0..p.encoders).filter(|&i| found(prefab::Step::Turn(i)).is_some()).count(), p.encoders));
        }
        b.set_style_model(p.name.into());
        b.set_style_render(p.render as i32);
        b.set_style_progress(progress.join("   ").into());
        let keys: Vec<LearnKey> = (0..p.keys())
            .map(|i| {
                let at = d.steps.iter().position(|step| *step == prefab::Step::Key(i)).unwrap_or(0);
                let state = match d.got.get(at) {
                    Some(prefab::Got::Skipped) => 3,
                    Some(_) => 2,
                    None => i32::from(at == d.got.len()),
                };
                let (row, col) = p.place(i);
                LearnKey { row: row as i32, col: col as i32, number: i as i32 + 1, state }
            })
            .collect();
        show_rows(b.get_style_keys(), keys, |model| b.set_style_keys(model));
    }

    /// The board on the setup firmware saw something.
    fn style_saw(&self, id: &str, what: impl FnOnce(&mut prefab::Detect) -> bool) {
        let next = {
            let mut st = self.st.borrow_mut();
            let Some(s) = st.style.as_mut().filter(|s| s.board == id && s.phase == StylePhase::Watching) else { return };
            let before = s.detect.mode();
            if !what(&mut s.detect) {
                return;
            }
            (before != s.detect.mode()).then(|| s.detect.mode())
        };
        if let Some(mode) = next {
            let _ = self.cmd.send(Cmd::Probe { dev: id.to_string(), mode });
        }
        self.style_note("");
        self.style_refresh();
    }

    fn style_change(&self, undo: bool) {
        let Some(id) = self.st.borrow().style.as_ref().map(|s| s.board.clone()) else { return };
        self.style_saw(&id, |d| {
            if undo {
                d.undo();
            } else {
                d.skip();
            }
            true
        });
    }

    /// "Write to board": the normal firmware goes back first, and the setup is written once the board returns.
    fn style_write(&self) {
        let outcome = {
            let mut st = self.st.borrow_mut();
            let Some(s) = st.style.as_mut().filter(|s| s.phase == StylePhase::Watching && s.detect.step().is_none()) else { return };
            s.detect.descriptor().and_then(|desc| {
                if let Some(p) = desc.check(s.chip, s.slots).into_iter().find(|p| p.error) {
                    return Err(p.text);
                }
                s.result = Some(desc);
                s.phase = StylePhase::Restoring;
                Ok(s.board.clone())
            })
        };
        match outcome {
            Ok(id) => {
                let _ = self.cmd.send(Cmd::Probe { dev: id.clone(), mode: 0 });
                let _ = self.cmd.send(Cmd::Flash(id));
                self.style_note("");
                self.style_refresh();
            }
            Err(e) => self.style_note(&e),
        }
    }

    /// Closing the window gives the setup up. The board gets its normal firmware back.
    fn style_close(&self) {
        let restore = {
            let mut st = self.st.borrow_mut();
            let on_setup = st.style.as_ref().is_some_and(|s| st.setup_boards.iter().any(|(id, _)| *id == s.board));
            match st.style.as_mut() {
                Some(s) if s.phase == StylePhase::Installing => {
                    // It cannot be stopped half way: the board is put back as soon as it returns.
                    s.phase = StylePhase::Restoring;
                    None
                }
                Some(s) if s.phase != StylePhase::Restoring && on_setup => {
                    s.phase = StylePhase::Restoring;
                    s.result = None;
                    Some(s.board.clone())
                }
                Some(s) if s.phase != StylePhase::Restoring => {
                    st.style = None;
                    None
                }
                _ => None,
            }
        };
        if let Some(id) = restore {
            let _ = self.cmd.send(Cmd::Flash(id));
        }
        self.ui().global::<Backend>().set_style_open(false);
    }

    /// Puts the normal firmware back on a board left on the setup one (OpenDesk was closed part way).
    fn style_restore(&self) {
        let Some((id, _)) = self.st.borrow().setup_boards.first().cloned() else { return };
        let _ = self.cmd.send(Cmd::Flash(id));
        self.ui().global::<Backend>().set_style_open(false);
    }

    /// A board on the setup firmware arrived.
    fn style_board_arrived(&self, id: String, chip: Chip) {
        let (mode, give_back) = {
            let mut st = self.st.borrow_mut();
            st.setup_boards.retain(|(i, _)| *i != id);
            st.setup_boards.push((id.clone(), chip));
            match st.style.as_mut().filter(|s| s.chip == chip) {
                Some(s) if s.phase == StylePhase::Installing => {
                    s.board = id.clone();
                    s.phase = StylePhase::Watching;
                    (Some(s.detect.mode()), false)
                }
                // Given up while it was installing.
                Some(s) if s.phase == StylePhase::Restoring && s.result.is_none() => (None, true),
                _ => (None, false),
            }
        };
        if let Some(mode) = mode {
            let _ = self.cmd.send(Cmd::Probe { dev: id.clone(), mode });
        }
        if give_back {
            let _ = self.cmd.send(Cmd::Flash(id));
        }
        self.style_refresh();
        self.refresh_home();
    }

    /// A normal board arrived: if it is the one that was being set up, write what was found.
    fn style_board_back(&self, id: &str) {
        let write = {
            let mut st = self.st.borrow_mut();
            st.setup_boards.retain(|(i, _)| i != id);
            match &st.style {
                Some(s) if s.board == id && s.phase == StylePhase::Restoring => st.style.take().and_then(|s| s.result),
                _ => return,
            }
        };
        self.ui().global::<Backend>().set_style_open(false);
        if let Some(desc) = write {
            // Once it is back from that, straight into the test.
            self.st.borrow_mut().test_after = Some(id.to_string());
            let _ = self.cmd.send(Cmd::WriteDescriptor { dev: id.to_string(), desc });
            self.toast("Writing the new setup to the board. It restarts once more.");
        }
    }

    fn style_failed(&self, why: &str) {
        if let Some(s) = self.st.borrow_mut().style.as_mut() {
            s.phase = StylePhase::Failed(format!("{why} The board can be put back with Update firmware on the Devices page."));
        }
        self.style_refresh();
    }

    // ---- updates ----

    /// Asks GitHub for a newer version, off the window's thread.
    fn update_check(&self, asked: bool) {
        if asked {
            self.ui().global::<Backend>().set_update_status("Checking...".into());
        }
        let tx = self.messages.clone();
        std::thread::spawn(move || drop(tx.send(Msg::Update(update::check(update::LATEST, env!("CARGO_PKG_VERSION"), update::DOWNLOADS), asked))));
    }

    fn update_found(&self, found: Result<Option<update::Release>, String>, asked: bool) {
        let ui = self.ui();
        let b = ui.global::<Backend>();
        match found {
            Ok(Some(release)) => {
                let how = if release.installer.is_some() && update::installed_copy() { "" } else { " This copy is updated by downloading it again." };
                b.set_update_version(release.version.as_str().into());
                b.set_update_status(format!("OpenDesk {} is available.{how}", release.version).into());
                self.st.borrow_mut().update = Some(release);
            }
            Ok(None) => {
                b.set_update_version(SharedString::new());
                b.set_update_status("This is the newest version.".into());
                self.st.borrow_mut().update = None;
            }
            // A check nobody asked for says nothing when it cannot get through.
            Err(e) if asked => b.set_update_status(e.into()),
            Err(_) => {}
        }
        drop(ui);
        self.refresh_home();
    }

    /// "Update": an installed copy downloads and runs the new setup program; others go to the release page.
    fn update_now(&self) {
        let Some(release) = self.st.borrow().update.clone() else { return };
        let installer = release.installer.filter(|_| update::installed_copy());
        let Some(installer) = installer else {
            if let Err(e) = integrations::launch(update::RELEASES) {
                self.toast(&e);
            }
            return;
        };
        let answer = rfd::MessageDialog::new()
            .set_title("Update OpenDesk")
            .set_description(format!("Download and install OpenDesk {}? OpenDesk closes, installs it and opens again. Changes you have not saved to a deck are lost.", release.version))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if answer != rfd::MessageDialogResult::Yes {
            return;
        }
        self.ui().global::<Backend>().set_update_status("Downloading...".into());
        let tx = self.messages.clone();
        std::thread::spawn(move || drop(tx.send(Msg::Downloaded(update::download(&installer, &std::env::temp_dir().join("opendesk-update"))))));
    }

    fn update_downloaded(&self, file: Result<std::path::PathBuf, String>) {
        match file.and_then(|path| update::run_installer(&path)) {
            Ok(()) => drop(slint::quit_event_loop()),
            Err(e) => {
                self.ui().global::<Backend>().set_update_status(e.as_str().into());
                self.toast(&e);
            }
        }
    }

    fn update_auto(&self, on: bool) {
        {
            let mut st = self.st.borrow_mut();
            st.cfg.updates_off = !on;
            st.cfg.save();
        }
        if on {
            self.update_check(false);
        }
    }

    // ---- plugins ----

    fn plugins_dir() -> Option<std::path::PathBuf> {
        config::path().map(|p| p.with_file_name("plugins"))
    }

    /// Reads the plugins folder again and lists what is there.
    fn plugins_reload(&self) {
        let found = Self::plugins_dir().map(|d| plugins::load(&d)).unwrap_or_default();
        let rows: Vec<PluginRow> = {
            let mut st = self.st.borrow_mut();
            let rows = found
                .iter()
                .map(|r| match r {
                    Err((id, why)) => PluginRow { name: id.as_str().into(), detail: why.as_str().into(), broken: true, on: false, settings: ModelRc::default() },
                    Ok(p) => {
                        let on = st.cfg.plugins_on.get(&p.id) == Some(&p.hash);
                        let changed = !on && st.cfg.plugins_on.contains_key(&p.id);
                        let version = if p.version.is_empty() { String::new() } else { format!(" Version {}.", p.version) };
                        let again = if changed { " It has changed since you switched it on, so it is off." } else { "" };
                        let settings: Vec<PluginSetting> = p
                            .settings
                            .iter()
                            .map(|s| PluginSetting { label: s.label.as_str().into(), value: st.cfg.plugin_settings.get(&(p.id.clone(), s.id.clone())).cloned().unwrap_or_default().into(), secret: s.secret })
                            .collect();
                        PluginRow {
                            name: p.name.as_str().into(),
                            detail: format!("{}{version}{again}", p.description).trim().into(),
                            broken: false,
                            on,
                            settings: ModelRc::from(Rc::new(VecModel::from(settings))),
                        }
                    }
                })
                .collect();
            st.plugins = found;
            rows
        };
        self.plugins_activate();
        self.ui().global::<Backend>().set_plugins(ModelRc::from(Rc::new(VecModel::from(rows))));
        self.refresh_availability();
    }

    /// Hands the plugins and their settings to the part that lists and runs them.
    fn plugins_activate(&self) {
        let st = self.st.borrow();
        let list = st.plugins.iter().filter_map(|r| r.as_ref().ok().cloned()).collect();
        plugins::activate(list, &st.cfg.plugins_on, &st.cfg.plugin_settings);
    }

    fn plugin_note(&self, text: &str) {
        self.ui().global::<Backend>().set_plugin_note(text.into());
    }

    fn plugin_at(&self, i: i32) -> Option<plugins::Plugin> {
        self.st.borrow().plugins.get(usize::try_from(i).ok()?)?.as_ref().ok().cloned()
    }

    fn plugin_toggle(&self, i: i32) {
        let Some(p) = self.plugin_at(i) else { return };
        let on = self.st.borrow().cfg.plugins_on.get(&p.id) == Some(&p.hash);
        if !on {
            let mut does = p.what_it_does();
            let more = does.len().saturating_sub(12);
            does.truncate(12);
            let mut text = format!("{} will be able to do anything you can do on this computer. It says it:\n\n{}", p.name, does.join("\n"));
            if more > 0 {
                text.push_str(&format!("\n...and {more} more"));
            }
            text.push_str("\n\nOnly switch on plugins you trust. Switch it on?");
            let answer = rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Warning)
                .set_title("Switch on a plugin")
                .set_description(text)
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if answer != rfd::MessageDialogResult::Yes {
                return;
            }
        }
        {
            let mut st = self.st.borrow_mut();
            if on {
                st.cfg.plugins_on.remove(&p.id);
            } else {
                st.cfg.plugins_on.insert(p.id.clone(), p.hash.clone());
            }
            st.cfg.save();
        }
        self.plugins_reload();
    }

    fn plugin_setting(&self, i: i32, k: i32, value: &str) {
        let Some(p) = self.plugin_at(i) else { return };
        let Some(s) = p.settings.get(k.max(0) as usize) else { return };
        {
            let mut st = self.st.borrow_mut();
            st.cfg.plugin_settings.insert((p.id.clone(), s.id.clone()), value.to_string());
            st.cfg.save();
        }
        // The list is not rebuilt: that would take the cursor out of the box being typed in.
        self.plugins_activate();
    }

    fn plugin_add(&self) {
        let Some(from) = rfd::FileDialog::new().set_title("Choose the plugin's folder").pick_folder() else { return };
        let Some(root) = Self::plugins_dir() else { return };
        let note = match plugins::install(&root, &from) {
            Ok(name) => format!("{name} was added. Switch it on to use it."),
            Err(e) => e,
        };
        self.plugins_reload();
        self.plugin_note(&note);
    }

    fn plugin_example(&self) {
        let Some(dir) = Self::plugins_dir().map(|d| d.join("hello")) else { return };
        let note = if dir.exists() {
            "The Hello example is already there.".to_string()
        } else {
            match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join("plugin.json"), plugins::EXAMPLE_JSON)) {
                Ok(()) => "Made the Hello example. Switch it on to try it.".to_string(),
                Err(e) => e.to_string(),
            }
        };
        self.plugins_reload();
        self.plugin_note(&note);
    }

    fn plugin_folder(&self) {
        let Some(dir) = Self::plugins_dir() else { return };
        if let Err(e) = std::fs::create_dir_all(&dir).map_err(|e| e.to_string()).and_then(|_| integrations::launch(&format!("\"{}\"", dir.display()))) {
            self.plugin_note(&e);
        }
    }

    // ---- what is set up, and what it has ----

    fn setup(st: &State) -> integrations::Setup {
        let c = &st.cfg;
        integrations::Setup {
            obs: c.obs_linked || st.obs_connected || !c.obs.password.is_empty(),
            discord: !c.discord.client_id.is_empty(),
            keylight: !c.keylight_host.is_empty(),
            ha: !c.ha.url.is_empty() && !c.ha.token.is_empty(),
            hue: !c.hue.user.is_empty(),
            screen: st.devs.iter().any(|d| d.is_display()),
            pages: st.dev().is_some_and(|d| d.caps.pages > 1),
        }
    }

    /// Lists the action categories that can work, with `category` (an index into `CATEGORIES`) chosen.
    fn fill_categories(&self, category: usize) {
        let cats = integrations::visible_categories(&Self::setup(&self.st.borrow()), category);
        let names: Vec<SharedString> = cats.iter().map(|&i| integrations::category(i).map_or("", |c| c.label).into()).collect();
        let position = cats.iter().position(|&i| i == category).unwrap_or(0);
        // A list is only replaced when it differs, so an open dropdown is not closed under the user.
        let changed = self.st.borrow().cats != cats;
        self.st.borrow_mut().cats = cats;
        let ui = self.ui();
        let b = ui.global::<Backend>();
        if changed {
            b.set_cat_names(ModelRc::from(Rc::new(VecModel::from(names))));
        }
        b.set_ed_cat(position as i32);
    }

    fn editor_category(&self, b: &Backend<'_>) -> Option<&'static integrations::Category> {
        let i = *self.st.borrow().cats.get(b.get_ed_cat().max(0) as usize)?;
        integrations::category(i)
    }

    /// The dropdowns of the selected slider and encoder.
    fn fill_controls(&self) {
        let (setup, slider, encoder) = {
            let st = self.st.borrow();
            let id = st.dev().map(|d| d.id.clone()).unwrap_or_default();
            let slider = st.sel_slider.map(|i| st.cfg.slider(&id, i).kind);
            let encoder = st.sel_encoder.map(|i| st.cfg.encoder(&id, i).kind);
            (Self::setup(&st), slider, encoder)
        };
        let ui = self.ui();
        let b = ui.global::<Backend>();
        // A choice made but not yet saved stays chosen when the lists are filled again.
        let chosen = |dirty: bool, ids: &[&'static str], at: i32, saved: String| match ids.get(at.max(0) as usize) {
            Some(id) if dirty => id.to_string(),
            _ => saved,
        };
        let slider = slider.map(|saved| chosen(b.get_sl_dirty(), &self.st.borrow().sl_ids, b.get_ed_sl_kind(), saved));
        let encoder = encoder.map(|saved| chosen(b.get_enc_dirty(), &self.st.borrow().enc_ids, b.get_ed_enc_kind(), saved));
        let names = |list: &[&integrations::SliderKind]| -> ModelRc<SharedString> {
            ModelRc::from(Rc::new(VecModel::from(list.iter().map(|k| k.label.into()).collect::<Vec<SharedString>>())))
        };
        if let Some(kind) = slider {
            let list = integrations::visible_controls(&integrations::slider_kinds(), &setup, &kind);
            let ids: Vec<&str> = list.iter().map(|k| k.id).collect();
            if self.st.borrow().sl_ids != ids {
                b.set_sl_kinds(names(&list));
            }
            b.set_ed_sl_kind(list.iter().position(|k| k.id == kind).unwrap_or(0) as i32);
            self.st.borrow_mut().sl_ids = list.iter().map(|k| k.id).collect();
        }
        if let Some(kind) = encoder {
            let list = integrations::visible_controls(&integrations::encoder_kinds(), &setup, &kind);
            let ids: Vec<&str> = list.iter().map(|k| k.id).collect();
            if self.st.borrow().enc_ids != ids {
                b.set_enc_kinds(names(&list));
            }
            b.set_ed_enc_kind(list.iter().position(|k| k.id == kind).unwrap_or(0) as i32);
            self.st.borrow_mut().enc_ids = list.iter().map(|k| k.id).collect();
        }
    }

    /// Something was set up or removed: list it (or not) without losing what is being edited.
    fn refresh_availability(&self) {
        let current = {
            let ui = self.ui();
            let at = ui.global::<Backend>().get_ed_cat().max(0) as usize;
            self.st.borrow().cats.get(at).copied().unwrap_or(0)
        };
        self.fill_categories(current);
        self.fill_controls();
    }

    /// The list under the action: what the integration says it has for this action.
    fn show_choices(&self) {
        let ui = self.ui();
        let b = ui.global::<Backend>();
        let kind = self.editor_kind(&b).map_or("", |k| k.id);
        let source = discovery::source_of(kind);
        let (list, note, sources) = {
            let st = self.st.borrow();
            let list = discovery::choices(&st.catalog, kind);
            let note = match source {
                None => String::new(),
                Some(s) if st.finding.contains(&s) => "Looking for devices...".to_string(),
                Some(s) => match st.find_errors.iter().find(|(k, _)| *k == s) {
                    Some((_, e)) => e.clone(),
                    None if list.is_empty() => "Nothing found yet. Choose Refresh, or type the name.".to_string(),
                    None => "Pick from the list, or type the name.".to_string(),
                },
            };
            (list, note, discovery::choices(&st.catalog, "obs.input"))
        };
        if self.st.borrow().pc_choices != list {
            let names: Vec<SharedString> = list.iter().map(|c| c.label.as_str().into()).collect();
            b.set_pc_choices(ModelRc::from(Rc::new(VecModel::from(names))));
            self.st.borrow_mut().pc_choices = list.clone();
        }
        let arg = b.get_ed_pc_arg();
        b.set_pc_choice_index(list.iter().position(|c| c.value == arg.as_str()).map_or(-1, |i| i as i32));
        b.set_pc_choice_note(note.into());
        b.set_pc_can_refresh(source.is_some());
        let inputs: Vec<SharedString> = sources.iter().map(|c| c.value.as_str().into()).collect();
        b.set_obs_inputs(ModelRc::from(Rc::new(VecModel::from(inputs))));
    }

    fn pc_choice_picked(&self, i: i32) {
        let Some(value) = self.st.borrow().pc_choices.get(i.max(0) as usize).map(|c| c.value.clone()) else { return };
        self.ui().global::<Backend>().set_ed_pc_arg(value.as_str().into());
        self.on_changed();
    }

    fn pc_refresh(&self) {
        let kind = {
            let ui = self.ui();
            self.editor_kind(&ui.global::<Backend>()).map_or("", |k| k.id)
        };
        if let Some(source) = discovery::source_of(kind) {
            self.discover(source);
        }
    }

    fn discover(&self, source: discovery::Source) {
        {
            let mut st = self.st.borrow_mut();
            if st.finding.contains(&source) {
                return;
            }
            st.finding.push(source);
            st.find_errors.retain(|(s, _)| *s != source);
        }
        let _ = self.jobs.send(Job::Discover(source));
        self.show_choices();
    }

    /// Asks everything that is already set up, once at start.
    fn discover_all(&self) {
        let setup = Self::setup(&self.st.borrow());
        for (on, source) in [(setup.obs, discovery::Source::Obs), (setup.ha, discovery::Source::HomeAssistant), (setup.hue, discovery::Source::Hue)] {
            if on {
                self.discover(source);
            }
        }
    }

    /// OBS answered: remember that, so its actions stay listed while it is closed.
    fn link_obs(&self) {
        {
            let mut st = self.st.borrow_mut();
            if st.cfg.obs_linked {
                return;
            }
            st.cfg.obs_linked = true;
            st.cfg.save();
        }
        self.refresh_availability();
    }

    fn discovered(&self, source: discovery::Source, found: discovery::Answer) {
        let status = {
            let mut st = self.st.borrow_mut();
            st.finding.retain(|s| *s != source);
            match found {
                Ok(c) => {
                    st.catalog.merge(source, c);
                    Ok(st.catalog.summary(source))
                }
                Err(e) => {
                    st.find_errors.push((source, e.clone()));
                    Err(e)
                }
            }
        };
        {
            let ui = self.ui();
            let b = ui.global::<Backend>();
            let ok = status.is_ok();
            let text: SharedString = match &status {
                Ok(s) => format!("Connected. Found {s}.").into(),
                Err(e) => e.as_str().into(),
            };
            match source {
                discovery::Source::Obs => {
                    self.st.borrow_mut().obs_connected = ok;
                    b.set_obs_connected(ok);
                    b.set_obs_status(text);
                }
                discovery::Source::HomeAssistant => {
                    b.set_ha_connected(ok);
                    b.set_ha_status(text);
                }
                discovery::Source::Hue => b.set_hue_status(text),
            }
        }
        if source == discovery::Source::Obs && status.is_ok() {
            self.link_obs();
        }
        self.show_choices();
        self.refresh_home();
    }

    // ---- credits ----

    fn show_avatar(&self, path: &std::path::Path) {
        if let Ok(image) = slint::Image::load_from_path(path) {
            let ui = self.ui();
            let b = ui.global::<Backend>();
            b.set_owner_avatar(image);
            b.set_has_owner_avatar(true);
        }
    }

    // ---- input test and calibration ----

    fn refresh_test(&self) {
        let ui = self.ui();
        let b = ui.global::<Backend>();
        if !b.get_test_open() {
            return;
        }
        let st = self.st.borrow();
        let decks: Vec<DeviceInfo> = st
            .devs
            .iter()
            .map(|d| DeviceInfo { name: st.cfg.display_name(&d.id, &d.caps.name).into(), detail: d.port.as_str().into(), selected: Some(&d.id) == st.test_dev.as_ref(), render: 0 })
            .collect();
        show_rows(b.get_test_decks(), decks, |model| b.set_test_decks(model));
        b.set_test_mutes(st.test_dev().is_some_and(|d| d.caps.mute));
        let Some(d) = st.test_dev() else {
            b.set_test_keys(ModelRc::default());
            b.set_test_encoders(ModelRc::default());
            b.set_test_sliders(ModelRc::default());
            return;
        };
        // Where they sit on the deck. Encoder buttons show with their encoder.
        let places = d.desc.positions();
        let keys: Vec<TestKey> = places
            .iter()
            .enumerate()
            .map(|(i, &(row, col))| TestKey { name: (i + 1).to_string().into(), row: row as i32, col: col as i32, down: d.down.get(i).copied().unwrap_or(false) })
            .collect();
        b.set_test_rows(places.iter().map(|p| p.0 as i32 + 1).max().unwrap_or(0));
        let buttons = d.encoder_buttons();
        let encoders: Vec<TestEncoder> = (0..d.desc.encoders.len())
            .map(|e| {
                let c = st.cfg.encoder_calib(&d.id, e);
                TestEncoder {
                    turned: d.turned.get(e).copied().unwrap_or(0),
                    down: buttons.get(e).copied().flatten().and_then(|k| d.down.get(k).copied()).unwrap_or(false),
                    low: c.min as f32,
                    high: c.max as f32,
                    log: c.log,
                }
            })
            .collect();
        let sliders: Vec<TestSlider> = d
            .sliders
            .iter()
            .enumerate()
            .map(|(s, raw)| {
                let c = st.cfg.slider_calib(&d.id, s);
                let t = st.cfg.travel.get(&(d.id.clone(), s)).copied().unwrap_or_default();
                let position = t.position(*raw);
                // What is sent across the whole travel of the pot, for the graph.
                let curve: Vec<f32> = (0..=32u16).map(|k| c.level(t.position((k as u32 * 1023 / 32) as u16))).collect();
                TestSlider {
                    raw: *raw as i32,
                    position,
                    level: c.level(position),
                    low: c.min as f32,
                    high: c.max as f32,
                    log: c.log,
                    min: t.min as i32,
                    max: t.max as i32,
                    bend: t.bend as f32,
                    curve: ModelRc::from(Rc::new(VecModel::from(curve))),
                    taught: t.taught.is_some(),
                    s_curve: t.s_curve,
                    step: st.teach.as_ref().filter(|(id, i, _)| *id == d.id && *i == s).map_or(-1, |(_, _, got)| got.len() as i32),
                }
            })
            .collect();
        show_rows(b.get_test_keys(), keys, |model| b.set_test_keys(model));
        show_rows(b.get_test_encoders(), encoders, |model| b.set_test_encoders(model));
        show_rows(b.get_test_sliders(), sliders, |model| b.set_test_sliders(model));
    }

    fn test_calibrate(&self, encoder: bool, index: i32, low: f32, high: f32, log: bool) {
        {
            let mut st = self.st.borrow_mut();
            let Some(id) = st.test_dev.clone() else { return };
            let c = calib::Calib::new(low.round().clamp(0.0, 100.0) as u8, high.round().clamp(0.0, 100.0) as u8, log);
            if encoder {
                st.cfg.set_encoder_calib(&id, index.max(0) as usize, c);
            } else {
                st.cfg.set_slider_calib(&id, index.max(0) as usize, c);
            }
            st.cfg.save();
        }
        self.refresh_test();
    }

    /// Where a slider's travel ends and how its response bends. `end`: 1 takes the reading now as the bottom,
    /// 2 as the top, 3 goes back to the plain readings, 0 only changes the bend.
    fn test_travel(&self, index: i32, end: i32, bend: f32) {
        {
            let mut st = self.st.borrow_mut();
            let Some((id, raw)) = st.test_dev().map(|d| (d.id.clone(), d.sliders.get(index.max(0) as usize).copied().unwrap_or(0))) else { return };
            let key = (id, index.max(0) as usize);
            let t = st.cfg.travel.get(&key).copied().unwrap_or_default();
            // Moving an end or the bend keeps the chosen shape.
            let shape = t.s_curve;
            let t = match end {
                1 => calib::Travel { s_curve: shape, ..calib::Travel::new(raw, t.max, t.bend as i32) },
                2 => calib::Travel { s_curve: shape, ..calib::Travel::new(t.min, raw, t.bend as i32) },
                3 => calib::Travel { s_curve: shape, ..calib::Travel::default() },
                4 => calib::Travel { s_curve: bend > 0.5, ..t },
                _ => calib::Travel { s_curve: shape, ..calib::Travel::new(t.min, t.max, bend.round() as i32) },
            };
            st.cfg.travel.insert(key, t);
            st.cfg.save();
        }
        self.refresh_test();
        self.refresh_sliders();
    }

    fn testing(&self) -> bool {
        self.ui().global::<Backend>().get_test_open()
    }

    /// Tells the deck being tested or learned to type nothing, where its firmware can.
    fn sync_mute(&self) {
        let st = self.st.borrow();
        let tested = st.test_dev.clone().filter(|_| self.testing());
        let learning = st.learn.as_ref().filter(|l| !l.done).map(|l| l.dev.clone());
        for d in &st.devs {
            let on = tested.as_ref() == Some(&d.id) || learning.as_ref() == Some(&d.id);
            let _ = self.cmd.send(Cmd::Mute { dev: d.id.clone(), on });
        }
    }

    /// Opens the test for one deck: the one with this id, else the one chosen on the Devices page.
    fn test_start(&self, id: Option<String>) {
        let id = id.or_else(|| {
            let st = self.st.borrow();
            st.devs.get(st.wiz_sel).map(|d| d.id.clone())
        });
        let Some(id) = id else { return self.toast("Choose a connected device to test.") };
        self.st.borrow_mut().test_dev = Some(id);
        self.ui().global::<Backend>().set_test_open(true);
        self.sync_mute();
        self.refresh_test();
    }

    fn test_pick(&self, i: i32) {
        let id = self.st.borrow().devs.get(i.max(0) as usize).map(|d| d.id.clone());
        if id.is_some() {
            self.st.borrow_mut().test_dev = id;
            self.sync_mute();
            self.refresh_test();
        }
    }

    fn test_close(&self) {
        self.ui().global::<Backend>().set_test_open(false);
        self.st.borrow_mut().test_dev = None;
        self.st.borrow_mut().teach = None;
        self.sync_mute();
    }

    // ---- the guided setup's own draft ----

    fn guided_start(&self, chip: i32) {
        self.guided_end(false);
        self.wiz_new(chip);
        let draft = self.st.borrow().designs.last().map(|d| d.id.clone());
        self.st.borrow_mut().guided_draft = draft;
        self.wiz_choice("clear", 0);
    }

    /// Leaves the guided setup. Its draft is thrown away unless it is to be kept.
    fn guided_end(&self, keep: bool) {
        self.ui().global::<Backend>().set_device_step(0);
        {
            let mut st = self.st.borrow_mut();
            let Some(id) = st.guided_draft.take().filter(|_| !keep) else { return };
            st.designs.retain(|d| d.id != id);
            st.cfg.designs.retain(|(i, _, _)| *i != id);
            st.forms.remove(&id);
            st.cfg.save();
            st.wiz_sel = 0;
        }
        self.wiz_show();
    }

    /// From the last step: test the board the setup was written to.
    fn guided_test(&self) {
        let Some((dev, _, _)) = self.wiz_write_plan() else {
            return self.toast("Plug in the board and write the setup to it first.");
        };
        self.guided_end(false);
        self.test_start(Some(dev));
    }

    /// Empties the chosen device in the window. The board changes only when it is written.
    fn wipe_device(&self) {
        self.wiz_choice("clear", 0);
        self.toast("Emptied here. The board keeps its setup until you write a new one.");
    }

    /// `what`: 0 starts teaching slider `index`, 1 takes the reading now as the next place, 2 gives up.
    fn test_teach(&self, index: i32, what: i32) {
        let s = index.max(0) as usize;
        let note = {
            let mut st = self.st.borrow_mut();
            let Some((id, raw)) = st.test_dev().map(|d| (d.id.clone(), d.sliders.get(s).copied().unwrap_or(0))) else { return };
            match what {
                0 => {
                    st.teach = Some((id, s, Vec::new()));
                    None
                }
                1 => {
                    let Some((_, _, got)) = st.teach.as_mut().filter(|(d, i, _)| *d == id && *i == s) else { return };
                    got.push(raw);
                    let got = got.clone();
                    if let Err(why) = calib::check_taught(&got) {
                        st.teach = Some((id, s, got[..got.len() - 1].to_vec()));
                        Some(format!("{why} Move the slider further and capture again."))
                    } else if let Ok(points) = <[u16; calib::POINTS]>::try_from(got) {
                        st.teach = None;
                        let s_curve = st.cfg.travel.get(&(id.clone(), s)).is_some_and(|t| t.s_curve);
                        st.cfg.travel.insert((id.clone(), s), calib::Travel { taught: Some(points), s_curve, ..calib::Travel::default() });
                        // The aim is an even response, so a logarithmic feel on top would undo it.
                        let c = st.cfg.slider_calib(&id, s);
                        st.cfg.set_slider_calib(&id, s, calib::Calib::new(c.min, c.max, false));
                        st.cfg.save();
                        Some("Taught. The response now follows the slider's position.".to_string())
                    } else {
                        None
                    }
                }
                _ => {
                    st.teach = None;
                    None
                }
            }
        };
        if let Some(n) = note {
            self.toast(&n);
        }
        self.refresh_test();
        self.refresh_sliders();
    }

    // ---- learning which button is which ----

    fn learn_start(&self, pins_too: bool) {
        if self.wiz_form(|f, _| f.to_descriptor().map(|d| (d, f.chip, f.can_learn_pins(), f.free_key_pins()))).is_none() {
            return self.toast("Pick a device first.");
        }
        let Some(Ok((desc, chip, can_pins, free))) = self.wiz_form(|f, _| f.to_descriptor().map(|d| (d, f.chip, f.can_learn_pins(), f.free_key_pins()))) else {
            return self.toast("Finish the setup first: something is not a valid pin.");
        };
        let total = desc.grid_keys();
        if total == 0 {
            return self.toast("Add some buttons first.");
        }
        let Some((dev, name, _)) = self.wiz_write_plan() else {
            return self.toast("Plug in the board this is for, with OpenDesk firmware, first.");
        };
        let Some(original) = self.st.borrow().devs.iter().find(|d| d.id == dev).map(|d| d.desc.clone()) else { return };
        let probe = if pins_too {
            if !can_pins {
                return self.toast("Finding pins works when every button has its own pin, in one group.");
            }
            // Every free pin becomes a button for a moment. Pins are only read, never driven.
            let mut p = desc.clone();
            let mut pins = free;
            pins.truncate(if chip == Chip::ProMicro { 18 } else { 29 });
            p.grid = (1, pins.len() as u8);
            p.keys = opendesk_device::descriptor::Keys::Direct(pins.clone());
            p.layout.clear();
            p.pages = 1;
            p.indicator = opendesk_device::descriptor::Indicator::None;
            let answer = rfd::MessageDialog::new()
                .set_title("Find the button pins")
                .set_description(format!("This writes a temporary setup to \"{name}\" so every free pin reports presses, then asks you to press each button. Continue?"))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if answer != rfd::MessageDialogResult::Yes {
                return;
            }
            let _ = self.cmd.send(Cmd::WriteDescriptor { dev: dev.clone(), desc: p });
            Some(pins)
        } else {
            if !self.st.borrow().devs.iter().any(|d| d.id == dev && d.desc.grid_keys() == total) {
                return self.toast("Write this setup to the board first, then learn the positions.");
            }
            None
        };
        self.st.borrow_mut().learn = Some(Learn { dev, probe, places: desc.positions(), got: Vec::new(), original, done: false });
        self.ui().global::<Backend>().set_learn_open(true);
        self.sync_mute();
        self.learn_show();
    }

    fn learn_show(&self) {
        let st = self.st.borrow();
        let Some(l) = &st.learn else { return };
        // Places are asked for row by row.
        let mut order: Vec<(u8, u8)> = l.places.clone();
        order.sort();
        let keys: Vec<LearnKey> = order
            .iter()
            .enumerate()
            .map(|(n, &(r, c))| {
                let state = match l.got.get(n) {
                    Some(Some(_)) => 2,
                    Some(None) => 3,
                    None if n == l.got.len() => 1,
                    None => 0,
                };
                LearnKey { row: r as i32, col: c as i32, number: n as i32 + 1, state }
            })
            .collect();
        let ui = self.ui();
        let b = ui.global::<Backend>();
        let skipped = l.got.iter().filter(|g| g.is_none()).count();
        let text = if !l.done {
            format!("Press the highlighted button on your deck ({} of {}).", l.got.len() + 1, order.len())
        } else if skipped == 0 {
            "All buttons learned. Write it to the board to keep it.".to_string()
        } else {
            format!("Finished, with {skipped} skipped. {}", if l.probe.is_some() { "Skipped buttons are left out." } else { "Skipped buttons keep a free place." })
        };
        b.set_learn_text(text.into());
        b.set_learn_done(l.done);
        show_rows(b.get_learn_keys(), keys, |model| b.set_learn_keys(model));
    }

    fn learn_note(&self, text: &str) {
        self.ui().global::<Backend>().set_learn_note(text.into());
    }

    /// A press while learning. True when it was taken for that.
    fn learn_press(&self, dev: &str, input: usize) -> bool {
        let note = {
            let mut st = self.st.borrow_mut();
            let Some(l) = st.learn.as_mut().filter(|l| l.dev == dev && !l.done) else { return false };
            let limit = l.probe.as_ref().map_or(l.places.len(), Vec::len);
            if input >= limit {
                "That is not one of the buttons being learned.".to_string()
            } else if let Some(n) = l.got.iter().position(|g| *g == Some(input)) {
                format!("That one is already number {}.", n + 1)
            } else {
                l.got.push(Some(input));
                String::new()
            }
        };
        self.learn_note(&note);
        self.learn_advance();
        true
    }

    fn learn_skip(&self) {
        if let Some(l) = self.st.borrow_mut().learn.as_mut().filter(|l| !l.done) {
            l.got.push(None);
        }
        self.learn_note("");
        self.learn_advance();
    }

    fn learn_undo(&self) {
        if let Some(l) = self.st.borrow_mut().learn.as_mut() {
            l.got.pop();
            l.done = false;
        }
        self.learn_note("");
        self.learn_show();
    }

    /// Once every place is answered, puts the result in the form. Nothing is written here: this runs from the
    /// message timer, where a dialog box must not be opened.
    fn learn_advance(&self) {
        let result = {
            let mut st = self.st.borrow_mut();
            let Some(l) = st.learn.as_mut() else { return };
            if !l.done && l.got.len() >= l.places.len() {
                l.done = true;
                let mut order = l.places.clone();
                order.sort();
                Some((order, l.got.clone(), l.probe.clone()))
            } else {
                None
            }
        };
        if let Some((order, got, probe)) = result {
            self.wiz_form(|f, _| match &probe {
                Some(pins) => {
                    let (found, places) = learn::found_pins(&order, &got, pins);
                    f.set_learned_pins(&found, &places);
                }
                None => f.layout = learn::mapped_layout(&order, &got),
            });
            self.wiz_show();
            self.sync_mute();
        }
        self.learn_show();
    }

    /// The "Write to board" button of the learning window.
    fn learn_write(&self) {
        if self.wiz_write() {
            self.st.borrow_mut().learn = None;
            self.ui().global::<Backend>().set_learn_open(false);
        }
    }

    fn learn_cancel(&self) {
        let learn = self.st.borrow_mut().learn.take();
        self.ui().global::<Backend>().set_learn_open(false);
        self.sync_mute();
        if let Some(l) = learn.filter(|l| l.probe.is_some()) {
            let _ = self.cmd.send(Cmd::WriteDescriptor { dev: l.dev, desc: l.original });
            self.toast("Putting the board's own setup back...");
        }
    }

    // ---- the keycap printout ----

    fn refresh_print_keys(&self) {
        let st = self.st.borrow();
        let ui = self.ui();
        let keys: Vec<PrintKey> = st.dev().map_or_else(Vec::new, |d| {
            (0..d.caps.keys)
                .map(|i| {
                    let (w, h) = st.cap_sizes.get(&i).copied().unwrap_or((1, 1));
                    PrintKey { name: d.input_name(i).into(), w: w as i32, h: h as i32 }
                })
                .collect()
        });
        ui.global::<Backend>().set_print_keys(ModelRc::from(Rc::new(VecModel::from(keys))));
    }

    fn print_cycle(&self, input: i32) {
        {
            let mut st = self.st.borrow_mut();
            let size = st.cap_sizes.entry(input.max(0) as usize).or_insert((1, 1));
            *size = match *size {
                (1, 1) => (2, 1),
                (2, 1) => (1, 2),
                (1, 2) => (2, 2),
                _ => (1, 1),
            };
        }
        self.refresh_print_keys();
    }

    fn keycap_labels(&self, all_pages: bool) -> Vec<printsheet::Label> {
        let st = self.st.borrow();
        let Some(d) = st.dev() else { return Vec::new() };
        let pages = if all_pages { 0..d.caps.pages.max(1) } else { d.page..d.page + 1 };
        let mut out = Vec::new();
        for page in pages {
            for input in 0..d.caps.keys {
                let slot = d.caps.slot_index(page, input);
                let action = d.draft.get(&slot).cloned().or_else(|| d.slots.get(slot).cloned()).unwrap_or_default();
                let pc = st.cfg.pc_action(&d.id, slot);
                let label = st.cfg.label(&d.id, slot).trim().to_string();
                let icon = match st.cfg.icon(&d.id, slot) {
                    Some(s) if s.name == "none" => None,
                    Some(s) => Some(s.clone()),
                    None => self.default_icon(&action, &pc, &discord::State::default()),
                };
                if action == Action::None && label.is_empty() && icon.is_none() {
                    continue;
                }
                let text = if label.is_empty() { keys::summary(&self.table, &action, &pc).0 } else { label };
                let (w, h) = st.cap_sizes.get(&input).copied().unwrap_or((1, 1));
                out.push(printsheet::Label { place: format!("Page {}, {}", page + 1, d.input_name(input)), text, icon, w, h });
            }
        }
        out
    }

    fn print_make(&self, width: &str, height: &str, gap: &str, colour: bool, all_pages: bool) {
        let say = |m: &str| self.ui().global::<Backend>().set_print_message(m.into());
        let cap = match printsheet::Cap::parse(width, height, gap) {
            Ok(c) => c,
            Err(e) => return say(&e),
        };
        let labels = self.keycap_labels(all_pages);
        if labels.is_empty() {
            return say("There is nothing to print: no key has an action, label or icon.");
        }
        let Some(path) = config::path().map(|p| p.with_file_name("keycaps.html")) else { return say("No folder to write to.") };
        let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&path, printsheet::page(&labels, cap, colour)));
        match written.map_err(|e| e.to_string()).and_then(|_| integrations::launch(&format!("\"{}\"", path.display()))) {
            Ok(()) => say(&format!("Opened {} labels in your browser. Print them at 100%.", labels.len())),
            Err(e) => say(&e),
        }
    }

    // ---- home ----

    /// What a Media Display's first screen is showing now, drawn as the deck draws it.
    fn screen_picture(&self, st: &State, d: &Dev) -> Option<slint::Image> {
        let pages = st.cfg.pages(&d.id);
        let metrics = st.metrics.lock().map(|m| m.clone()).unwrap_or_default();
        let info = display::Info { metrics: &metrics, discord: &st.discord, obs_connected: st.obs_connected, recording: st.recording, blink: blink_now(), clock: chrono::Local::now().format("%H:%M").to_string() };
        let (cols, rows) = d.caps.screen_cells(0);
        if cols == 0 || rows == 0 {
            return None;
        }
        let nav = st.cfg.screen_mode(&d.id, 0, pages.len()).nav(d.nav, pages.len());
        let content = display::render(&nav, &pages, &info, cols, rows);
        let style = match d.desc.screens().first() {
            Some(opendesk_device::descriptor::Screen::CharI2c { .. }) | Some(opendesk_device::descriptor::Screen::CharParallel { .. }) => screenview::Style::Lcd,
            _ => screenview::Style::Oled,
        };
        let f = screenview::frame(&content, cols, style);
        let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(f.w as u32, f.h as u32);
        buf.make_mut_bytes().copy_from_slice(&screenview::rgba(&f, style));
        Some(slint::Image::from_rgba8(buf))
    }

    /// Turns one knob in the Home previews without drawing the whole page again.
    fn turn_home_knob(&self, id: &str, e: usize) {
        let st = self.st.borrow();
        let Some((pos, d)) = st.devs.iter().enumerate().find(|(_, d)| d.id == id) else { return };
        let ui = self.ui();
        let decks = ui.global::<Backend>().get_decks();
        if let Some(art) = decks.row_data(pos) {
            if e < art.knobs.row_count() {
                art.knobs.set_row_data(e, knob_angle(d.turned.get(e).copied().unwrap_or(0)));
            }
        }
    }

    fn refresh_home(&self) {
        let st = self.st.borrow();
        self.refresh_home_with(&st);
    }

    fn refresh_home_with(&self, st: &State) {
        let ui = self.ui();
        let b = ui.global::<Backend>();
        let setup = Self::setup(st);
        let found = |s: discovery::Source, fallback: &str| -> String {
            let text = st.catalog.summary(s);
            if st.finding.contains(&s) {
                "Looking...".to_string()
            } else if let Some((_, e)) = st.find_errors.iter().find(|(k, _)| *k == s) {
                e.clone()
            } else if text.starts_with("0 ") {
                fallback.to_string()
            } else {
                text
            }
        };
        let failed = |s: discovery::Source| st.find_errors.iter().any(|(k, _)| *k == s);
        // state: 0 not set up, 1 working, 2 needs attention
        let status = |name: &str, on: bool, ok: bool, detail: String, tab: i32| StatusInfo {
            name: name.into(),
            detail: if on { detail.into() } else { "Not set up".into() },
            state: if !on { 0 } else if ok { 1 } else { 2 },
            tab,
        };
        let integrations = vec![
            status("OBS Studio", setup.obs, st.obs_connected, found(discovery::Source::Obs, if st.obs_connected { "Connected" } else { "Not running" }), 0),
            status("Discord", setup.discord, st.discord.connected, st.discord.status.clone(), 1),
            status("Elgato Key Light", setup.keylight, true, st.cfg.keylight_host.clone(), 2),
            status("Home Assistant", setup.ha, !failed(discovery::Source::HomeAssistant), found(discovery::Source::HomeAssistant, "Set up"), 3),
            status("Philips Hue", setup.hue, !failed(discovery::Source::Hue), found(discovery::Source::Hue, "Paired"), 4),
        ];
        // Only what is working is shown; anything set up but not answering is listed as needing attention.
        let decks_card = StatusInfo {
            name: match st.devs.len() {
                0 => "No decks".into(),
                1 => "1 deck".into(),
                n => format!("{n} decks").into(),
            },
            detail: if st.devs.is_empty() { "Plug one in".into() } else { st.devs.iter().map(|d| st.cfg.display_name(&d.id, &d.caps.name)).collect::<Vec<_>>().join(", ").into() },
            state: if st.devs.is_empty() { 2 } else { 1 },
            tab: -1,
        };
        let mut notes: Vec<SharedString> = integrations.iter().filter(|s| s.state == 2).map(|s| format!("{} is not answering: {}", s.name, s.detail).into()).collect();
        for d in &st.devs {
            let name = st.cfg.display_name(&d.id, &d.caps.name);
            if d.caps.protocol >= 2 && !flasher::firmware_is_current(&d.caps.fw) {
                notes.push(format!("{name} has older firmware. You can update it on the Devices page.").into());
            }
            if !d.draft_orig.is_empty() {
                notes.push(format!("{name} has changes that are not saved to it yet (Keys page, Save all).").into());
            }
        }
        if !st.setup_boards.is_empty() && st.style.is_none() {
            notes.push("A board is still on the setup firmware. Choose Create New + on the Devices page to finish or put it back.".into());
        }
        if !st.designs.is_empty() {
            notes.push(format!("{} unfinished device draft(s) on the Devices page.", st.designs.len()).into());
        }
        if let Some(r) = &st.update {
            notes.insert(0, format!("OpenDesk {} is available. Update it under Options, About.", r.version).into());
        }
        let statuses: Vec<StatusInfo> = std::iter::once(decks_card).chain(integrations.into_iter().filter(|s| s.state == 1)).collect();
        show_rows(b.get_statuses(), statuses, |model| b.set_statuses(model));
        show_rows(b.get_notes(), notes, |model| b.set_notes(model));

        let decks: Vec<DeckArt> = st
            .devs
            .iter()
            .enumerate()
            .map(|(index, d)| {
                let (rows, cols) = d.desc.grid;
                let keys: Vec<KeyInfo> = (0..d.desc.grid_keys()).map(|i| self.tile(st, d, i, String::new())).collect();
                let count = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
                let mut parts = Vec::new();
                if !keys.is_empty() {
                    parts.push(count(keys.len(), "key"));
                }
                if !d.desc.encoders.is_empty() {
                    parts.push(count(d.desc.encoders.len(), "encoder"));
                }
                if !d.sliders.is_empty() {
                    parts.push(count(d.sliders.len(), "slider"));
                }
                if d.desc.screen.is_some() {
                    parts.push("screen".to_string());
                }
                let picture = if d.is_display() { self.screen_picture(st, d) } else { None };
                DeckArt {
                    has_picture: picture.is_some(),
                    picture: picture.unwrap_or_default(),
                    index: index as i32,
                    name: st.cfg.display_name(&d.id, &d.caps.name).into(),
                    detail: parts.join(", ").into(),
                    port: d.port.as_str().into(),
                    rows: rows as i32,
                    cols: cols as i32,
                    keys: ModelRc::from(Rc::new(VecModel::from(keys))),
                    encoders: d.desc.encoders.len() as i32,
                    knobs: ModelRc::from(Rc::new(VecModel::from((0..d.desc.encoders.len()).map(|e| knob_angle(d.turned.get(e).copied().unwrap_or(0))).collect::<Vec<f32>>()))),
                    sliders: ModelRc::from(Rc::new(VecModel::from(d.sliders.iter().map(|v| *v as f32 / 1023.0).collect::<Vec<f32>>()))),
                    screen: d.desc.screen.is_some(),
                    render: prefab::render_for(d.caps.model, d.caps.chip_kind()) as i32,
                }
            })
            .collect();
        show_rows(b.get_decks(), decks, |model| b.set_decks(model));
    }

    // ---- the editor ----

    fn load_editor(&self) {
        let st = self.st.borrow();
        let ui = self.ui();
        let b = ui.global::<Backend>();
        let (Some(dev), Some(input)) = (st.dev(), st.sel) else {
            b.set_selected(-1);
            return;
        };
        let slot = dev.slot(input);
        b.set_ed_ctrl(false);
        b.set_ed_shift(false);
        b.set_ed_alt(false);
        b.set_ed_win(false);
        b.set_ed_key_index(0);
        b.set_ed_media_index(0);
        b.set_ed_page_index(0);
        b.set_ed_text(SharedString::new());
        let pc = st.cfg.pc_action(&dev.id, slot);
        b.set_ed_pc_arg(pc.arg.as_str().into());
        match dev.action(input) {
            Action::None => b.set_ed_type(0),
            Action::Key { mods, code } => {
                b.set_ed_type(1);
                b.set_ed_ctrl(mods & MOD_CTRL != 0);
                b.set_ed_shift(mods & MOD_SHIFT != 0);
                b.set_ed_alt(mods & MOD_ALT != 0);
                b.set_ed_win(mods & MOD_WIN != 0);
                b.set_ed_key_index(self.table.iter().position(|(_, c)| *c == code).unwrap_or(0) as i32);
            }
            Action::Media(c) => {
                b.set_ed_type(2);
                b.set_ed_media_index(keys::MEDIA.iter().position(|(_, m)| *m == c).unwrap_or(0) as i32);
            }
            Action::Text(t) => {
                b.set_ed_type(3);
                b.set_ed_text(t.as_str().into());
            }
            Action::App => b.set_ed_type(4),
            Action::Page(c) => {
                b.set_ed_type(5);
                b.set_ed_page_index(match c {
                    PAGE_NEXT => 0,
                    PAGE_PREV => 1,
                    n => n.saturating_sub(PAGE_GOTO) as i32 + 2,
                });
            }
        }
        let category = integrations::category_index(b.get_ed_type(), &pc.kind);
        b.set_ed_label(st.cfg.label(&dev.id, slot).into());
        let stored_icon = st.cfg.icon(&dev.id, slot).cloned();
        b.set_dirty(false);
        b.set_message(SharedString::new());
        drop(st);
        // The dropdown shows where the action lives; the list under it shows the actions of that category.
        self.fill_categories(category);
        Self::show_kinds(&b, integrations::category(category).map_or("", |c| c.group));
        b.set_ed_pc_index(integrations::index_in_group(&pc.kind) as i32);
        drop(ui);
        self.st.borrow_mut().ed_icon = stored_icon;
        self.refresh_icon_props();
        self.update_derived();
    }

    fn editor_mods(&self) -> u8 {
        let ui = self.ui();
        let b = ui.global::<Backend>();
        (if b.get_ed_ctrl() { MOD_CTRL } else { 0 })
            | (if b.get_ed_shift() { MOD_SHIFT } else { 0 })
            | (if b.get_ed_alt() { MOD_ALT } else { 0 })
            | (if b.get_ed_win() { MOD_WIN } else { 0 })
    }

    fn editor_action(&self) -> Action {
        let ui = self.ui();
        let b = ui.global::<Backend>();
        match b.get_ed_type() {
            1 => {
                let code = self.table.get(b.get_ed_key_index().max(0) as usize).map_or(0, |(_, c)| *c);
                Action::Key { mods: self.editor_mods(), code }
            }
            2 => Action::Media(keys::MEDIA.get(b.get_ed_media_index().max(0) as usize).map_or(0, |(_, c)| *c)),
            3 => Action::Text(b.get_ed_text().to_string()),
            4 => Action::App,
            5 => Action::Page(match b.get_ed_page_index().max(0) {
                0 => PAGE_NEXT,
                1 => PAGE_PREV,
                n => PAGE_GOTO + (n - 2) as u16,
            }),
            _ => Action::None,
        }
    }

    /// Shortcut preview and the argument box hint, which follow the editor controls.
    fn update_derived(&self) {
        let a = self.editor_action();
        let text = match &a {
            Action::Key { mods, code } => keys::shortcut_text(&self.table, *mods, *code),
            _ => String::new(),
        };
        let ui = self.ui();
        let b = ui.global::<Backend>();
        b.set_preview(text.into());
        let hint = self.editor_kind(&b).map_or("", |k| k.hint);
        b.set_pc_hint(hint.into());
        drop(ui);
        self.show_choices();
    }

    /// Lists the actions of one category in the dropdown under it. Categories without a list show nothing.
    fn show_kinds(b: &Backend<'_>, group: &str) {
        let labels: Vec<SharedString> = integrations::kinds_in(group).iter().map(|k| k.label.into()).collect();
        b.set_pc_kinds(ModelRc::from(Rc::new(VecModel::from(labels))));
    }

    /// The PC action the editor has selected, when its category is one of this PC's actions.
    fn editor_kind(&self, b: &Backend<'_>) -> Option<&'static integrations::Kind> {
        let cat = self.editor_category(b)?;
        if cat.ty != 4 {
            return None;
        }
        integrations::kinds_in(cat.group).get(b.get_ed_pc_index().max(0) as usize).copied()
    }

    /// The user chose another entry in the action dropdown.
    fn on_category_picked(&self) {
        {
            let ui = self.ui();
            let b = ui.global::<Backend>();
            let Some(cat) = self.editor_category(&b) else { return };
            b.set_ed_type(cat.ty);
            Self::show_kinds(&b, cat.group);
            b.set_ed_pc_index(0);
            b.set_ed_pc_arg(SharedString::new());
        }
        self.on_changed();
    }

    fn on_changed(&self) {
        self.update_derived();
        self.ui().global::<Backend>().set_dirty(true);
        self.set_message("");
    }

    // ---- actions from the window ----

    fn select(&self, input: i32) {
        if input < 0 {
            return;
        }
        {
            let mut st = self.st.borrow_mut();
            st.sel = Some(input as usize);
            st.sel_slider = None;
            st.sel_encoder = None;
        }
        self.load_editor();
        self.refresh_ui();
    }

    // ---- encoders ----

    fn select_encoder(&self, i: i32) {
        {
            let mut st = self.st.borrow_mut();
            let n = st.dev().map_or(0, |d| d.desc.encoders.len());
            if i < 0 || i as usize >= n {
                return;
            }
            st.sel_encoder = Some(i as usize);
            st.sel = None;
            st.sel_slider = None;
        }
        self.load_encoder_editor();
        self.refresh_ui();
    }

    fn enc_details(kind: &str) -> (String, String, bool) {
        let hint = integrations::encoder_kinds().into_iter().find(|k| k.id == kind).map_or("", |k| k.hint).to_string();
        let note = match kind {
            "screen.page" => "Turning chooses the page on the deck's screen (a Media Display). If this deck has no screen, the first deck that has one is used.",
            "screen.option" => "Turning chooses an option on the current page of the screen. Use a key or the encoder's button with \"Screen: select / forward\" to run it.",
            "" => "While an encoder is not mapped here, its clockwise and counter-clockwise slots (select the E L and E R tiles) act as before.",
            _ => "The encoder's own clockwise and counter-clockwise slots still run too: leave them unassigned to avoid doing both.",
        }
        .to_string();
        (hint, note, integrations::is_volume_kind(kind))
    }

    fn load_encoder_editor(&self) {
        let st = self.st.borrow();
        let ui = self.ui();
        let b = ui.global::<Backend>();
        let (Some(d), Some(i)) = (st.dev(), st.sel_encoder) else {
            b.set_selected_encoder(-1);
            return;
        };
        let m = st.cfg.encoder(&d.id, i);
        let (hint, note, vol) = App::enc_details(&m.kind);
        b.set_selected_encoder(i as i32);
        b.set_ed_enc_arg(m.arg.as_str().into());
        b.set_ed_enc_step(m.step as i32);
        let cal = st.cfg.encoder_calib(&d.id, i);
        b.set_ed_enc_low(cal.min as f32);
        b.set_ed_enc_high(cal.max as f32);
        b.set_ed_enc_log(cal.log);
        b.set_enc_hint(hint.into());
        b.set_enc_note(note.into());
        b.set_enc_volume(vol);
        b.set_enc_dirty(false);
        b.set_enc_message(SharedString::new());
        drop(st);
        self.fill_controls();
    }

    fn encoder_changed(&self) {
        let ui = self.ui();
        let b = ui.global::<Backend>();
        let kind = self.st.borrow().enc_ids.get(b.get_ed_enc_kind().max(0) as usize).copied().unwrap_or("");
        let (hint, note, vol) = App::enc_details(kind);
        b.set_enc_hint(hint.into());
        b.set_enc_note(note.into());
        b.set_enc_volume(vol);
        b.set_enc_dirty(true);
        b.set_enc_message(SharedString::new());
    }

    fn encoder_save(&self) {
        let (kind, arg, step, cal) = {
            let ui = self.ui();
            let b = ui.global::<Backend>();
            let k = self.st.borrow().enc_ids.get(b.get_ed_enc_kind().max(0) as usize).copied();
            let cal = calib::Calib::new(b.get_ed_enc_low().round() as u8, b.get_ed_enc_high().round() as u8, b.get_ed_enc_log());
            (k.unwrap_or("").to_string(), b.get_ed_enc_arg().to_string(), b.get_ed_enc_step().clamp(1, 25) as u8, cal)
        };
        let needs_arg = integrations::encoder_kinds().iter().any(|k| k.id == kind && !k.hint.is_empty() && !k.hint.starts_with("Optional"));
        if needs_arg && arg.trim().is_empty() {
            self.ui().global::<Backend>().set_enc_message("This needs a name. Fill in the box above.".into());
            return;
        }
        {
            let mut st = self.st.borrow_mut();
            let (Some(id), Some(i)) = (st.dev().map(|d| d.id.clone()), st.sel_encoder) else { return };
            // Calibration only means something for a volume; for anything else it is dropped.
            let cal = if integrations::is_volume_kind(&kind) { cal } else { calib::Calib::default() };
            st.cfg.set_encoder(&id, i, config::EncoderMap { kind, arg, step });
            st.cfg.set_encoder_calib(&id, i, cal);
            st.cfg.save();
        }
        let ui = self.ui();
        let b = ui.global::<Backend>();
        b.set_enc_dirty(false);
        b.set_enc_message("Saved.".into());
        drop(ui);
        self.refresh_ui();
    }

    /// A turn on an encoder that has a mapping. Returns false when it has none (the slots act as usual).
    fn encoder_turn(&self, dev_id: &str, e: usize, clicks: i32) -> bool {
        let map = self.st.borrow().cfg.encoder(dev_id, e);
        if map.kind.is_empty() {
            return false;
        }
        if display::encoder_screen_cmd(&map.kind, clicks).is_some() {
            // Screens move one step per click, immediately: it has to feel like a menu.
            for _ in 0..clicks.unsigned_abs().min(6) {
                if let Some(cmd) = display::encoder_screen_cmd(&map.kind, clicks) {
                    self.screen_apply(dev_id, cmd);
                }
            }
        } else if integrations::is_volume_kind(&map.kind) {
            *self.st.borrow_mut().enc_pending.entry((dev_id.to_string(), e)).or_insert(0) += clicks;
        }
        true
    }

    /// Sends the clicks turned on volume encoders since the last call. Called ten times a second.
    fn flush_encoders(&self) {
        let (pending, volume_tx): (Vec<((String, usize), i32)>, Sender<volume::Cmd>) = {
            let mut st = self.st.borrow_mut();
            if st.enc_pending.is_empty() {
                return;
            }
            (st.enc_pending.drain().collect(), st.volume.clone())
        };
        for ((dev, e), clicks) in pending {
            let (m, calib) = {
                let st = self.st.borrow();
                (st.cfg.encoder(&dev, e), st.cfg.encoder_calib(&dev, e))
            };
            let delta = clicks as f32 * m.step as f32 / 100.0;
            if delta == 0.0 {
                continue;
            }
            match m.kind.as_str() {
                "volume.master" if calib.is_default() => drop(volume_tx.send(volume::Cmd::Step(delta))),
                "volume.master" => drop(volume_tx.send(volume::Cmd::Cal(delta, calib))),
                "obs.input" if !m.arg.trim().is_empty() => {
                    let _ = self.jobs.send(Job::ObsVolumeStep { input: m.arg.trim().to_string(), delta, calib });
                }
                "discord.output" => drop(self.jobs.send(Job::DiscordVolumeStep { output: true, delta, calib })),
                "discord.input" => drop(self.jobs.send(Job::DiscordVolumeStep { output: false, delta, calib })),
                k if k.starts_with(plugins::PREFIX) => {
                    let given = plugins::Given { arg: m.arg.clone(), delta: Some((delta * 100.0).round() as i32), ..Default::default() };
                    let _ = self.jobs.send(Job::Plugin { kind: m.kind.clone(), given });
                }
                _ => {}
            }
        }
    }

    // ---- screens ----

    /// The deck whose screen a command moves: this deck if it has an interactive screen, else the first that does.
    fn screen_target(&self, dev_id: &str) -> Option<String> {
        let st = self.st.borrow();
        if st.devs.iter().any(|d| d.id == dev_id && d.is_display()) {
            return Some(dev_id.to_string());
        }
        st.devs.iter().find(|d| d.is_display()).map(|d| d.id.clone())
    }

    /// Whether the screen of this Media Display is on a page whose own controls take the encoders (see
    /// `display::screen_takes_encoders`).
    fn screen_has_encoders(&self, dev_id: &str) -> bool {
        let st = self.st.borrow();
        let Some(d) = st.devs.iter().find(|d| d.id == dev_id).filter(|d| d.is_display()) else { return false };
        display::screen_takes_encoders(&st.cfg.pages(dev_id), d.nav.page)
    }

    /// Moves around on a screen (page, option, back, forward) and runs what "forward" selects.
    fn screen_apply(&self, from_dev: &str, cmd: display::ScreenCmd) {
        let Some(target) = self.screen_target(from_dev) else {
            return self.toast("No deck with an interactive screen is connected.");
        };
        let mut activate = None;
        let mut sound = None;
        {
            let mut st = self.st.borrow_mut();
            let pages = st.cfg.pages(&target);
            if let Some(d) = st.devs.iter_mut().find(|d| d.id == target) {
                d.nav.fix(&pages);
                let before = d.nav;
                let (act, page_changed) = d.nav.apply(cmd, &pages);
                activate = act.clone();
                if page_changed {
                    d.redraw = true;
                }
                // click for the next page, a falling "back" sound for the previous one, tick between options,
                // confirm when something runs, back for back; nothing when nothing happened.
                sound = match cmd {
                    display::ScreenCmd::Page(x) if page_changed => Some(if x < 0 { 4 } else { 1 }),
                    display::ScreenCmd::Option(_) if d.nav.option != before.option => Some(2),
                    display::ScreenCmd::Forward if act.is_some() => Some(3),
                    display::ScreenCmd::Back if before.option != 0 => Some(4),
                    _ => None,
                };
            }
        }
        if let Some(id) = sound.filter(|_| !self.st.borrow().cfg.sounds_off) {
            let _ = self.cmd.send(Cmd::Sound { dev: target.clone(), id });
        }
        if let Some(a) = activate {
            let _ = self.jobs.send(Job::Run { kind: a.kind, arg: a.arg });
        }
        self.tick_displays();
    }

    // ---- sliders ----

    fn select_slider(&self, i: i32) {
        {
            let mut st = self.st.borrow_mut();
            let n = st.dev().map_or(0, |d| d.sliders.len());
            if i < 0 || i as usize >= n {
                return;
            }
            st.sel_slider = Some(i as usize);
            st.sel = None;
            st.sel_encoder = None;
        }
        self.load_slider_editor();
        self.refresh_ui();
        self.refresh_sliders();
    }

    fn load_slider_editor(&self) {
        let st = self.st.borrow();
        let ui = self.ui();
        let b = ui.global::<Backend>();
        let (Some(d), Some(i)) = (st.dev(), st.sel_slider) else {
            b.set_selected_slider(-1);
            return;
        };
        let m = st.cfg.slider(&d.id, i);
        b.set_selected_slider(i as i32);
        b.set_ed_sl_arg(m.arg.as_str().into());
        let cal = st.cfg.slider_calib(&d.id, i);
        b.set_ed_sl_low(cal.min as f32);
        b.set_ed_sl_high(cal.max as f32);
        b.set_ed_sl_log(cal.log);
        b.set_sl_dirty(false);
        b.set_sl_message(SharedString::new());
        let hint = integrations::slider_kinds().into_iter().find(|k| k.id == m.kind).map_or("", |k| k.hint);
        b.set_sl_hint(hint.into());
        drop(st);
        self.fill_controls();
    }

    fn slider_changed(&self) {
        let ui = self.ui();
        let b = ui.global::<Backend>();
        let kind = self.st.borrow().sl_ids.get(b.get_ed_sl_kind().max(0) as usize).copied().unwrap_or("");
        let hint = integrations::slider_kinds().into_iter().find(|k| k.id == kind).map_or("", |k| k.hint);
        b.set_sl_hint(hint.into());
        b.set_sl_dirty(true);
        b.set_sl_message(SharedString::new());
    }

    fn slider_save(&self) {
        let (kind, arg, cal) = {
            let ui = self.ui();
            let b = ui.global::<Backend>();
            let k = self.st.borrow().sl_ids.get(b.get_ed_sl_kind().max(0) as usize).copied();
            let cal = calib::Calib::new(b.get_ed_sl_low().round() as u8, b.get_ed_sl_high().round() as u8, b.get_ed_sl_log());
            (k.unwrap_or("").to_string(), b.get_ed_sl_arg().to_string(), cal)
        };
        let needs_arg = integrations::slider_kinds().iter().any(|k| k.id == kind && !k.hint.is_empty() && !k.hint.starts_with("Optional"));
        if needs_arg && arg.trim().is_empty() {
            self.ui().global::<Backend>().set_sl_message("This needs a name. Fill in the box above.".into());
            return;
        }
        {
            let mut st = self.st.borrow_mut();
            let (Some(id), Some(i)) = (st.dev().map(|d| d.id.clone()), st.sel_slider) else { return };
            st.cfg.set_slider(&id, i, PcAction { kind: kind.clone(), arg });
            st.cfg.set_slider_calib(&id, i, if kind.is_empty() { calib::Calib::default() } else { cal });
            st.cfg.save();
        }
        let ui = self.ui();
        let b = ui.global::<Backend>();
        b.set_sl_dirty(false);
        b.set_sl_message("Saved.".into());
        drop(ui);
        self.refresh_sliders();
    }

    /// Sends the latest slider positions to what they control. Called ten times a second.
    fn flush_sliders(&self) {
        let (pending, st_volume, mappings): (Vec<((String, usize), u16)>, Sender<volume::Cmd>, Vec<(PcAction, calib::Calib, f32)>) = {
            let mut st = self.st.borrow_mut();
            if st.slider_pending.is_empty() {
                return;
            }
            let pending: Vec<_> = st.slider_pending.drain().collect();
            let mappings = pending
                .iter()
                .map(|((d, i), v)| (st.cfg.slider(d, *i), st.cfg.slider_calib(d, *i), st.cfg.travel.get(&(d.clone(), *i)).copied().unwrap_or_default().position(*v)))
                .collect();
            (pending, st.volume.clone(), mappings)
        };
        for (_, (m, calib, position)) in pending.into_iter().zip(mappings) {
            let level = calib.level(position);
            match m.kind.as_str() {
                "volume.master" => drop(st_volume.send(volume::Cmd::Set(level))),
                "obs.input" if !m.arg.trim().is_empty() => {
                    let _ = self.jobs.send(Job::ObsVolume { input: m.arg.trim().to_string(), mul: integrations::obs_mul(level) });
                }
                "discord.output" => drop(self.jobs.send(Job::DiscordVolume { output: true, level })),
                "discord.input" => drop(self.jobs.send(Job::DiscordVolume { output: false, level })),
                k if k.starts_with(plugins::PREFIX) => {
                    let given = plugins::Given { arg: m.arg.clone(), value: Some((level * 100.0).round() as i32), ..Default::default() };
                    let _ = self.jobs.send(Job::Plugin { kind: m.kind.clone(), given });
                }
                _ => {}
            }
        }
    }

    fn select_device(&self, i: i32) {
        {
            let mut st = self.st.borrow_mut();
            if i < 0 || i as usize >= st.devs.len() {
                return;
            }
            st.cur = i as usize;
            st.sel = None;
        }
        self.refresh_ui();
    }

    fn select_page(&self, p: i32) {
        let dev_id = {
            let mut st = self.st.borrow_mut();
            let cur = st.cur;
            let Some(d) = st.devs.get_mut(cur) else { return };
            if p < 0 || p as usize >= d.caps.pages {
                return;
            }
            d.page = p as usize;
            d.id.clone()
        };
        let _ = self.cmd.send(Cmd::SetPage { dev: dev_id, page: p as usize });
        self.load_editor();
        self.refresh_ui();
    }

    fn rename_device(&self, i: i32, name: &str) {
        {
            let mut st = self.st.borrow_mut();
            let Some(id) = st.devs.get(i.max(0) as usize).map(|d| d.id.clone()) else { return };
            if name.trim().is_empty() {
                st.cfg.names.remove(&id);
            } else {
                st.cfg.names.insert(id, name.trim().to_string());
            }
            st.cfg.save();
        }
        self.refresh_ui();
    }

    fn save(&self) {
        let (dev_id, slot, limit) = {
            let st = self.st.borrow();
            let (Some(d), Some(input)) = (st.dev(), st.sel) else { return };
            (d.id.clone(), d.slot(input), max_text(d.caps.slot_size))
        };
        let action = self.editor_action();
        let (label, pc) = {
            let ui = self.ui();
            let b = ui.global::<Backend>();
            let kind = self.editor_kind(&b);
            (
                b.get_ed_label().to_string(),
                PcAction { kind: kind.map_or(String::new(), |k| k.id.to_string()), arg: b.get_ed_pc_arg().to_string() },
            )
        };
        match &action {
            Action::Key { code: 0, .. } => return self.set_message("Pick a key first."),
            Action::Text(t) if t.chars().count() > limit => {
                self.set_message(&format!("Text is limited to {limit} characters on this deck; the rest will be cut."));
            }
            Action::App => {
                let needs_arg = integrations::kind(&pc.kind).is_some_and(|k| k.needs_arg());
                if needs_arg && pc.arg.trim().is_empty() {
                    return self.set_message("This action needs a value. Fill in the box above.");
                }
            }
            _ => {}
        }
        {
            let mut st = self.st.borrow_mut();
            // Remember how the key looked before the first edit, so Discard can put it back.
            let orig = (st.cfg.label(&dev_id, slot).to_string(), st.cfg.icon(&dev_id, slot).cloned(), st.cfg.pc_action(&dev_id, slot));
            st.cfg.set_label(&dev_id, slot, &label);
            let spec = st.ed_icon.clone();
            st.cfg.set_icon(&dev_id, slot, spec);
            if action == Action::App {
                st.cfg.set_pc(&dev_id, slot, pc);
            }
            st.cfg.save();
            let cur = st.cur;
            if let Some(d) = st.devs.get_mut(cur) {
                d.draft_orig.entry(slot).or_insert(orig);
                if d.slots.get(slot) == Some(&action) {
                    d.draft.remove(&slot);
                } else {
                    d.draft.insert(slot, action);
                }
            }
        }
        self.ui().global::<Backend>().set_dirty(false);
        self.set_message("Added to your changes. Choose Save all to write them to the deck.");
        self.refresh_ui();
    }

    /// Writes every change made since the last save to the deck in one go.
    fn save_all(&self) {
        let (dev_id, writes) = {
            let mut st = self.st.borrow_mut();
            let cur = st.cur;
            let Some(d) = st.devs.get_mut(cur) else { return };
            let mut writes: Vec<(usize, Action)> = d.draft.drain().collect();
            writes.sort_by_key(|(s, _)| *s);
            for (s, a) in &writes {
                d.pending.insert(*s, a.clone());
            }
            d.draft_orig.clear();
            (d.id.clone(), writes)
        };
        if writes.is_empty() {
            self.refresh_ui();
            return self.toast("Saved");
        }
        {
            let mut st = self.st.borrow_mut();
            st.quiet_saves = writes.len();
            st.quiet_done = format!("Saved {} change{} to the deck", writes.len(), if writes.len() == 1 { "" } else { "s" });
        }
        for (slot, action) in writes {
            let _ = self.cmd.send(Cmd::Write { dev: dev_id.clone(), slot, action });
        }
        self.refresh_ui();
        self.load_editor();
        self.toast("Saving to the deck...");
    }

    /// Throws away the changes made since the last save and restores the labels, icons and actions as they were.
    fn discard_changes(&self) {
        {
            let mut st = self.st.borrow_mut();
            let cur = st.cur;
            let Some(d) = st.devs.get_mut(cur) else { return };
            let id = d.id.clone();
            let orig: Vec<_> = d.draft_orig.drain().collect();
            d.draft.clear();
            for (slot, (label, icon, pc)) in orig {
                st.cfg.set_label(&id, slot, &label);
                st.cfg.set_icon(&id, slot, icon);
                st.cfg.set_pc(&id, slot, pc);
            }
            st.cfg.save();
        }
        self.refresh_ui();
        self.load_editor();
        self.toast("Changes discarded");
    }

    /// Clears the action of every key, encoder turn and page on the selected deck.
    fn unmap_all(&self) {
        let (dev, name, writes) = {
            let st = self.st.borrow();
            let Some(d) = st.dev() else { return };
            let writes: Vec<usize> = d.slots.iter().enumerate().filter(|(_, a)| **a != Action::None).map(|(i, _)| i).collect();
            (d.id.clone(), st.cfg.display_name(&d.id, &d.caps.name), writes)
        };
        if writes.is_empty() {
            return self.toast("Every key on this deck is already unmapped.");
        }
        let answer = rfd::MessageDialog::new()
            .set_title("Unmap all keys")
            .set_description(format!("Remove the action from all {} mapped keys on \"{name}\", on every page? Labels are kept.", writes.len()))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if answer != rfd::MessageDialogResult::Yes {
            return;
        }
        {
            let mut st = self.st.borrow_mut();
            st.quiet_saves = writes.len();
            st.quiet_done = "Keys unmapped".into();
            let cur = st.cur;
            if let Some(d) = st.devs.get_mut(cur) {
                d.draft.clear();
                for &s in &writes {
                    d.pending.insert(s, Action::None);
                }
            }
        }
        for slot in writes {
            let _ = self.cmd.send(Cmd::Write { dev: dev.clone(), slot, action: Action::None });
        }
        self.toast("Unmapping keys...");
    }

    /// Restores the factory key map (F13 to F24 and media keys). The wiring setup is not touched.
    fn reset_defaults(&self) {
        let (dev, name) = {
            let st = self.st.borrow();
            let Some(d) = st.dev() else { return };
            (d.id.clone(), st.cfg.display_name(&d.id, &d.caps.name))
        };
        let answer = rfd::MessageDialog::new()
            .set_title("Reset to defaults")
            .set_description(format!("Replace every key on \"{name}\" with the factory map (F13 to F24 and media keys)? The wiring setup is kept."))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if answer == rfd::MessageDialogResult::Yes {
            if let Some(d) = self.st.borrow_mut().dev_mut() {
                d.draft.clear();
            }
            let _ = self.cmd.send(Cmd::Reset(dev));
            self.set_message("Restoring the default key map...");
        }
    }

    fn capture(&self, text: &str, ctrl: bool, shift: bool, alt: bool, meta: bool) {
        if let keys::Captured::Key { code, shift: needs_shift } = keys::capture(text, ctrl) {
            let Some(idx) = self.table.iter().position(|(_, c)| *c == code) else { return };
            let ui = self.ui();
            let b = ui.global::<Backend>();
            b.set_ed_key_index(idx as i32);
            b.set_ed_ctrl(ctrl);
            b.set_ed_shift(shift || needs_shift);
            b.set_ed_alt(alt);
            b.set_ed_win(meta);
            drop(ui);
            self.on_changed();
        }
    }

    fn obs_apply(&self) {
        let (host, port, password) = {
            let ui = self.ui();
            let b = ui.global::<Backend>();
            (b.get_obs_host().to_string(), b.get_obs_port().to_string(), b.get_obs_password().to_string())
        };
        let settings = {
            let mut st = self.st.borrow_mut();
            st.cfg.obs.host = if host.trim().is_empty() { "localhost".into() } else { host.trim().to_string() };
            st.cfg.obs.port = port.trim().parse().unwrap_or(4455);
            st.cfg.obs.password = password;
            st.cfg.save();
            st.cfg.obs.clone()
        };
        let ui = self.ui();
        let b = ui.global::<Backend>();
        b.set_obs_host(settings.host.as_str().into());
        b.set_obs_port(settings.port.to_string().into());
        b.set_obs_status("Connecting...".into());
        drop(ui);
        let _ = self.jobs.send(Job::Settings(settings));
        let _ = self.jobs.send(Job::TestObs);
        self.discover(discovery::Source::Obs);
    }

    fn discord_apply(&self) {
        let (id, secret) = {
            let ui = self.ui();
            let b = ui.global::<Backend>();
            (b.get_discord_client_id().trim().to_string(), b.get_discord_secret().trim().to_string())
        };
        if id.is_empty() || secret.is_empty() {
            self.toast("Enter the Client ID and Client Secret from your Discord application.");
            return;
        }
        let settings = discord::Settings { client_id: id, client_secret: secret };
        {
            let mut st = self.st.borrow_mut();
            st.cfg.discord = settings.clone();
            st.cfg.save();
        }
        self.ui().global::<Backend>().set_discord_status("Connecting...".into());
        let _ = self.jobs.send(Job::DiscordConfigure(settings));
        self.refresh_availability();
    }

    /// Saves where the lights and the home are, and tells the runner.
    fn smart_apply(&self) {
        let settings = {
            let ui = self.ui();
            let b = ui.global::<Backend>();
            integrations::SmartSettings {
                keylight_host: b.get_keylight_host().trim().to_string(),
                ha: homeassistant::Settings { url: b.get_ha_url().trim().to_string(), token: b.get_ha_token().trim().to_string() },
                // The user belongs to the pairing, so a changed address keeps it until the next Pair.
                hue: hue::Settings { ip: b.get_hue_ip().trim().to_string(), user: self.st.borrow().cfg.hue.user.clone() },
            }
        };
        {
            let mut st = self.st.borrow_mut();
            st.cfg.keylight_host = settings.keylight_host.clone();
            st.cfg.ha = settings.ha.clone();
            st.cfg.hue = settings.hue.clone();
            st.cfg.save();
        }
        let _ = self.jobs.send(Job::Smart(settings));
        self.refresh_availability();
        self.refresh_home();
    }

    fn smart_settings(&self) -> integrations::SmartSettings {
        let st = self.st.borrow();
        integrations::SmartSettings { keylight_host: st.cfg.keylight_host.clone(), ha: st.cfg.ha.clone(), hue: st.cfg.hue.clone() }
    }

    fn ha_test(&self) {
        self.ui().global::<Backend>().set_ha_status("Testing...".into());
        let _ = self.jobs.send(Job::TestHomeAssistant);
    }

    fn hue_pair(&self) {
        self.ui().global::<Backend>().set_hue_status("Pairing...".into());
        let _ = self.jobs.send(Job::PairHue);
    }

    /// Shows a value an encoder just changed: on the deck's screen, on the monitor, or both, as the options say.
    /// With no deck that has a screen, the monitor is used unless the option is Off.
    fn show_value(&self, label: &str, level: f32) {
        let pct = (level.clamp(0.0, 1.0) * 100.0).round() as u8;
        let (mode, has_screen) = {
            let st = self.st.borrow();
            (st.cfg.value_feedback, st.devs.iter().any(|d| d.is_display()))
        };
        if mode == 3 {
            return;
        }
        let on_deck = has_screen && mode <= 1;
        let on_monitor = mode == 1 || mode == 2 || !has_screen;
        if on_deck {
            {
                let mut st = self.st.borrow_mut();
                for d in st.devs.iter_mut().filter(|d| d.is_display()) {
                    d.flash = Some((label.to_string(), pct, Instant::now() + Duration::from_millis(1400)));
                }
            }
            self.tick_displays();
        }
        if on_monitor {
            self.show_overlay(label, pct);
        }
    }

    /// The little value window on the monitor. It stays up for a moment and never takes the keyboard.
    fn show_overlay(&self, label: &str, pct: u8) {
        self.overlay.set_label(label.into());
        self.overlay.set_percent(pct as f32);
        let first = !self.overlay.window().is_visible();
        if self.overlay.show().is_err() {
            return;
        }
        if first {
            overlay_place(self.overlay.window());
        }
        let weak = self.overlay.as_weak();
        self.overlay_timer.start(TimerMode::SingleShot, Duration::from_millis(1400), move || {
            if let Some(o) = weak.upgrade() {
                let _ = o.hide();
            }
        });
    }

    /// Sends the chosen screen brightness to every connected deck that has a screen.
    fn apply_brightness(&self) {
        let st = self.st.borrow();
        let Some(pct) = st.cfg.screen_brightness else { return };
        let level = (pct.min(100) as u32 * 255 / 100) as u8;
        for d in st.devs.iter().filter(|d| d.desc.screen.is_some() && d.caps.protocol >= 2) {
            let _ = self.cmd.send(Cmd::Brightness { dev: d.id.clone(), level });
        }
    }

    /// The Options page: screen brightness and deck sounds.
    fn options_changed(&self) {
        {
            let ui = self.ui();
            let b = ui.global::<Backend>();
            let mut st = self.st.borrow_mut();
            st.cfg.screen_brightness = Some(b.get_opt_brightness().round().clamp(0.0, 100.0) as u8);
            st.cfg.sounds_off = !b.get_opt_sounds();
            st.cfg.value_feedback = b.get_opt_feedback().clamp(0, 3) as u8;
            st.cfg.save();
        }
        self.apply_brightness();
    }

    fn settings_changed(&self) {
        let (auto, hidden) = {
            let ui = self.ui();
            let b = ui.global::<Backend>();
            (b.get_autostart(), b.get_start_hidden())
        };
        {
            let mut st = self.st.borrow_mut();
            st.cfg.start_hidden = hidden;
            st.cfg.save();
        }
        if let Some(al) = auto_launch() {
            let r = if auto { al.enable() } else { al.disable() };
            if r.is_err() {
                self.toast("Could not change the startup setting.");
            }
        }
    }

    fn snapshots(&self) -> Vec<backup::DeviceSnapshot> {
        let st = self.st.borrow();
        st.devs
            .iter()
            .map(|d| backup::DeviceSnapshot {
                id: d.id.clone(),
                name: st.cfg.display_name(&d.id, &d.caps.name),
                protocol: d.caps.protocol,
                slot_size: d.caps.slot_size,
                keys: d.caps.keys,
                pages: d.caps.pages,
                encoders: d.caps.encoders,
                descriptor: if d.caps.protocol >= 2 { d.desc.to_bytes().ok() } else { None },
                slots: d.slots.clone(),
            })
            .collect()
    }

    fn export_config(&self) {
        // The pictures used as key icons go into the file too.
        let mut names: Vec<String> = self.st.borrow().cfg.icons.values().filter(|i| i.is_image()).map(|i| i.name.clone()).collect();
        names.sort();
        names.dedup();
        let images: Vec<(String, Vec<u8>)> = names.into_iter().filter_map(|n| icons::read_user_image(&n).map(|b| (n, b))).collect();
        let text = backup::export(&self.st.borrow().cfg, &self.snapshots(), &images);
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export OpenDesk configuration")
            .set_file_name(format!("opendesk-{}.opendesk", backup::today()))
            .add_filter("OpenDesk configuration", &["opendesk"])
            .save_file()
        else {
            return;
        };
        match std::fs::write(&path, text) {
            Ok(()) => self.toast(&format!("Exported to {}", path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()))),
            Err(e) => self.toast(&format!("Could not write the file: {e}")),
        }
    }

    fn import_config(&self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import OpenDesk configuration")
            .add_filter("OpenDesk configuration", &["opendesk"])
            .pick_file()
        else {
            return;
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => return self.toast(&format!("Could not read the file: {e}")),
        };
        let b = match backup::parse(&text) {
            Ok(b) => b,
            Err(e) => return self.toast(&e),
        };
        let connected: Vec<String> = self.st.borrow().devs.iter().map(|d| d.id.clone()).collect();
        let map: HashMap<String, String> = b
            .devices
            .iter()
            .filter_map(|d| backup::target_for(&d.id, b.devices.len(), &connected).map(|t| (d.id.clone(), t)))
            .collect();
        let key_count: usize = b.devices.iter().filter(|d| map.contains_key(&d.id)).map(|d| d.slots.len()).sum();
        let answer = rfd::MessageDialog::new()
            .set_title("Import configuration")
            .set_description(format!(
                "This replaces your labels, names and PC actions, and rewrites the keys of {} connected deck(s) ({} stored actions). Continue?",
                map.len(),
                key_count
            ))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if answer != rfd::MessageDialogResult::Yes {
            return;
        }

        for (name, bytes) in &b.images {
            if let Err(e) = icons::store_named(name, bytes) {
                self.toast(&format!("Skipped an image: {e}"));
            }
        }
        let retarget = |id: &String| map.get(id).cloned().unwrap_or_else(|| id.clone());
        let mut writes: Vec<(String, usize, Action)> = Vec::new();
        {
            let mut st = self.st.borrow_mut();
            for (id, n) in &b.cfg.names {
                st.cfg.names.insert(retarget(id), n.clone());
            }
            for ((id, slot), t) in &b.cfg.labels {
                st.cfg.labels.insert((retarget(id), *slot), t.clone());
            }
            for ((id, slot), a) in &b.cfg.pc {
                st.cfg.pc.insert((retarget(id), *slot), a.clone());
            }
            for ((id, idx), m) in &b.cfg.encoders {
                st.cfg.encoders.insert((retarget(id), *idx), m.clone());
            }
            for ((id, idx), a) in &b.cfg.sliders {
                st.cfg.sliders.insert((retarget(id), *idx), a.clone());
            }
            for ((id, slot), i) in &b.cfg.icons {
                st.cfg.icons.insert((retarget(id), *slot), i.clone());
            }
            st.cfg.obs.host = b.cfg.obs.host.clone();
            st.cfg.obs.port = b.cfg.obs.port;
            st.cfg.start_hidden = b.cfg.start_hidden;
            st.cfg.save();
            for fd in &b.devices {
                let Some(target) = map.get(&fd.id) else { continue };
                let Some(dev) = st.devs.iter_mut().find(|d| &d.id == target) else { continue };
                for (slot, action) in fd.slots.iter().enumerate() {
                    if slot < dev.slots.len() && dev.slots[slot] != *action {
                        dev.pending.insert(slot, action.clone());
                        writes.push((target.clone(), slot, action.clone()));
                    }
                }
            }
            st.quiet_saves = writes.len();
        }
        let n = writes.len();
        for (dev, slot, action) in writes {
            let _ = self.cmd.send(Cmd::Write { dev, slot, action });
        }
        self.refresh_ui();
        self.load_editor();
        self.toast(&if n > 0 { format!("Importing {n} keys...") } else { "Imported".to_string() });
    }

    // ---- Media Display ----

    /// Routes an input of a Media Display deck to its navigation. Returns true when it was used.
    /// `encoder_turn`: 0 for a key press, otherwise the turn direction times (encoder index + 1).
    fn display_input(&self, dev_id: &str, input: usize, encoder_turn: i32) -> bool {
        let mut activate = None;
        let used = {
            let mut st = self.st.borrow_mut();
            let pages = st.cfg.pages(dev_id);
            let Some(d) = st.devs.iter_mut().find(|d| d.id == dev_id) else { return false };
            if !d.is_display() || d.live_action(input) != Action::None {
                return false;
            }
            d.nav.fix(&pages);
            let before = d.nav.page;
            if encoder_turn != 0 {
                if encoder_turn.abs() == 1 {
                    d.nav.turn_page(encoder_turn, &pages);
                } else {
                    d.nav.turn_option(encoder_turn, &pages);
                }
                if d.nav.page != before {
                    d.redraw = true;
                }
                true
            } else if input == 0 {
                d.nav.back();
                true
            } else if input == 1 {
                activate = d.nav.forward(&pages);
                true
            } else {
                false
            }
        };
        if let Some(a) = activate {
            let _ = self.jobs.send(Job::Run { kind: a.kind, arg: a.arg });
        }
        if used {
            self.tick_displays();
        }
        used
    }

    /// Draws every Media Display deck's screen; only what changed is sent.
    fn tick_displays(&self) {
        let mut sends: Vec<(String, usize, Vec<display::Op>)> = Vec::new();
        {
            let mut st = self.st.borrow_mut();
            let metrics = st.metrics.lock().map(|m| m.clone()).unwrap_or_default();
            let discord = st.discord.clone();
            let obs = st.obs_connected;
            let (recording, blink) = (st.recording, blink_now());
            let clock = chrono::Local::now().format("%H:%M").to_string();
            let now = Instant::now();
            let State { devs, cfg, .. } = &mut *st;
            for d in devs.iter_mut().filter(|d| d.is_display()) {
                let pages = cfg.pages(&d.id);
                d.nav.fix(&pages);
                let info = display::Info { metrics: &metrics, discord: &discord, obs_connected: obs, recording, blink, clock: clock.clone() };
                // A value that just changed takes over the screen for a moment.
                let flash = d.flash.clone().filter(|(_, _, until)| *until > now);
                if flash.is_none() {
                    d.flash = None;
                }
                let screens = d.caps.screen_count().max(1);
                if d.shown.len() != screens {
                    d.shown = vec![Vec::new(); screens];
                    d.redraw = true;
                }
                if d.showing_flash != flash.is_some() {
                    d.showing_flash = flash.is_some();
                    d.redraw = true;
                }
                for n in 0..screens {
                    let (cols, rows) = d.caps.screen_cells(n);
                    let nav = cfg.screen_mode(&d.id, n, pages.len()).nav(d.nav, pages.len());
                    let next = match &flash {
                        Some((label, pct, _)) => display::value_rows(label, *pct, cols, rows),
                        None => display::render(&nav, &pages, &info, cols, rows),
                    };
                    let ops = display::diff(&d.shown[n], &next, cols, d.redraw);
                    if !ops.is_empty() {
                        sends.push((d.id.clone(), n, ops));
                    }
                    d.shown[n] = next;
                }
                d.redraw = false;
            }
        }
        for (dev, screen, ops) in sends {
            let _ = self.cmd.send(Cmd::Display { dev, screen, ops });
        }
        self.watch_recording();
        // The screens pictured on the Home page follow the real ones.
        if self.ui().global::<Backend>().get_page() == 4 && self.st.borrow().devs.iter().any(|d| d.is_display()) {
            self.refresh_home();
        }
        // The virtual screen on the Devices page keeps up with the clock and the meters.
        if self.ui().global::<Backend>().get_sp_available() {
            self.sp_preview();
        }
    }

    /// Follows the recording state only while a screen has a line that records.
    fn watch_recording(&self) {
        let wanted = {
            let st = self.st.borrow();
            let set_up = Self::setup(&st).obs;
            set_up
                && st.devs.iter().filter(|d| d.is_display()).any(|d| {
                    st.cfg.pages(&d.id).iter().any(|p| p.rows.iter().any(|w| matches!(w, display::Widget::Action { kind, .. } if kind == "obs.record")))
                })
        };
        if self.st.borrow().watching_recording != wanted {
            self.st.borrow_mut().watching_recording = wanted;
            let _ = self.jobs.send(Job::WatchRecording(wanted));
        }
    }

    // ---- Devices page (setup wizard) ----

    /// Entries on the Devices page: connected decks first, then designs.
    fn wiz_entry_count(&self, st: &State) -> usize {
        st.devs.len() + st.designs.len()
    }

    /// The form being edited and the chip it is for, creating the working copy on first use.
    fn wiz_form<R>(&self, f: impl FnOnce(&mut wizard::Form, &mut Vec<Design>) -> R) -> Option<R> {
        let mut st = self.st.borrow_mut();
        let n = self.wiz_entry_count(&st);
        if n == 0 {
            return None;
        }
        let sel = st.wiz_sel.min(n - 1);
        let (key, chip, desc) = if sel < st.devs.len() {
            let d = &st.devs[sel];
            if d.caps.protocol < 2 {
                return None;
            }
            (d.id.clone(), d.caps.chip_kind()?, d.desc.clone())
        } else {
            let ds = &st.designs[sel - st.devs.len()];
            let bytes = st.cfg.designs.iter().find(|(id, _, _)| *id == ds.id).map(|(_, _, b)| b.clone())?;
            (ds.id.clone(), ds.chip, Desc::from_bytes(&bytes).ok()?)
        };
        let State { forms, designs, .. } = &mut *st;
        let form = forms.entry(key).or_insert_with(|| wizard::Form::from_descriptor(&desc, chip));
        Some(f(form, designs))
    }

    fn wiz_note_for_unavailable(&self, st: &State) -> String {
        if self.wiz_entry_count(st) == 0 {
            return "No device yet. Plug in a deck running OpenDesk firmware, or choose Create New +.".into();
        }
        let sel = st.wiz_sel.min(self.wiz_entry_count(st) - 1);
        if let Some(d) = st.devs.get(sel) {
            if d.caps.protocol < 2 {
                return "This deck runs the original (v1) firmware, which has a fixed layout. Flash the v2 firmware from firmware/promicro or firmware/pico to configure it here.".into();
            }
            if d.caps.chip_kind().is_none() {
                return "This board's chip is not known to this version of OpenDesk.".into();
            }
        }
        "This device cannot be configured here.".into()
    }

    /// Redraws the whole Devices page from the selected entry.
    // ---- screen pages (Media Display) ----

    /// The connected Media Display selected on the Devices page, if that is what is selected.
    fn sp_dev(&self, st: &State) -> Option<String> {
        let n = self.wiz_entry_count(st);
        let sel = st.wiz_sel.min(n.saturating_sub(1));
        st.devs.get(sel).filter(|d| d.is_display()).map(|d| d.id.clone())
    }

    fn sp_show(&self) {
        let st = self.st.borrow();
        let ui = self.ui();
        let b = ui.global::<Backend>();
        let Some(dev) = self.sp_dev(&st) else {
            b.set_sp_available(false);
            return;
        };
        let pages = st.cfg.pages(&dev);
        let sel = st.sp_sel.min(pages.len().saturating_sub(1));
        let count = st.devs.iter().find(|d| d.id == dev).map_or(1, |d| d.caps.screen_count().max(1));
        let scr = st.sp_scr.min(count - 1);
        b.set_sp_screen_count(count as i32);
        b.set_sp_screen_names(ModelRc::from(Rc::new(VecModel::from((1..=count).map(|n| SharedString::from(format!("Screen {n}"))).collect::<Vec<_>>()))));
        b.set_sp_scr(scr as i32);
        match st.cfg.screen_mode(&dev, scr, pages.len()) {
            display::ScreenMode::Follow => {
                b.set_sp_follow(true);
                b.set_sp_fixed_page(0);
            }
            display::ScreenMode::Fixed(p) => {
                b.set_sp_follow(false);
                b.set_sp_fixed_page((p % pages.len().max(1)) as i32);
            }
        }
        b.set_sp_available(true);
        b.set_sp_sel(sel as i32);
        b.set_sp_kinds(ModelRc::from(Rc::new(VecModel::from(display::row_type_names().into_iter().map(SharedString::from).collect::<Vec<_>>()))));
        b.set_sp_pages(ModelRc::from(Rc::new(VecModel::from(pages.iter().map(|p| SharedString::from(p.name.as_str())).collect::<Vec<_>>()))));
        let page = &pages[sel];
        b.set_sp_name(page.name.as_str().into());
        let rows: Vec<SpRow> = page
            .rows
            .iter()
            .map(|w| {
                let arg = match w {
                    display::Widget::Action { arg, .. } => arg.as_str(),
                    _ => "",
                };
                let (monitor, metric, style) = match w {
                    display::Widget::Monitor { metric, style } => (true, metric.index() as i32, style.index() as i32),
                    _ => (false, 0, 0),
                };
                SpRow { kind: w.type_index() as i32, text: w.text().unwrap_or("").into(), has_text: w.text().is_some(), arg: arg.into(), hint: w.arg_hint().into(), monitor, metric, style }
            })
            .collect();
        b.set_sp_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
    }

    /// Changes the pages of the selected Media Display, saves them and redraws its screen. `rebuild` says whether
    /// the editor must be redrawn too (not while typing, or the box would lose the cursor).
    fn sp_edit(&self, rebuild: bool, f: impl FnOnce(&mut Vec<display::PageDef>, &mut usize)) {
        {
            let mut st = self.st.borrow_mut();
            let Some(dev) = self.sp_dev(&st) else { return };
            let mut pages = st.cfg.pages(&dev);
            let mut sel = st.sp_sel.min(pages.len().saturating_sub(1));
            f(&mut pages, &mut sel);
            if pages.is_empty() {
                pages = display::default_pages();
            }
            st.sp_sel = sel.min(pages.len() - 1);
            st.cfg.set_pages(&dev, pages);
            st.cfg.save();
            if let Some(d) = st.devs.iter_mut().find(|d| d.id == dev) {
                d.redraw = true;
            }
        }
        if rebuild {
            self.sp_show();
        }
        self.sp_preview();
        self.tick_displays();
    }

    /// Another screen of a device with several.
    fn sp_screen(&self, n: i32) {
        {
            let mut st = self.st.borrow_mut();
            st.sp_scr = n.max(0) as usize;
        }
        self.sp_refresh_all();
    }

    /// What the chosen screen shows: the controls' page, or one page of its own.
    fn sp_mode(&self, follow: bool, page: i32) {
        {
            let mut st = self.st.borrow_mut();
            let Some(dev) = self.sp_dev(&st) else { return };
            let pages = st.cfg.pages(&dev).len();
            let n = st.sp_scr;
            let mode = if follow { display::ScreenMode::Follow } else { display::ScreenMode::Fixed(page.max(0) as usize % pages.max(1)) };
            st.cfg.set_screen_mode(&dev, n, mode, pages);
            st.cfg.save();
            if let Some(d) = st.devs.iter_mut().find(|d| d.id == dev) {
                d.redraw = true;
            }
        }
        self.sp_refresh_all();
        self.tick_displays();
    }

    fn sp_select(&self, i: i32) {
        {
            let mut st = self.st.borrow_mut();
            st.sp_sel = i.max(0) as usize;
            st.sp_opt = 0;
        }
        self.sp_show();
    }

    /// Moves the chosen line on the virtual screen.
    fn sp_option(&self, d: i32) {
        {
            let mut st = self.st.borrow_mut();
            let Some(dev) = self.sp_dev(&st) else { return };
            let pages = st.cfg.pages(&dev);
            let sel = st.sp_sel.min(pages.len().saturating_sub(1));
            let mut nav = display::Nav { page: sel, option: st.sp_opt };
            nav.fix(&pages);
            nav.turn_option(d, &pages);
            st.sp_opt = nav.option;
        }
        self.sp_preview();
    }

    /// Draws the virtual screen: the page being edited, as the deck's own screen would show it right now.
    fn sp_preview(&self) {
        let st = self.st.borrow();
        let Some(dev) = self.sp_dev(&st) else { return };
        let Some(d) = st.devs.iter().find(|d| d.id == dev) else { return };
        let pages = st.cfg.pages(&dev);
        let sel = st.sp_sel.min(pages.len().saturating_sub(1));
        let metrics = st.metrics.lock().map(|m| m.clone()).unwrap_or_default();
        let info = display::Info { metrics: &metrics, discord: &st.discord, obs_connected: st.obs_connected, recording: st.recording, blink: blink_now(), clock: chrono::Local::now().format("%H:%M").to_string() };
        let mut nav = display::Nav { page: sel, option: st.sp_opt };
        nav.fix(&pages);
        let scr = st.sp_scr.min(d.caps.screen_count().max(1) - 1);
        let (cols, nrows) = d.caps.screen_cells(scr);
        let (cols, nrows) = (cols.max(1), nrows.max(1));
        let rows = display::render(&nav, &pages, &info, cols, nrows);
        let style = match d.desc.screens().get(scr) {
            Some(opendesk_device::descriptor::Screen::CharI2c { .. }) | Some(opendesk_device::descriptor::Screen::CharParallel { .. }) => screenview::Style::Lcd,
            _ => screenview::Style::Oled,
        };
        let f = screenview::frame(&rows, cols, style);
        let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(f.w as u32, f.h as u32);
        buf.make_mut_bytes().copy_from_slice(&screenview::rgba(&f, style));
        // Whole-number scaling keeps every pixel square; the picture fits the narrow editor column.
        let scale = (300 / f.w.max(1)).clamp(1, 4);
        let ui = self.ui();
        let b = ui.global::<Backend>();
        b.set_sp_image(slint::Image::from_rgba8(buf));
        b.set_sp_img_w((f.w * scale) as i32);
        b.set_sp_img_h((f.h * scale) as i32);
        b.set_sp_screen_note(
            match style {
                screenview::Style::Oled => format!("OLED, {} x {} pixels, {} characters by {} rows, 8 x 8 pixels each.", f.w, f.h, cols, nrows),
                screenview::Style::Lcd => format!("Character LCD, {} x {}, 5 x 8 dots each. Letter shapes on a real LCD differ slightly.", cols, nrows),
            }
            .into(),
        );
    }

    /// The pages editor text and the virtual screen; both follow the same selection.
    fn sp_refresh_all(&self) {
        self.sp_show();
        self.sp_preview();
    }

    fn sp_add_page(&self) {
        self.sp_edit(true, |pages, sel| {
            if pages.len() < display::MAX_PAGES {
                pages.push(display::PageDef { name: format!("Page {}", pages.len() + 1), rows: Vec::new() });
                *sel = pages.len() - 1;
            }
        });
    }

    fn sp_del_page(&self) {
        self.sp_edit(true, |pages, sel| {
            if pages.len() > 1 && *sel < pages.len() {
                pages.remove(*sel);
                *sel = (*sel).min(pages.len() - 1);
            }
        });
    }

    fn sp_rename(&self, name: &str) {
        let name: String = name.chars().filter(|c| (' '..='~').contains(c)).take(display::MAX_NAME).collect();
        // The page tabs show the name, so they are redrawn; the box the user types in is left alone.
        self.sp_edit(false, |pages, sel| {
            if let Some(p) = pages.get_mut(*sel) {
                p.name = name;
            }
        });
        let st = self.st.borrow();
        if let Some(dev) = self.sp_dev(&st) {
            let pages = st.cfg.pages(&dev);
            self.ui().global::<Backend>().set_sp_pages(ModelRc::from(Rc::new(VecModel::from(
                pages.iter().map(|p| SharedString::from(p.name.as_str())).collect::<Vec<_>>(),
            ))));
        }
    }

    fn sp_add_row(&self) {
        self.sp_edit(true, |pages, sel| {
            if let Some(p) = pages.get_mut(*sel) {
                if p.rows.len() < display::MAX_ROWS {
                    p.rows.push(display::Widget::Text(String::new()));
                }
            }
        });
    }

    fn sp_del_row(&self, i: i32) {
        self.sp_edit(true, |pages, sel| {
            if let Some(p) = pages.get_mut(*sel) {
                if (i as usize) < p.rows.len() {
                    p.rows.remove(i as usize);
                }
            }
        });
    }

    fn sp_move_row(&self, i: i32, dir: i32) {
        self.sp_edit(true, |pages, sel| {
            if let Some(p) = pages.get_mut(*sel) {
                let (a, b) = (i as usize, i + dir);
                if b >= 0 && (b as usize) < p.rows.len() && a < p.rows.len() {
                    p.rows.swap(a, b as usize);
                }
            }
        });
    }

    fn sp_row_kind(&self, i: i32, kind: i32) {
        self.sp_edit(true, |pages, sel| {
            if let Some(w) = pages.get_mut(*sel).and_then(|p| p.rows.get_mut(i as usize)) {
                *w = display::Widget::of_type(kind.max(0) as usize, w);
            }
        });
    }

    fn sp_row_metric(&self, i: i32, m: i32) {
        self.sp_edit(true, |pages, sel| {
            if let Some(display::Widget::Monitor { metric, .. }) = pages.get_mut(*sel).and_then(|p| p.rows.get_mut(i as usize)) {
                *metric = display::Metric::ALL.get(m.max(0) as usize).copied().unwrap_or(*metric);
            }
        });
    }

    fn sp_row_style(&self, i: i32, s: i32) {
        self.sp_edit(true, |pages, sel| {
            if let Some(display::Widget::Monitor { style, .. }) = pages.get_mut(*sel).and_then(|p| p.rows.get_mut(i as usize)) {
                *style = display::MonStyle::ALL.get(s.max(0) as usize).copied().unwrap_or(*style);
            }
        });
    }

    fn sp_row_text(&self, i: i32, text: &str) {
        self.sp_edit(false, |pages, sel| {
            if let Some(w) = pages.get_mut(*sel).and_then(|p| p.rows.get_mut(i as usize)) {
                w.set_text(text);
            }
        });
    }

    fn sp_row_arg(&self, i: i32, arg: &str) {
        self.sp_edit(false, |pages, sel| {
            if let Some(display::Widget::Action { arg: a, .. }) = pages.get_mut(*sel).and_then(|p| p.rows.get_mut(i as usize)) {
                *a = arg.chars().take(60).collect();
            }
        });
    }

    fn sp_reset(&self) {
        self.sp_edit(true, |pages, sel| {
            *pages = display::default_pages();
            *sel = 0;
        });
    }

    /// What the Devices page says about the firmware of the selected deck.
    fn fw_show(&self) {
        let st = self.st.borrow();
        let n = self.wiz_entry_count(&st);
        let sel = st.wiz_sel.min(n.saturating_sub(1));
        let ui = self.ui();
        let b = ui.global::<Backend>();
        match st.devs.get(sel) {
            Some(d) => {
                let current = d.caps.protocol >= 2 && flasher::firmware_is_current(&d.caps.fw);
                let older = format!("This board runs {}, older than this app's {}. The newer one can say which OpenDesk model it is.", d.caps.fw, flasher::BUNDLED);
                let text = if d.caps.protocol < 2 {
                    "Original firmware (version 1). Update to name the deck, set up pages, encoders, sliders, screens and lights from this window. Key assignments on the board are reset to the defaults."
                } else if !current {
                    older.as_str()
                } else {
                    "The OpenDesk firmware bundled with this app."
                };
                b.set_fw_text(format!("{text} Installing restarts the deck and takes about ten seconds.").into());
                b.set_fw_can(d.caps.chip_kind().is_some());
                b.set_fw_current(current);
                b.set_fw_label(if current { "Repair Firmware" } else { "Update firmware" }.into());
            }
            None => {
                b.set_fw_text("A brand new board gets its firmware from Create New +.".into());
                b.set_fw_can(false);
                b.set_fw_current(false);
            }
        }
    }

    fn fw_update(&self) {
        let (dev, name, port) = {
            let st = self.st.borrow();
            let n = self.wiz_entry_count(&st);
            let sel = st.wiz_sel.min(n.saturating_sub(1));
            let Some(d) = st.devs.get(sel) else { return };
            (d.id.clone(), st.cfg.display_name(&d.id, &d.caps.name), d.port.clone())
        };
        let answer = rfd::MessageDialog::new()
            .set_title("Install firmware")
            .set_description(format!(
                "Install OpenDesk firmware {} on \"{name}\" ({port})? The deck restarts. It is only safe to unplug it once it is back.",
                flasher::BUNDLED
            ))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if answer == rfd::MessageDialogResult::Yes {
            let _ = self.cmd.send(Cmd::Flash(dev));
            self.toast("Starting the firmware update...");
        }
    }

    fn wiz_show(&self) {
        self.fw_show();
        self.sp_refresh_all();
        let ui = self.ui();
        let b = ui.global::<Backend>();
        // Entries row.
        {
            let st = self.st.borrow();
            let mut entries: Vec<DeviceInfo> = st
                .devs
                .iter()
                .enumerate()
                .map(|(i, d)| DeviceInfo {
                    name: st.cfg.display_name(&d.id, &d.caps.name).into(),
                    detail: d.port.as_str().into(),
                    selected: i == st.wiz_sel,
                    render: prefab::render_for(d.caps.model, d.caps.chip_kind()) as i32,
                })
                .collect();
            entries.extend(st.designs.iter().enumerate().map(|(i, d)| {
                let name = st
                    .forms
                    .get(&d.id)
                    .map(|f| f.name.clone())
                    .or_else(|| st.cfg.designs.iter().find(|(id, _, _)| *id == d.id).and_then(|(_, _, bytes)| Desc::from_bytes(bytes).ok()).map(|x| x.name))
                    .unwrap_or_else(|| "Design".into());
                DeviceInfo { name: format!("{name} (draft)").into(), detail: d.chip.name().into(), selected: st.devs.len() + i == st.wiz_sel, render: draft_render(&st, d) }
            }));
            b.set_wiz_entries(ModelRc::from(Rc::new(VecModel::from(entries))));
        }

        let shown = self.wiz_form(|form, _| (form.clone(), form.chip));
        {
            // A model as it comes is shown and named at the top of the side view.
            let st = self.st.borrow();
            let sel = st.wiz_sel.min(self.wiz_entry_count(&st).saturating_sub(1));
            let known = match st.devs.get(sel) {
                Some(d) => prefab::known(d.caps.model, d.caps.chip_kind()),
                None => shown.as_ref().and_then(|(f, chip)| prefab::known(f.model, Some(*chip))),
            };
            b.set_side_model(known.map_or("", |p| p.name).into());
            b.set_side_render(known.map_or(prefab::UNKNOWN_RENDER, |p| p.render) as i32);
        }
        let Some((form, chip)) = shown else {
            b.set_wiz_available(false);
            let note = self.wiz_note_for_unavailable(&self.st.borrow());
            b.set_wiz_note(note.into());
            return;
        };
        b.set_wiz_available(true);

        let st = self.st.borrow();
        let n = self.wiz_entry_count(&st);
        let sel = st.wiz_sel.min(n.saturating_sub(1));
        let is_draft = sel >= st.devs.len();
        b.set_wiz_is_draft(is_draft);
        // Boards a draft can be written to: connected v2 decks with the same chip.
        let compatible: Vec<String> = st
            .devs
            .iter()
            .filter(|d| d.caps.protocol >= 2 && d.caps.chip_kind() == Some(chip))
            .map(|d| format!("{} ({})", st.cfg.display_name(&d.id, &d.caps.name), d.port))
            .collect();
        b.set_wiz_write_index(st.wiz_write_to.min(compatible.len().saturating_sub(1)) as i32);
        b.set_wiz_write_names(ModelRc::from(Rc::new(VecModel::from(compatible.into_iter().map(SharedString::from).collect::<Vec<_>>()))));

        // Screen kinds this board can drive (a draft offers everything the chip family supports).
        let supported: Vec<u8> = if is_draft {
            match chip {
                Chip::ProMicro => vec![1, 2, 3, 4, 5],
                Chip::Pico => vec![1, 2, 3, 4, 5, 6, 7, 8],
            }
        } else {
            st.devs[sel].caps.screens.clone()
        };
        let choices: Vec<usize> = (0..wizard::SCREEN_CHOICES.len()).filter(|&i| supported.contains(&wizard::SCREEN_CHOICES[i].kind)).collect();
        let mut names: Vec<SharedString> = vec!["No screen".into()];
        names.extend(choices.iter().map(|&i| SharedString::from(wizard::SCREEN_CHOICES[i].label)));
        b.set_wiz_screen_names(ModelRc::from(Rc::new(VecModel::from(names))));
        b.set_wiz_screen_index(wizard::choice_index(&form).and_then(|c| choices.iter().position(|&i| i == c)).map_or(0, |i| i as i32 + 1));
        b.set_wiz_has_screen(form.screen.is_some());
        b.set_wiz_key_count(form.key_total() as i32);
        {
            let mut copy = form.clone();
            let groups: Vec<GroupRow> = (0..=form.more.len())
                .map(|g| {
                    let (matrix, rows, cols) = copy.group_shape(g);
                    GroupRow { matrix, rows: rows as i32, cols: cols as i32 }
                })
                .collect();
            b.set_wiz_groups(ModelRc::from(Rc::new(VecModel::from(groups))));
            let (places, grid) = form.to_descriptor().map_or((Vec::new(), (0, 0)), |d| (d.positions(), d.grid));
            let keys: Vec<LearnKey> = places.iter().enumerate().map(|(i, &(r, c))| LearnKey { row: r as i32, col: c as i32, number: i as i32 + 1, state: 0 }).collect();
            b.set_wiz_layout(ModelRc::from(Rc::new(VecModel::from(keys))));
            b.set_wiz_grid_rows(grid.0 as i32);
            b.set_wiz_grid_cols(grid.1 as i32);
            b.set_wiz_can_find_pins(form.can_learn_pins());
        }
        let listed = |s: &str| s.split(',').filter(|x| !x.trim().is_empty()).count() as i32;
        b.set_wiz_row_count(listed(&form.matrix_rows));
        b.set_wiz_col_count(listed(&form.matrix_cols));
        b.set_wiz_enc_count(form.encoder_count() as i32);
        b.set_wiz_slider_count(form.slider_count() as i32);

        b.set_wiz_role(match form.role {
            2 => 1,
            3 => 2,
            _ => 0,
        });
        b.set_wiz_matrix(form.matrix);
        b.set_wiz_diode(form.diode as i32);
        b.set_wiz_pages(form.pages as i32);
        b.set_wiz_indicator(form.indicator as i32);
        b.set_wiz_led_low(form.led_low);
        b.set_wiz_enc_reverse(form.enc_reverse);
        b.set_wiz_enc_half(form.enc_half);
        b.set_wiz_slider_invert(form.slider_invert);
        b.set_wiz_beep(form.buzzer_beep);
        b.set_wiz_sounds(form.buzzer_sounds);
        b.set_wiz_led_fill(form.led_fill);

        let to_model = |s: wizard::Section| {
            let v: Vec<FormField> = form
                .fields(s)
                .into_iter()
                .map(|f| FormField { label: f.label.into(), value: f.value.into(), hint: f.hint.into() })
                .collect();
            ModelRc::from(Rc::new(VecModel::from(v)))
        };
        b.set_wiz_f0(to_model(wizard::Section::Device));
        b.set_wiz_f1(to_model(wizard::Section::Keys));
        b.set_wiz_f2(to_model(wizard::Section::Encoders));
        b.set_wiz_f3(to_model(wizard::Section::Sliders));
        b.set_wiz_f4(to_model(wizard::Section::Pages));
        b.set_wiz_f5(to_model(wizard::Section::Screen));
        b.set_wiz_f6(to_model(wizard::Section::Buzzer));
        let turns = |kind: Option<u8>| ModelRc::from(Rc::new(VecModel::from(wizard::orientations(kind).iter().map(|&s| SharedString::from(s)).collect::<Vec<_>>())));
        b.set_wiz_orient_names(turns(form.screen));
        b.set_wiz_orient_index(wizard::orientation_of(form.screen, &form.scr) as i32);
        let extras: Vec<ExtraScreen> = form
            .extra
            .iter()
            .enumerate()
            .map(|(k, slot)| ExtraScreen {
                title: format!("SCREEN {}", k + 2).into(),
                orientations: turns(slot.kind),
                orientation: wizard::orientation_of(slot.kind, &slot.scr) as i32,
                index: wizard::choice_index_of(slot.kind, &slot.scr).and_then(|c| choices.iter().position(|&i| i == c)).map_or(0, |i| i as i32 + 1),
                fields: ModelRc::from(Rc::new(VecModel::from(
                    form.extra_fields(k).into_iter().map(|f| FormField { label: f.label.into(), value: f.value.into(), hint: f.hint.into() }).collect::<Vec<_>>(),
                ))),
            })
            .collect();
        b.set_wiz_extras(ModelRc::from(Rc::new(VecModel::from(extras))));
        b.set_wiz_can_add_screen(form.screen.is_some() && 1 + form.extra.len() < form.chip.max_screens());
        drop(st);
        drop(ui);
        self.wiz_validate();
    }

    /// Re-checks the form and shows problems and the summary; also keeps drafts saved.
    fn wiz_validate(&self) {
        let info = {
            let st = self.st.borrow();
            let n = self.wiz_entry_count(&st);
            if n == 0 {
                return;
            }
            let sel = st.wiz_sel.min(n - 1);
            let slots = if sel < st.devs.len() { Some(st.devs[sel].caps.slots) } else { None };
            (sel, slots, sel >= st.devs.len())
        };
        let target = self.wiz_write_plan().map(|(dev, _, _)| dev);
        let Some((result, chip)) = self.wiz_form(|f, _| (f.to_descriptor(), f.chip)) else { return };
        let (problems, summary, ok) = match result {
            Err(e) => (vec![ProblemInfo { text: e.into(), error: true }], String::from("Fix the highlighted problem to continue."), false),
            Ok(d) => {
                let probs = d.check(chip, info.1);
                let mut probs = probs;
                let old = self.st.borrow().devs.iter().any(|x| Some(&x.id) == target.as_ref() && x.caps.groups == 0 && d.needs_groups_firmware(chip));
                if old {
                    probs.insert(0, opendesk_device::descriptor::Problem {
                        error: true,
                        text: "The board needs firmware 2.3 for this (extra button groups, or more encoders or sliders). Choose Update firmware below first.".into(),
                    });
                }
                if self.st.borrow().devs.iter().any(|x| Some(&x.id) == target.as_ref() && !x.caps.flip && d.flips_a_screen()) {
                    probs.push(opendesk_device::descriptor::Problem {
                        error: false,
                        text: "The screen stays the same way up until the board has firmware 2.4. Choose Update firmware below.".into(),
                    });
                }
                let ok = !probs.iter().any(|p| p.error);
                let summary = format!(
                    "{} keys{}, {} encoder(s), {} slider(s), {} page(s). {} stored actions needed of {}.",
                    d.key_count(),
                    if d.grid_keys() != d.key_count() { " (with encoder buttons)" } else { "" },
                    d.encoders.len(),
                    d.sliders.len(),
                    d.pages,
                    d.slots_needed(),
                    info.1.unwrap_or(chip.slot_capacity()),
                );
                if info.2 && ok {
                    // Keep the draft: store the valid descriptor.
                    if let Ok(bytes) = d.to_bytes() {
                        let mut st = self.st.borrow_mut();
                        let design_id = st.designs.get(info.0 - st.devs.len()).map(|x| x.id.clone());
                        if let Some(id) = design_id {
                            if let Some(entry) = st.cfg.designs.iter_mut().find(|(i, _, _)| *i == id) {
                                if entry.2 != bytes {
                                    entry.2 = bytes;
                                    st.cfg.save();
                                }
                            }
                        }
                    }
                }
                (probs.into_iter().map(|p| ProblemInfo { text: p.text.into(), error: p.error }).collect::<Vec<_>>(), summary, ok)
            }
        };
        let ui = self.ui();
        let b = ui.global::<Backend>();
        b.set_wiz_problems(ModelRc::from(Rc::new(VecModel::from(problems))));
        b.set_wiz_summary(summary.into());
        b.set_wiz_ok(ok);
        drop(ui);
        self.wiz_board();
        self.show_targets();
    }

    /// Draws the board for the form's chip, with pins coloured by how the setup uses them.
    fn wiz_board(&self) {
        let Some((desc, chip)) = self.wiz_form(|f, _| (f.to_descriptor().ok(), f.chip)) else { return };
        let layout = board::board(chip);
        let roles = desc.map(|d| board::roles(&d, chip)).unwrap_or_default();
        let pins: Vec<BoardPinInfo> = layout
            .pins
            .iter()
            .map(|p| BoardPinInfo {
                label: p.label.as_str().into(),
                alt: p.alt.as_str().into(),
                pin: p.pin,
                left: p.left,
                row: p.row as i32,
                role: if p.pin >= 0 { roles.get(&(p.pin as u8)).copied().unwrap_or(0) } else { 0 },
            })
            .collect();
        let ui = self.ui();
        let b = ui.global::<Backend>();
        b.set_board_pins(ModelRc::from(Rc::new(VecModel::from(pins))));
        b.set_board_rows(layout.rows as i32);
        b.set_board_title(layout.title.into());
    }

    fn wiz_focus(&self, section: i32, index: i32) {
        self.st.borrow_mut().wiz_focus = Some((section.max(0) as usize, index.max(0) as usize));
        self.show_targets();
    }

    /// A pin on the board was clicked: add it to (or remove it from) the pin field being edited.
    fn wiz_pin_click(&self, pin: i32) {
        let Some((section, index)) = self.pin_target() else {
            return self.toast("This step has no box that takes pins.");
        };
        if self.wiz_form(|f, _| f.click_pin(section, index, pin as u8)) != Some(true) {
            return self.toast("That field is not for pins.");
        }
        self.st.borrow_mut().wiz_focus = Some((section, index));
        self.wiz_show();
    }

    /// The box clicked pins go to: the one chosen, if it belongs to the step being shown, else that step's first.
    fn pin_target(&self) -> Option<(usize, usize)> {
        let step = self.ui().global::<Backend>().get_device_step();
        let targets = self.wiz_form(|f, _| f.pin_targets())?;
        let fits = |t: &&(i32, usize, usize, String, String)| step == 0 || t.0 == step;
        let focus = self.st.borrow().wiz_focus;
        targets
            .iter()
            .filter(fits)
            .find(|t| focus == Some((t.1, t.2)))
            .or_else(|| targets.iter().find(fits))
            .map(|t| (t.1, t.2))
    }

    fn show_targets(&self) {
        let chosen = self.pin_target();
        let targets = self.wiz_form(|f, _| f.pin_targets()).unwrap_or_default();
        let rows: Vec<PinTarget> = targets
            .into_iter()
            .map(|(step, section, index, label, value)| PinTarget { step, section: section as i32, index: index as i32, label: label.into(), value: value.into(), selected: chosen == Some((section, index)) })
            .collect();
        let ui = self.ui();
        let b = ui.global::<Backend>();
        show_rows(b.get_wiz_targets(), rows, |model| b.set_wiz_targets(model));
    }

    fn wiz_select(&self, i: i32) {
        {
            let mut st = self.st.borrow_mut();
            let n = self.wiz_entry_count(&st);
            if i < 0 || i as usize >= n {
                return;
            }
            st.wiz_sel = i as usize;
        }
        self.wiz_show();
    }

    fn wiz_edit(&self, section: i32, index: i32, text: &str) {
        let sec = section.max(0) as usize;
        self.wiz_form(|f, _| {
            if let Some(field) = f.fields_at(sec).get(index.max(0) as usize) {
                f.set(field.id, text);
            }
        });
        // Name edits also rename a draft's tab; everything else only needs checking.
        if sec == 0 {
            self.wiz_show_entries_only();
        }
        self.wiz_validate();
    }

    fn wiz_show_entries_only(&self) {
        // Cheap redraw of just the tab row (keeps focus in the field being typed in).
        let st = self.st.borrow();
        let ui = self.ui();
        let b = ui.global::<Backend>();
        let mut entries: Vec<DeviceInfo> = st
            .devs
            .iter()
            .enumerate()
            .map(|(i, d)| DeviceInfo { name: st.cfg.display_name(&d.id, &d.caps.name).into(), detail: d.port.as_str().into(), selected: i == st.wiz_sel, render: prefab::render_for(d.caps.model, d.caps.chip_kind()) as i32 })
            .collect();
        entries.extend(st.designs.iter().enumerate().map(|(i, d)| {
            let name = st.forms.get(&d.id).map(|f| f.name.clone()).unwrap_or_else(|| "Design".into());
            DeviceInfo { name: format!("{name} (draft)").into(), detail: d.chip.name().into(), selected: st.devs.len() + i == st.wiz_sel, render: draft_render(&st, d) }
        }));
        b.set_wiz_entries(ModelRc::from(Rc::new(VecModel::from(entries))));
    }

    fn wiz_screen_add(&self) {
        let added = self.wiz_form(|f, _| f.add_screen()).unwrap_or(false);
        if !added {
            self.toast("This board cannot drive another screen.");
        }
        self.wiz_show();
    }

    fn wiz_screen_remove(&self, k: i32) {
        self.wiz_form(|f, _| f.remove_screen(k.max(0) as usize));
        self.wiz_show();
    }

    fn wiz_choice(&self, kind: &str, v: i32) {
        if kind == "writeto" {
            self.st.borrow_mut().wiz_write_to = v.max(0) as usize;
            return;
        }
        let kinds_for_screen = {
            let st = self.st.borrow();
            let n = self.wiz_entry_count(&st);
            if n == 0 {
                return;
            }
            let sel = st.wiz_sel.min(n - 1);
            let supported: Vec<u8> = if sel >= st.devs.len() {
                match st.designs[sel - st.devs.len()].chip {
                    Chip::ProMicro => vec![1, 2, 3, 4, 5],
                    Chip::Pico => vec![1, 2, 3, 4, 5, 6, 7, 8],
                }
            } else {
                st.devs[sel].caps.screens.clone()
            };
            (0..wizard::SCREEN_CHOICES.len()).filter(|&i| supported.contains(&wizard::SCREEN_CHOICES[i].kind)).collect::<Vec<usize>>()
        };
        let change = self.wiz_form(|f, _| match kind {
            "clear" => {
                f.clear_inputs();
                Ok(())
            }
            "keys" => f.change_keys(v == 1),
            "rows" => f.change_matrix(true, v == 1),
            "cols" => f.change_matrix(false, v == 1),
            "enc" => f.change_encoders(v == 1),
            "addgroup" => f.add_group(v == 1),
            "delgroup" => {
                f.remove_group();
                Ok(())
            }
            k if k.starts_with("g:") => {
                let mut at = k[2..].split(':');
                let (g, what) = (at.next().and_then(|x| x.parse().ok()).unwrap_or(0), at.next());
                f.change_group(g, what == Some("rows"), v == 1)
            }
            k if k.starts_with("place:") => {
                let n: Vec<usize> = k[6..].split(':').filter_map(|x| x.parse().ok()).collect();
                if let [key, row, col] = n[..] {
                    f.place_key(key, row as u8, col as u8);
                }
                Ok(())
            }
            "slider" => f.change_sliders(v == 1),
            _ => {
                wiz_set(f, kind, v, &kinds_for_screen);
                Ok(())
            }
        });
        if let Some(Err(e)) = change {
            self.toast(&e);
        }
        self.wiz_show();
    }

    fn wiz_revert(&self) {
        {
            let mut st = self.st.borrow_mut();
            let n = self.wiz_entry_count(&st);
            if n == 0 {
                return;
            }
            let sel = st.wiz_sel.min(n - 1);
            let key = if sel < st.devs.len() { st.devs[sel].id.clone() } else { st.designs[sel - st.devs.len()].id.clone() };
            st.forms.remove(&key);
        }
        self.wiz_show();
    }

    fn wiz_new(&self, chip_index: i32) {
        let chip = if chip_index == 0 { Chip::ProMicro } else { Chip::Pico };
        {
            let mut st = self.st.borrow_mut();
            let n = st.designs.iter().filter_map(|d| d.id.strip_prefix("draft-").and_then(|x| x.parse::<usize>().ok())).max().unwrap_or(0) + 1;
            let id = format!("draft-{n}");
            let mut d = Desc::factory_promicro();
            d.name = format!("New deck {n}");
            let bytes = d.to_bytes().unwrap_or_default();
            st.cfg.designs.push((id.clone(), if chip == Chip::Pico { "rp2040".into() } else { "atmega32u4".into() }, bytes));
            st.cfg.save();
            st.designs.push(Design { id, chip });
            st.wiz_sel = st.devs.len() + st.designs.len() - 1;
        }
        self.wiz_show();
    }

    fn wiz_delete(&self) {
        let (id, name) = {
            let st = self.st.borrow();
            let n = self.wiz_entry_count(&st);
            if n == 0 || st.wiz_sel < st.devs.len() {
                return;
            }
            let d = &st.designs[st.wiz_sel.min(n - 1) - st.devs.len()];
            (d.id.clone(), st.forms.get(&d.id).map_or("this design".to_string(), |f| f.name.clone()))
        };
        let answer = rfd::MessageDialog::new()
            .set_title("Delete draft")
            .set_description(format!("Delete the draft \"{name}\"? A board it was written to keeps its setup."))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if answer != rfd::MessageDialogResult::Yes {
            return;
        }
        {
            let mut st = self.st.borrow_mut();
            st.designs.retain(|d| d.id != id);
            st.cfg.designs.retain(|(i, _, _)| *i != id);
            st.forms.remove(&id);
            st.cfg.save();
            st.wiz_sel = st.wiz_sel.saturating_sub(1);
        }
        self.wiz_show();
    }

    /// The deck a "Write" goes to, with the descriptor to write.
    fn wiz_write_plan(&self) -> Option<(String, String, Desc)> {
        let (sel, devs_len, target_pos) = {
            let st = self.st.borrow();
            let n = self.wiz_entry_count(&st);
            if n == 0 {
                return None;
            }
            (st.wiz_sel.min(n - 1), st.devs.len(), st.wiz_write_to)
        };
        let desc = self.wiz_form(|f, _| f.to_descriptor())?.ok()?;
        let st = self.st.borrow();
        if sel < devs_len {
            let d = &st.devs[sel];
            return Some((d.id.clone(), st.cfg.display_name(&d.id, &d.caps.name), desc));
        }
        let chip = st.designs[sel - devs_len].chip;
        let compatible: Vec<&Dev> = st.devs.iter().filter(|d| d.caps.protocol >= 2 && d.caps.chip_kind() == Some(chip)).collect();
        let d = compatible.get(target_pos.min(compatible.len().saturating_sub(1)))?;
        Some((d.id.clone(), st.cfg.display_name(&d.id, &d.caps.name), desc))
    }

    /// Asks, then writes the setup to the board. True when it was sent.
    fn wiz_write(&self) -> bool {
        let Some((dev, name, desc)) = self.wiz_write_plan() else {
            self.toast("Connect a board with OpenDesk firmware and the same chip to write this to.");
            return false;
        };
        let old = self.st.borrow().devs.iter().any(|d| d.id == dev && d.caps.groups == 0 && d.caps.chip_kind().is_some_and(|c| desc.needs_groups_firmware(c)));
        if old {
            self.toast("This setup needs firmware 2.3. Choose Update firmware on the Devices page first.");
            return false;
        }
        let answer = rfd::MessageDialog::new()
            .set_title("Write to device")
            .set_description(format!(
                "This rewrites the wiring setup of \"{name}\" and restarts it. Its key actions stay (as far as they still fit). Continue?"
            ))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if answer == rfd::MessageDialogResult::Yes {
            let _ = self.cmd.send(Cmd::WriteDescriptor { dev, desc });
            self.toast("Writing...");
            return true;
        }
        false
    }

    fn wiz_test_screen(&self) {
        let dev = {
            let st = self.st.borrow();
            st.devs.get(st.wiz_sel).map(|d| d.id.clone())
        };
        match dev {
            Some(dev) => {
                let _ = self.cmd.send(Cmd::ScreenTest(dev));
            }
            None => self.toast("Select a connected deck with a screen to test it."),
        }
    }

    fn show_window(&self) {
        let ui = self.ui();
        let _ = ui.show();
    }

    // ---- messages from devices and integrations ----

    /// Runs a PC action for the input that fired, if its slot is a PC action.
    fn run_pc(&self, dev_id: &str, input: usize, times: usize) {
        let job = {
            let st = self.st.borrow();
            let Some(d) = st.devs.iter().find(|d| d.id == dev_id) else { return };
            (d.live_action(input) == Action::App).then(|| {
                let pc = st.cfg.pc_action(&d.id, d.slot(input));
                (pc.kind, pc.arg)
            })
        };
        if let Some((kind, _)) = &job {
            if let Some(cmd) = display::screen_cmd_for_kind(kind) {
                for _ in 0..times.clamp(1, 10) {
                    self.screen_apply(dev_id, cmd);
                }
                return;
            }
        }
        if let Some((kind, arg)) = job {
            for _ in 0..times.clamp(1, 10) {
                let _ = self.jobs.send(Job::Run { kind: kind.clone(), arg: arg.clone() });
            }
        }
    }

    fn handle(&self, m: Msg) {
        match m {
            Msg::Device(d) => self.handle_device(d),
            Msg::Report(r) => self.handle_report(r),
            Msg::Update(found, asked) => self.update_found(found, asked),
            Msg::Downloaded(file) => self.update_downloaded(file),
            Msg::Avatar(path) => self.show_avatar(&path),
        }
    }

    fn handle_device(&self, m: DevMsg) {
        match m {
            DevMsg::Connected(found) if found.caps.setup => {
                if let Some(chip) = found.caps.chip_kind() {
                    self.style_board_arrived(found.id.clone(), chip);
                }
            }
            DevMsg::Connected(found) => {
                let arrived = found.id.clone();
                {
                    let mut st = self.st.borrow_mut();
                    let dev = Dev::new(*found);
                    st.forms.remove(&dev.id);
                    if let Some(pos) = st.devs.iter().position(|d| d.id == dev.id) {
                        st.devs[pos] = dev;
                    } else {
                        st.devs.push(dev);
                    }
                    st.cur = st.cur.min(st.devs.len() - 1);
                    if let Some(w) = st.want_dev.filter(|w| *w < st.devs.len()) {
                        st.cur = w;
                        st.want_dev = None;
                    }
                }
                if let Some(t) = &self.tray {
                    t.set_tooltip("OpenDesk: deck connected");
                }
                self.apply_brightness();
                self.sync_mute();
                self.refresh_ui();
                self.load_editor();
                self.load_slider_editor();
                self.load_encoder_editor();
                self.wiz_show();
                let test = self.st.borrow_mut().test_after.take_if(|id| *id == arrived);
                if test.is_some() {
                    self.test_start(test);
                }
                self.style_board_back(&arrived);
                let guided = {
                    let mut st = self.st.borrow_mut();
                    let chip = st.devs.iter().find(|d| d.id == arrived).and_then(|d| d.caps.chip_kind());
                    st.pending_guided.take_if(|c| Some(*c) == chip)
                };
                if let Some(chip) = guided {
                    self.create_custom(chip);
                }
            }
            DevMsg::Probe(id, a, b) => self.style_saw(&id, |d| d.connection(a, b)),
            DevMsg::Moved(id, pin) => self.style_saw(&id, |d| d.moved(pin)),
            DevMsg::FlashFailed(e) => {
                self.style_failed(&e);
                self.set_message(&e);
                self.toast(&e);
            }
            DevMsg::Disconnected(id) => {
                {
                    let mut st = self.st.borrow_mut();
                    st.setup_boards.retain(|(i, _)| *i != id);
                    st.devs.retain(|d| d.id != id);
                    st.cur = st.cur.min(st.devs.len().saturating_sub(1));
                    st.sel = None;
                }
                if let Some(t) = &self.tray {
                    let none = self.st.borrow().devs.is_empty();
                    t.set_tooltip(if none { "OpenDesk: no deck" } else { "OpenDesk" });
                }
                self.refresh_ui();
                self.wiz_show();
            }
            DevMsg::Down(id, i) => {
                if self.learn_press(&id, i) {
                    return;
                }
                {
                    let mut st = self.st.borrow_mut();
                    if let Some(d) = st.devs.iter_mut().find(|d| d.id == id) {
                        if let Some(x) = d.down.get_mut(i) {
                            *x = true;
                        }
                    }
                }
                if self.testing() {
                    self.refresh_ui();
                    return;
                }
                // The push button of an encoder selects the chosen line while the screen has the encoders.
                let takes = {
                    let st = self.st.borrow();
                    st.devs.iter().find(|d| d.id == id).is_some_and(|d| i >= d.desc.grid_keys() && i < d.caps.keys && d.is_display())
                        && !st.cfg.pc_action(&id, st.devs.iter().find(|d| d.id == id).map_or(0, |d| d.slot(i))).kind.starts_with("screen.")
                };
                if takes && self.screen_has_encoders(&id) {
                    self.screen_apply(&id, display::ScreenCmd::Forward);
                    self.refresh_ui();
                    return;
                }
                // On a Media Display, an unassigned key 0 is "back" and key 1 is "forward".
                if self.display_input(&id, i, 0) {
                    self.refresh_ui();
                    return;
                }
                self.run_pc(&id, i, 1);
                self.refresh_ui();
            }
            DevMsg::Up(id, i) => {
                {
                    let mut st = self.st.borrow_mut();
                    if let Some(d) = st.devs.iter_mut().find(|d| d.id == id) {
                        if let Some(x) = d.down.get_mut(i) {
                            *x = false;
                        }
                    }
                }
                self.refresh_ui();
            }
            DevMsg::Rotate(id, e, n) => {
                {
                    let mut st = self.st.borrow_mut();
                    if let Some(d) = st.devs.iter_mut().find(|d| d.id == id) {
                        if d.turned.len() <= e {
                            d.turned.resize(e + 1, 0);
                        }
                        d.turned[e] += n;
                    }
                }
                self.turn_home_knob(&id, e);
                self.refresh_test();
                if self.testing() {
                    return;
                }
                let input = {
                    let st = self.st.borrow();
                    st.devs.iter().find(|d| d.id == id).map(|d| d.caps.keys + 2 * e + usize::from(n < 0))
                };
                // On a page of its own screen with lines to select, the screen takes the encoders: turning chooses a
                // line. (An encoder that is mapped to move around on the screen keeps doing that.)
                if n != 0 && self.screen_has_encoders(&id) && !self.st.borrow().cfg.encoder(&id, e).kind.starts_with("screen.") {
                    for _ in 0..n.unsigned_abs().min(6) {
                        self.screen_apply(&id, display::ScreenCmd::Option(n.signum()));
                    }
                    return;
                }
                // An encoder with a mapping (volume or screen) handles its own turns.
                if self.encoder_turn(&id, e, n) {
                    return;
                }
                // On a Media Display, an unassigned encoder 0 chooses the page and encoder 1 the option.
                if let Some(inp) = input {
                    if self.display_input(&id, inp, if n < 0 { -1 } else { 1 } * (e as i32 + 1)) {
                        return;
                    }
                }
                if let Some(input) = input {
                    self.run_pc(&id, input, n.unsigned_abs() as usize);
                }
            }
            DevMsg::Slider(id, i, v) => {
                let testing = self.testing();
                let mut changed_current = false;
                {
                    let mut st = self.st.borrow_mut();
                    let cur = st.cur;
                    for (pos, d) in st.devs.iter_mut().enumerate() {
                        if d.id == id {
                            if let Some(x) = d.sliders.get_mut(i) {
                                *x = v;
                            }
                            changed_current = pos == cur;
                        }
                    }
                    if !testing {
                        st.slider_pending.insert((id.clone(), i), v);
                    }
                }
                if changed_current {
                    self.refresh_sliders();
                }
                self.refresh_test();
            }
            DevMsg::Page(id, p) => {
                let is_current = {
                    let mut st = self.st.borrow_mut();
                    let cur = st.cur;
                    let mut is_current = false;
                    for (pos, d) in st.devs.iter_mut().enumerate() {
                        if d.id == id && p < d.caps.pages {
                            d.page = p;
                            is_current = pos == cur;
                        }
                    }
                    is_current
                };
                if is_current {
                    self.load_editor();
                    self.refresh_ui();
                }
            }
            DevMsg::Saved(id, slot) => {
                let selected_slot = {
                    let mut st = self.st.borrow_mut();
                    let cur = st.cur;
                    let mut sel_slot = None;
                    for (pos, d) in st.devs.iter_mut().enumerate() {
                        if d.id == id {
                            if let Some(a) = d.pending.remove(&slot) {
                                if slot < d.slots.len() {
                                    d.slots[slot] = a;
                                }
                            }
                            if pos == cur {
                                sel_slot = Some(d.page);
                            }
                        }
                    }
                    sel_slot
                };
                if selected_slot.is_some() {
                    let ui = self.ui();
                    let b = ui.global::<Backend>();
                    b.set_dirty(false);
                    b.set_message("Saved to the deck.".into());
                }
                let (quiet, last) = {
                    let mut st = self.st.borrow_mut();
                    let q = st.quiet_saves > 0;
                    if q {
                        st.quiet_saves -= 1;
                    }
                    (q, st.quiet_saves == 0)
                };
                if quiet && !last {
                    return;
                }
                self.refresh_ui();
                let done = self.st.borrow().quiet_done.clone();
                self.toast(if quiet && !done.is_empty() { &done } else if quiet { "Import finished" } else { "Saved" });
            }
            DevMsg::ResetDone(id, slots) => {
                {
                    let mut st = self.st.borrow_mut();
                    if let Some(d) = st.devs.iter_mut().find(|d| d.id == id) {
                        d.slots = slots;
                    }
                }
                self.refresh_ui();
                self.load_editor();
                self.set_message("Factory key map restored.");
            }
            DevMsg::Failed(e) => {
                self.set_message(&e);
                self.toast(&e);
            }
            DevMsg::Notice(t) => self.toast(&t),
            DevMsg::Rebooting(_) => {}
        }
    }

    fn handle_report(&self, r: Report) {
        match r {
            Report::Done(t) => self.toast(&t),
            Report::Failed(e) => self.toast(&e),
            Report::Discord(d) => {
                {
                    let ui = self.ui();
                    let b = ui.global::<Backend>();
                    b.set_discord_connected(d.connected);
                    b.set_discord_status(d.status.as_str().into());
                }
                self.st.borrow_mut().discord = d;
                self.refresh_availability();
                self.refresh_ui();
            }
            Report::Level(label, level) => self.show_value(&label, level),
            Report::HomeAssistant(ok, t) => {
                let ui = self.ui();
                let b = ui.global::<Backend>();
                b.set_ha_connected(ok);
                b.set_ha_status(t.into());
                drop(ui);
                if ok {
                    self.discover(discovery::Source::HomeAssistant);
                }
            }
            Report::Hue(user, t) => {
                if let Some(u) = &user {
                    let hue = {
                        let mut st = self.st.borrow_mut();
                        st.cfg.hue.user = u.clone();
                        st.cfg.save();
                        st.cfg.hue.clone()
                    };
                    let mut smart = self.smart_settings();
                    smart.hue = hue;
                    let _ = self.jobs.send(Job::Smart(smart));
                }
                let ui = self.ui();
                let b = ui.global::<Backend>();
                b.set_hue_paired(user.is_some() || !self.st.borrow().cfg.hue.user.is_empty());
                b.set_hue_status(t.into());
                drop(ui);
                if user.is_some() {
                    self.refresh_availability();
                    self.discover(discovery::Source::Hue);
                }
            }
            Report::Obs(ok, t) => {
                self.st.borrow_mut().obs_connected = ok;
                let ui = self.ui();
                let b = ui.global::<Backend>();
                b.set_obs_connected(ok);
                b.set_obs_status(t.into());
                drop(ui);
                if ok {
                    self.link_obs();
                    if self.st.borrow().catalog.obs_scenes.is_empty() {
                        self.discover(discovery::Source::Obs);
                    }
                }
                self.refresh_home();
            }
            Report::Discovered(source, found) => self.discovered(source, found),
            Report::Recording(state) => {
                {
                    let mut st = self.st.borrow_mut();
                    st.recording = state.unwrap_or_default();
                    st.obs_connected = state.is_some();
                }
                let ui = self.ui();
                let b = ui.global::<Backend>();
                b.set_obs_connected(state.is_some());
                b.set_obs_status(if state.is_some() { "Connected to OBS" } else { "OBS is not running" }.into());
                drop(ui);
                self.refresh_home();
                self.tick_displays();
            }
        }
    }
}

/// Fills a list in the window. Rows are updated where they are when the count has not changed: replacing the list
/// would rebuild every control in it, and a click or a drag in progress would be lost.
fn show_rows<T: Clone + PartialEq + 'static>(shown: ModelRc<T>, rows: Vec<T>, replace: impl FnOnce(ModelRc<T>)) {
    if let Some(model) = shown.as_any().downcast_ref::<VecModel<T>>() {
        if model.row_count() == rows.len() {
            for (i, row) in rows.into_iter().enumerate() {
                if model.row_data(i).as_ref() != Some(&row) {
                    model.set_row_data(i, row);
                }
            }
            return;
        }
    }
    replace(ModelRc::from(Rc::new(VecModel::from(rows))));
}

const WELCOMES: [&str; 10] = [
    "Welcome back. The buttons missed you.",
    "Ah, you again. The knobs have been asking.",
    "All systems go, or at least most of them.",
    "Press something. You know you want to.",
    "Your deck is ready. Are you?",
    "Fewer alt-tabs, more snacks.",
    "Warning: may cause excessive button pressing.",
    "Somewhere, a keyboard shortcut is feeling redundant.",
    "Welcome. No buttons were harmed in the making of this page.",
    "Mute buttons: because someone is always eating crisps.",
];

/// Where the mark on a drawn knob points, in degrees from the top. Most encoders click 20 times a turn.
fn knob_angle(turned: i32) -> f32 {
    (turned.rem_euclid(20) * 18) as f32
}

/// The picture for a design that is not on a board yet.
fn draft_render(st: &State, d: &Design) -> i32 {
    let tag = st.forms.get(&d.id).map(|f| f.model).unwrap_or_else(|| st.cfg.designs.iter().find(|(id, _, _)| *id == d.id).and_then(|(_, _, bytes)| Desc::from_bytes(bytes).ok()).and_then(|x| x.model));
    prefab::render_for(tag, Some(d.chip)) as i32
}

/// The half second a flashing mark is lit in.
fn blink_now() -> bool {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).is_ok_and(|t| (t.as_millis() / 500) % 2 == 0)
}

/// One choice made on the Devices page, applied to the form.
fn wiz_set(f: &mut wizard::Form, kind: &str, v: i32, kinds_for_screen: &[usize]) {
    let screen = || if v <= 0 { None } else { kinds_for_screen.get(v as usize - 1).copied() };
    match kind {
        "role" => {
            f.role = [1, 2, 3][v.clamp(0, 2) as usize];
            if f.role == 2 {
                // A media display has no keys: forget any that were typed.
                f.matrix = false;
                f.key_pins.clear();
                f.matrix_rows.clear();
                f.matrix_cols.clear();
                f.rows.clear();
                f.cols.clear();
            }
        }
        "matrix" => f.matrix = v == 1,
        "diode" => f.diode = v.clamp(0, 2) as u8,
        "pages" => f.pages = v.clamp(1, 8) as u8,
        "indicator" => f.indicator = v.clamp(0, 3) as u8,
        "ledlow" => f.led_low = v == 1,
        "encrev" => f.enc_reverse = v == 1,
        "enchalf" => f.enc_half = v == 1,
        "sliderinv" => f.slider_invert = v == 1,
        "beep" => f.buzzer_beep = v == 1,
        "sounds" => f.buzzer_sounds = v == 1,
        "ledfill" => f.led_fill = v == 1,
        "screen" => match screen() {
            Some(i) => f.set_screen_choice(&wizard::SCREEN_CHOICES[i]),
            None => f.set_screen(None),
        },
        "orient" => f.set_orientation(0, v.max(0) as usize),
        k if k.starts_with("xorient") => {
            if let Ok(n) = k["xorient".len()..].parse::<usize>() {
                f.set_orientation(n + 1, v.max(0) as usize);
            }
        }
        k if k.starts_with("xscreen") => {
            if let Ok(n) = k["xscreen".len()..].parse::<usize>() {
                f.set_extra_choice(n, screen().map(|i| &wizard::SCREEN_CHOICES[i]));
            }
        }
        _ => {}
    }
}

/// Puts the value window near the bottom middle of the screen on Windows (above the taskbar), and keeps it from
/// taking focus or mouse clicks. Elsewhere it goes to the top left corner, where it is out of the way.
#[cfg(windows)]
fn overlay_place(w: &slint::Window) {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowLongPtrW, SystemParametersInfoW, GWL_EXSTYLE, LWA_ALPHA,
        SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };
    let size = w.size();
    let mut work = RECT::default();
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_ok();
    if ok {
        let x = work.left + (work.right - work.left - size.width as i32) / 2;
        let y = work.bottom - size.height as i32 - (60.0 * w.scale_factor()) as i32;
        w.set_position(slint::PhysicalPosition::new(x, y));
    }
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(h) = w.window_handle().window_handle() {
        if let RawWindowHandle::Win32(win) = h.as_raw() {
            let hwnd = HWND(win.hwnd.get() as *mut _);
            unsafe {
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                let want = (WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT).0 as isize;
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | want);
                let _ = SetLayeredWindowAttributes(hwnd, windows::Win32::Foundation::COLORREF(0), 240, LWA_ALPHA);
            }
        }
    }
}

#[cfg(not(windows))]
fn overlay_place(w: &slint::Window) {
    w.set_position(slint::PhysicalPosition::new(24, 24));
}

/// A virtual deck for screenshots and for trying the window without hardware.
fn demo_deck(cfg: &mut Config) -> Found {
    use opendesk_device::{PAGE_NEXT, MOD_CTRL};
    let mut desc = Desc::factory_promicro();
    desc.name = "Demo deck".into();
    desc.pages = 2;
    desc.encoders = vec![opendesk_device::descriptor::Encoder { a: 11, b: 12, button: NONE, reverse: false, half_steps: false }];
    let caps = Caps {
        protocol: 2,
        id: "DEMO".into(),
        name: "Demo deck".into(),
        fw: "demo".into(),
        chip: "rp2040".into(),
        keys: 15,
        pages: 2,
        encoders: 1,
        sliders: 2,
        slot_size: 32,
        slots: 256,
        role: 1,
        ..Caps::default()
    };
    let mut slots = vec![Action::None; caps.used_slots()];
    let sample = [
        Action::Media(0x00CD),
        Action::Media(0x00B5),
        Action::Media(0x00B6),
        Action::Media(0x00E9),
        Action::Media(0x00EA),
        Action::Media(0x00E2),
        Action::App,
        Action::App,
        Action::App,
        Action::App,
        Action::App,
        Action::Page(PAGE_NEXT),
        Action::Text("hello".into()),
        Action::Key { mods: MOD_CTRL, code: 0x06 },
    ];
    for (i, a) in sample.into_iter().enumerate() {
        slots[i] = a;
    }
    for (slot, kind) in [(6, "obs.record"), (7, "obs.stream"), (8, "discord.mute"), (9, "discord.deafen"), (10, "launch")] {
        let arg = if kind == "launch" { "notepad" } else { "x" };
        cfg.set_pc("DEMO", slot, PcAction { kind: kind.into(), arg: arg.into() });
    }
    // Mapped to OBS, which is not connected in a demo: moving it changes nothing real.
    cfg.set_slider("DEMO", 0, PcAction { kind: "obs.input".into(), arg: "Mic/Aux".into() });
    // Mapped to Discord's speakers, which is not connected in a demo: turning it changes nothing real.
    cfg.set_encoder("DEMO", 0, config::EncoderMap { kind: "discord.output".into(), arg: String::new(), step: 5 });
    cfg.set_label("DEMO", 13, "Copy");
    cfg.set_icon("DEMO", 13, Some(icons::IconSpec { bg: "3B8CFF".into(), bg2: "A56BFF".into(), border: "FFFFFF".into(), size: 2, text: "x3".into(), ..icons::IconSpec::new("content_copy", "FFFFFF") }));
    cfg.set_icon("DEMO", 12, Some(icons::IconSpec::new("celebration", "F5A524")));
    cfg.set_label("DEMO", 12, "Greet");
    Found { id: "DEMO".into(), port: "demo".into(), caps, desc, slots }
}

fn auto_launch() -> Option<auto_launch::AutoLaunch> {
    let exe = std::env::current_exe().ok()?;
    auto_launch::AutoLaunchBuilder::new()
        .set_app_name("OpenDesk")
        .set_app_path(exe.to_str()?)
        .set_args(&["--minimized"])
        .build()
        .ok()
}

/// `opendesk --flash promicro COM5` / `--flash pico COM8` installs the bundled firmware on the named port without
/// opening the window. `--flash promicro bootloader` (or `pico bootloader`) uses a board already waiting in its
/// bootloader. A port is always named; nothing is picked automatically.
fn flash_from_cli(args: &[String]) -> bool {
    let Some(i) = args.iter().position(|a| a == "--flash") else { return false };
    let (Some(kind), Some(port)) = (args.get(i + 1), args.get(i + 2)) else {
        eprintln!("usage: opendesk --flash <promicro|pico> <port|bootloader>");
        return true;
    };
    let chip = match kind.as_str() {
        "promicro" => Chip::ProMicro,
        "pico" => Chip::Pico,
        _ => {
            eprintln!("unknown board kind {kind}");
            return true;
        }
    };
    let Some(busy) = flasher::BusyGuard::new() else { return true };
    let port = (port != "bootloader").then(|| port.as_str());
    match flasher::install(&busy, chip, port, flasher::Image::Normal, &mut |s| println!("{s}")) {
        Ok(()) => println!("OK: firmware installed"),
        Err(e) => println!("FAILED: {e}"),
    }
    true
}

fn main() {
    if flash_from_cli(&std::env::args().collect::<Vec<_>>()) {
        return;
    }
    // One copy only: a second launch would fight over the serial ports.
    // `--allow-multiple` is for development (a test copy next to the real one with its own settings).
    let instance = if std::env::args().any(|a| a == "--allow-multiple") {
        None
    } else {
        single_instance::SingleInstance::new("opendesk-8c1f2a").ok()
    };
    if instance.as_ref().is_some_and(|i| !i.is_single()) {
        return;
    }
    let minimized = std::env::args().any(|a| a == "--minimized");

    let ui = MainWindow::new().expect("window");
    let table = keys::key_table();
    let cfg = Config::load();
    {
        let b = ui.global::<Backend>();
        let names: Vec<SharedString> = table.iter().map(|(n, _)| n.as_str().into()).collect();
        b.set_key_names(ModelRc::from(Rc::new(VecModel::from(names))));
        let media: Vec<SharedString> = keys::MEDIA.iter().map(|(n, _)| (*n).into()).collect();
        b.set_media_names(ModelRc::from(Rc::new(VecModel::from(media))));
        App::show_kinds(&b, "pc");
        b.set_keylight_host(cfg.keylight_host.as_str().into());
        b.set_ha_url(cfg.ha.url.as_str().into());
        b.set_ha_token(cfg.ha.token.as_str().into());
        b.set_hue_ip(cfg.hue.ip.as_str().into());
        b.set_hue_paired(!cfg.hue.user.is_empty());
        b.set_hue_status(if cfg.hue.user.is_empty() { "Not paired" } else { "Paired" }.into());
        b.set_palette(ModelRc::from(Rc::new(VecModel::from(icons::PALETTE.iter().map(|h| icons::color(h)).collect::<Vec<_>>()))));
        b.set_obs_host(cfg.obs.host.as_str().into());
        b.set_obs_port(cfg.obs.port.to_string().into());
        b.set_obs_password(cfg.obs.password.as_str().into());
        b.set_discord_client_id(cfg.discord.client_id.as_str().into());
        b.set_discord_secret(cfg.discord.client_secret.as_str().into());
        b.set_start_hidden(cfg.start_hidden);
        b.set_update_auto(!cfg.updates_off);
        let pick = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.subsec_nanos() as usize);
        b.set_welcome(WELCOMES[pick % WELCOMES.len()].into());
        b.set_collapsed(cfg.sidebar_collapsed);
        b.set_opt_brightness(cfg.screen_brightness.unwrap_or(100) as f32);
        b.set_opt_sounds(!cfg.sounds_off);
        b.set_opt_feedback(cfg.value_feedback as i32);
        b.set_autostart(auto_launch().and_then(|a| a.is_enabled().ok()).unwrap_or(false));
        b.set_version(env!("CARGO_PKG_VERSION").into());
        b.set_config_path(config::path().map(|p| p.display().to_string()).unwrap_or_default().into());
    }

    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (msg_tx, msg_rx) = mpsc::channel::<Msg>();
    // A demo shows a virtual deck only, and never opens a real deck's serial port.
    if !std::env::args().any(|a| a == "--demo") {
        let (dev_tx, dev_rx) = mpsc::channel();
        devices::spawn(dev_tx, cmd_rx);
        let fwd = msg_tx.clone();
        std::thread::spawn(move || {
            while let Ok(m) = dev_rx.recv() {
                if fwd.send(Msg::Device(m)).is_err() {
                    break;
                }
            }
        });
    }
    let demo_tx = msg_tx.clone();
    let jobs_tx = msg_tx.clone();
    let jobs = integrations::spawn(move |r| drop(jobs_tx.send(Msg::Report(r))), cfg.obs.clone(), cfg.discord.clone(), integrations::SmartSettings { keylight_host: cfg.keylight_host.clone(), ha: cfg.ha.clone(), hue: cfg.hue.clone() });

    let tray = tray::Tray::new();
    let hide_on_close = tray.is_some();
    let start_hidden = tray.is_some() && (minimized || cfg.start_hidden);

    let app = Rc::new(App {
        ui: ui.as_weak(),
        st: RefCell::new(State {
            devs: Vec::new(),
            cur: 0,
            sel: None,
            toast_until: None,
            discord: discord::State::default(),
            cfg,
            want_dev: None,
            quiet_saves: 0,
            quiet_done: String::new(),
            sp_sel: 0,
            sp_opt: 0,
            sp_scr: 0,
            designs: Vec::new(),
            forms: HashMap::new(),
            wiz_sel: 0,
            wiz_write_to: 0,
            wiz_focus: None,
            metrics: display::spawn_metrics(),
            obs_connected: false,
            recording: Default::default(),
            watching_recording: false,
            catalog: discovery::Catalog::default(),
            finding: Vec::new(),
            find_errors: Vec::new(),
            cats: Vec::new(),
            sl_ids: Vec::new(),
            enc_ids: Vec::new(),
            pc_choices: Vec::new(),
            cap_sizes: HashMap::new(),
            learn: None,
            update: None,
            style: None,
            setup_boards: Vec::new(),
            test_after: None,
            pending_guided: None,
            plugins: Vec::new(),
            teach: None,
            test_dev: None,
            guided_draft: None,
            ed_icon: None,
            picker_tab: 0,
            sel_slider: None,
            sel_encoder: None,
            enc_pending: HashMap::new(),
            slider_pending: HashMap::new(),
            volume: volume::spawn({
                let tx = msg_tx.clone();
                move |l| drop(tx.send(Msg::Report(Report::Level("Volume".into(), l))))
            }),
        }),
        table,
        cmd: cmd_tx,
        overlay: ValueOverlay::new().expect("overlay"),
        overlay_timer: Timer::default(),
        messages: msg_tx.clone(),
        jobs,
        tray,
        icon_cache: RefCell::new(HashMap::new()),
    });
    {
        // Saved designs come back as drafts.
        let mut st = app.st.borrow_mut();
        let designs: Vec<Design> = st
            .cfg
            .designs
            .iter()
            .map(|(id, chip, _)| Design { id: id.clone(), chip: if chip == "rp2040" { Chip::Pico } else { Chip::ProMicro } })
            .collect();
        st.designs = designs;
    }
    app.fill_categories(0);
    app.refresh_ui();
    app.update_derived();
    app.wiz_show();
    app.discover_all();

    let b = ui.global::<Backend>();
    {
        let a = app.clone();
        b.on_select(move |i| a.select(i));
        let a = app.clone();
        b.on_select_device(move |i| a.select_device(i));
        let a = app.clone();
        b.on_select_slider(move |i| a.select_slider(i));
        let a = app.clone();
        b.on_select_encoder(move |i| a.select_encoder(i));
        let a = app.clone();
        b.on_encoder_changed(move || a.encoder_changed());
        let a = app.clone();
        b.on_encoder_save(move || a.encoder_save());
        let a = app.clone();
        b.on_slider_changed(move || a.slider_changed());
        let a = app.clone();
        b.on_slider_save(move || a.slider_save());
        let a = app.clone();
        b.on_select_page(move |i| a.select_page(i));
        let a = app.clone();
        b.on_rename_device(move |i, n| a.rename_device(i, &n));
        let a = app.clone();
        b.on_changed(move || a.on_changed());
        let a = app.clone();
        b.on_save(move || a.save());
        let a = app.clone();
        b.on_save_all(move || a.save_all());
        let a = app.clone();
        b.on_fw_update(move || a.fw_update());
        let a = app.clone();
        b.on_wiz_screen_add(move || a.wiz_screen_add());
        let a = app.clone();
        b.on_wiz_screen_remove(move |k| a.wiz_screen_remove(k));
        let a = app.clone();
        b.on_sp_select(move |i| a.sp_select(i));
        let a = app.clone();
        b.on_sp_screen(move |n| a.sp_screen(n));
        let a = app.clone();
        b.on_sp_mode(move |f, p| a.sp_mode(f, p));
        let a = app.clone();
        b.on_sp_option(move |d| a.sp_option(d));
        let a = app.clone();
        b.on_sp_add_page(move || a.sp_add_page());
        let a = app.clone();
        b.on_sp_del_page(move || a.sp_del_page());
        let a = app.clone();
        b.on_sp_rename(move |t| a.sp_rename(&t));
        let a = app.clone();
        b.on_sp_add_row(move || a.sp_add_row());
        let a = app.clone();
        b.on_sp_del_row(move |i| a.sp_del_row(i));
        let a = app.clone();
        b.on_sp_move_row(move |i, d| a.sp_move_row(i, d));
        let a = app.clone();
        b.on_sp_row_kind(move |i, k| a.sp_row_kind(i, k));
        let a = app.clone();
        b.on_sp_row_text(move |i, t| a.sp_row_text(i, &t));
        let a = app.clone();
        b.on_sp_row_metric(move |i, m| a.sp_row_metric(i, m));
        let a = app.clone();
        b.on_sp_row_style(move |i, s| a.sp_row_style(i, s));
        let a = app.clone();
        b.on_sp_row_arg(move |i, t| a.sp_row_arg(i, &t));
        let a = app.clone();
        b.on_sp_reset(move || a.sp_reset());
        let a = app.clone();
        b.on_discard_changes(move || a.discard_changes());
        let a = app.clone();
        b.on_revert(move || a.load_editor());
        let a = app.clone();
        b.on_reset_defaults(move || a.reset_defaults());
        let a = app.clone();
        b.on_unmap_all(move || a.unmap_all());
        let a = app.clone();
        b.on_capture(move |t, c, s, al, m| a.capture(&t, c, s, al, m));
        let a = app.clone();
        b.on_obs_apply(move || a.obs_apply());
        let a = app.clone();
        b.on_discord_apply(move || a.discord_apply());
        b.on_smart_apply({ let a = app.clone(); move || a.smart_apply() });
        b.on_ha_test({ let a = app.clone(); move || a.ha_test() });
        b.on_hue_pair({ let a = app.clone(); move || a.hue_pair() });
        b.on_category_picked({ let a = app.clone(); move || a.on_category_picked() });
        let a = app.clone();
        b.on_settings_changed(move || a.settings_changed());
        let a = app.clone();
        b.on_pc_choice_picked(move |i| a.pc_choice_picked(i));
        let a = app.clone();
        b.on_pc_refresh(move || a.pc_refresh());
        let a = app.clone();
        b.on_test_refresh(move || a.refresh_test());
        let a = app.clone();
        b.on_test_calibrate(move |enc, i, low, high, log| a.test_calibrate(enc, i, low, high, log));
        let a = app.clone();
        b.on_print_start(move || a.refresh_print_keys());
        let a = app.clone();
        b.on_test_travel(move |i, end, bend| a.test_travel(i, end, bend));
        let a = app.clone();
        b.on_step_changed(move || {
            a.st.borrow_mut().wiz_focus = None;
            a.wiz_show();
        });
        let a = app.clone();
        b.on_test_teach(move |i, what| a.test_teach(i, what));
        let a = app.clone();
        b.on_learn_start(move |pins| a.learn_start(pins));
        let a = app.clone();
        b.on_learn_cancel(move || a.learn_cancel());
        let a = app.clone();
        b.on_update_check(move || a.update_check(true));
        let a = app.clone();
        b.on_update_now(move || a.update_now());
        let a = app.clone();
        b.on_update_auto_changed(move |on| a.update_auto(on));
        let a = app.clone();
        b.on_style_show(move || a.style_show());
        let a = app.clone();
        b.on_style_start(move |i| a.style_start(i));
        let a = app.clone();
        b.on_style_pick_range(move |i| a.style_pick_range(i));
        let a = app.clone();
        b.on_style_skip(move || a.style_change(false));
        let a = app.clone();
        b.on_style_undo(move || a.style_change(true));
        let a = app.clone();
        b.on_style_write(move || a.style_write());
        let a = app.clone();
        b.on_style_close(move || a.style_close());
        let a = app.clone();
        b.on_style_restore(move || a.style_restore());
        let a = app.clone();
        b.on_plugin_toggle(move |i| a.plugin_toggle(i));
        let a = app.clone();
        b.on_plugin_setting(move |i, k, t| a.plugin_setting(i, k, &t));
        let a = app.clone();
        b.on_plugin_add(move || {
            a.plugin_add()
        });
        let a = app.clone();
        b.on_plugin_reload(move || {
            a.plugin_note("");
            a.plugins_reload()
        });
        let a = app.clone();
        b.on_plugin_folder(move || a.plugin_folder());
        let a = app.clone();
        b.on_plugin_example(move || a.plugin_example());
        app.plugins_reload();
        let a = app.clone();
        b.on_learn_skip(move || a.learn_skip());
        let a = app.clone();
        b.on_test_start(move || a.test_start(None));
        let a = app.clone();
        b.on_test_pick(move |i| a.test_pick(i));
        let a = app.clone();
        b.on_test_close(move || a.test_close());
        let a = app.clone();
        b.on_guided_start(move |c| a.guided_start(c));
        let a = app.clone();
        b.on_guided_end(move |keep| a.guided_end(keep));
        let a = app.clone();
        b.on_guided_test(move || a.guided_test());
        let a = app.clone();
        b.on_wipe_device(move || a.wipe_device());
        let a = app.clone();
        b.on_learn_undo(move || a.learn_undo());
        let a = app.clone();
        b.on_learn_write(move || a.learn_write());
        let a = app.clone();
        b.on_print_cycle(move |i| a.print_cycle(i));
        let a = app.clone();
        b.on_print_make(move |w, h, g, colour, all| a.print_make(&w, &h, &g, colour, all));
        b.on_open_link(|url| drop(integrations::launch(&url)));
        let (a, avatar_tx) = (app.clone(), msg_tx.clone());
        let demo = std::env::args().any(|x| x == "--demo");
        let asked = std::cell::Cell::new(false);
        b.on_credits_shown(move || {
            if let Some(path) = avatar::cached() {
                a.show_avatar(&path);
            } else if !demo && !asked.replace(true) {
                let tx = avatar_tx.clone();
                std::thread::spawn(move || {
                    if let Some(path) = avatar::fetch() {
                        drop(tx.send(Msg::Avatar(path)));
                    }
                });
            }
        });
        let a = app.clone();
        b.on_sidebar_toggle(move || {
            let ui = a.ui();
            let b = ui.global::<Backend>();
            let collapsed = !b.get_collapsed();
            b.set_collapsed(collapsed);
            let mut st = a.st.borrow_mut();
            st.cfg.sidebar_collapsed = collapsed;
            st.cfg.save();
        });
        let a = app.clone();
        b.on_options_changed(move || a.options_changed());
        let a = app.clone();
        b.on_export_config(move || a.export_config());
        let a = app.clone();
        b.on_icon_open(move || a.icon_open());
        let a = app.clone();
        b.on_icon_close(move || a.icon_close());
        let a = app.clone();
        b.on_icon_search(move |q| a.fill_picker(&q));
        let a = app.clone();
        b.on_icon_pick(move |n| a.icon_pick(&n));
        let a = app.clone();
        b.on_icon_clear(move || a.icon_clear());
        let a = app.clone();
        b.on_icon_fg(move |i| a.icon_color(0, i));
        let a = app.clone();
        b.on_icon_bg(move |i| a.icon_color(1, i));
        let a = app.clone();
        b.on_icon_bg2(move |i| a.icon_color(2, i));
        let a = app.clone();
        b.on_icon_border(move |i| a.icon_color(3, i));
        let a = app.clone();
        b.on_icon_size(move |i| a.icon_size(i));
        let a = app.clone();
        b.on_icon_text(move |t| a.icon_text(&t));
        let a = app.clone();
        b.on_icon_import(move || a.icon_import());
        let a = app.clone();
        b.on_icon_tab(move |t| a.icon_tab(t));
        let a = app.clone();
        b.on_wiz_select(move |i| a.wiz_select(i));
        let a = app.clone();
        b.on_wiz_focus(move |s, i| a.wiz_focus(s, i));
        let a = app.clone();
        b.on_wiz_pin_click(move |p| a.wiz_pin_click(p));
        let a = app.clone();
        b.on_wiz_edit(move |s, i, t| a.wiz_edit(s, i, &t));
        let a = app.clone();
        b.on_wiz_choice(move |k, v| a.wiz_choice(&k, v));
        let a = app.clone();
        b.on_wiz_write(move || {
            a.wiz_write();
        });
        let a = app.clone();
        b.on_wiz_revert(move || a.wiz_revert());
        let a = app.clone();
        b.on_wiz_test_screen(move || a.wiz_test_screen());
        let a = app.clone();
        b.on_wiz_new(move |c| a.wiz_new(c));
        let a = app.clone();
        b.on_wiz_delete(move || a.wiz_delete());
        let a = app.clone();
        b.on_import_config(move || a.import_config());
    }

    // Closing the window hides it to the tray; without a tray it quits.
    ui.window().on_close_requested(move || {
        if !hide_on_close {
            let _ = slint::quit_event_loop();
        }
        CloseRequestResponse::HideWindow
    });

    let timer = Timer::default();
    {
        let a = app.clone();
        let mut ticks = 0u32;
        timer.start(TimerMode::Repeated, Duration::from_millis(25), move || {
            ticks += 1;
            if ticks % 4 == 0 {
                a.flush_sliders();
                a.flush_encoders();
            }
            while let Ok(m) = msg_rx.try_recv() {
                a.handle(m);
            }
            if let Some(t) = &a.tray {
                for e in t.poll() {
                    match e {
                        tray::TrayAction::Open => a.show_window(),
                        tray::TrayAction::Quit => {
                            let _ = slint::quit_event_loop();
                        }
                    }
                }
            }
            let expired = a.st.borrow().toast_until.is_some_and(|t| Instant::now() >= t);
            if expired {
                a.st.borrow_mut().toast_until = None;
                a.ui().global::<Backend>().set_toast(SharedString::new());
            }
        });
    }

    // Media Display decks are redrawn twice a second.
    let display_timer = Timer::default();
    {
        let a = app.clone();
        display_timer.start(TimerMode::Repeated, Duration::from_millis(500), move || a.tick_displays());
    }

    // Look for a newer version shortly after starting, then daily while it runs.
    let update_first = Timer::default();
    let update_daily = Timer::default();
    if !std::env::args().any(|a| a == "--demo") {
        let a = app.clone();
        update_first.start(TimerMode::SingleShot, Duration::from_secs(5), move || {
            if !a.st.borrow().cfg.updates_off {
                a.update_check(false);
            }
        });
        let a = app.clone();
        update_daily.start(TimerMode::Repeated, Duration::from_secs(24 * 60 * 60), move || {
            if !a.st.borrow().cfg.updates_off {
                a.update_check(false);
            }
        });
    }

    // `--page 1` opens straight to a page (0 Keys, 1 Integrations, 2 Settings); handy for screenshots.
    let args: Vec<String> = std::env::args().collect();
    // `--demo` shows a virtual deck with sample keys (for screenshots; run it with its own APPDATA).
    if args.iter().any(|a| a == "--demo") {
        #[allow(unused_mut)]
        let mut found = demo_deck(&mut app.st.borrow_mut().cfg);
        // `--demo-is N` makes the demo deck say it is model range N (0 Classic to 4 Nano); `--demo-custom` adds to it.
        if let Some(range) = args.iter().position(|a| a == "--demo-is").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<u8>().ok()) {
            found.caps.chip = "rp2040".into();
            found.caps.fw = format!("pico-{}.0", flasher::BUNDLED);
            found.caps.mute = true;
            found.caps.model = Some(opendesk_device::descriptor::ModelTag { range, custom: args.iter().any(|a| a == "--demo-custom") });
        }
        // `--demo-mix` makes it a deck of sliders only, with no keys or knobs.
        if args.iter().any(|a| a == "--demo-mix") {
            found.caps.keys = 0;
            found.caps.encoders = 0;
            found.slots.clear();
            found.desc.keys = opendesk_device::descriptor::Keys::Direct(Vec::new());
            found.desc.encoders.clear();
            found.desc.grid = (0, 0);
        }
        // `--demo-display` makes the demo deck a Media Display with a 16x8 character screen.
        if args.iter().any(|a| a == "--demo-display") {
            found.caps.role = 2;
            found.caps.cols = 16;
            found.caps.rows = 8;
            found.desc.role = 2;
            found.desc.screen = Some(opendesk_device::descriptor::Screen::Oled { kind: 1, addr: 0x3C, sda: 4, scl: 5, flip: false });
            // `--demo-two` gives it a second screen: a 20x4 character LCD next to the OLED.
            if args.iter().any(|a| a == "--demo-two") {
                found.caps.cells = vec![(16, 8), (20, 4)];
                found.desc.more_screens = vec![opendesk_device::descriptor::Screen::CharI2c { addr: 0x27, cols: 20, rows: 4, sda: 4, scl: 5 }];
            }
            // `--demo-lcd` makes it a 20x4 character LCD instead.
            if args.iter().any(|a| a == "--demo-lcd") {
                found.caps.cols = 20;
                found.caps.rows = 4;
                found.desc.screen = Some(opendesk_device::descriptor::Screen::CharI2c { addr: 0x27, cols: 20, rows: 4, sda: 4, scl: 5 });
            }
        }
        let _ = demo_tx.send(Msg::Device(DevMsg::Connected(Box::new(found))));
        let _ = demo_tx.send(Msg::Device(DevMsg::Slider("DEMO".into(), 0, 700)));
        let _ = demo_tx.send(Msg::Device(DevMsg::Slider("DEMO".into(), 1, 300)));
        if let Some(k) = args.iter().position(|a| a == "--demo-key").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<usize>().ok()) {
            app.st.borrow_mut().sel = Some(k);
        }
        if args.iter().any(|a| a == "--demo-encoder") {
            app.st.borrow_mut().sel_encoder = Some(0);
        }
        if args.iter().any(|a| a == "--demo-slider") {
            app.st.borrow_mut().sel_slider = Some(0);
        }
        if args.iter().any(|a| a == "--demo-picker") {
            app.st.borrow_mut().sel = Some(0);
            app.icon_open();
        }
    }
    if args.iter().any(|a| ["--demo-key", "--demo-encoder", "--demo-slider", "--demo-picker", "--demo-draft", "--demo-quick"].contains(&a.as_str())) {
        ui.global::<Backend>().set_page(0);
    }
    for flag in ["--demo-icon", "--demo-print", "--demo-test", "--demo-wizard"] {
        let Some(at) = args.iter().position(|a| a == flag) else { continue };
        let step: i32 = args.get(at + 1).and_then(|v| v.parse().ok()).unwrap_or(1);
        let a = app.clone();
        Timer::single_shot(Duration::from_millis(1500), move || {
            let ui = a.ui();
            let b = ui.global::<Backend>();
            match flag {
                "--demo-icon" => {
                    b.set_page(0);
                    a.select(13);
                    a.icon_open();
                }
                "--demo-print" => {
                    b.set_page(0);
                    a.refresh_print_keys();
                    a.print_cycle(0);
                    b.set_print_open(true);
                }
                "--demo-test" => {
                    b.set_page(2);
                    a.test_start(Some("DEMO".into()));
                }
                _ => {
                    b.set_page(2);
                    a.wiz_new(1);
                    a.wiz_choice("clear", 0);
                    for (kind, times) in [("keys", 6), ("enc", 2), ("slider", 2)] {
                        for _ in 0..times {
                            a.wiz_choice(kind, 1);
                        }
                    }
                    if step == 2 {
                        a.wiz_choice("addgroup", 1);
                    }
                    b.set_device_step(step);
                }
            }
        });
    }
    // `--demo-learn 14` opens the press-each-button window and presses that many keys (screenshots and checks).
    if let Some(n) = args.iter().position(|a| a == "--demo-learn").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<usize>().ok()) {
        let a = app.clone();
        Timer::single_shot(Duration::from_millis(1500), move || {
            let Some(desc) = a.st.borrow().dev().map(|d| d.desc.clone()) else { return };
            a.st.borrow_mut().learn = Some(Learn { dev: "DEMO".into(), probe: None, places: desc.positions(), got: Vec::new(), original: desc, done: false });
            a.ui().global::<Backend>().set_learn_open(true);
            a.learn_show();
            for key in 0..n {
                a.learn_press("DEMO", key);
            }
            a.learn_press("DEMO", 0);
        });
    }
    if args.iter().any(|a| a == "--demo-turn") {
        let tx = demo_tx.clone();
        Timer::single_shot(Duration::from_millis(1500), move || {
            let _ = tx.send(Msg::Device(DevMsg::Rotate("DEMO".into(), 0, 5)));
            let _ = tx.send(Msg::Device(DevMsg::Rotate("DEMO".into(), 1, -3)));
        });
    }
    // `--demo-update 9.9.9` shows that version as waiting.
    if let Some(v) = args.iter().position(|a| a == "--demo-update").and_then(|i| args.get(i + 1)) {
        let (a, version) = (app.clone(), v.clone());
        Timer::single_shot(Duration::from_millis(1500), move || a.update_found(Ok(Some(update::Release { version: version.clone(), installer: None })), false));
    }
    // `--demo-style` opens "What are you building?"; `--demo-range N` shows that range; `--demo-model N --demo-found K`
    // shows model N being detected with K keys found.
    if args.iter().any(|a| a == "--demo-style") {
        let a = app.clone();
        let number = |flag: &str| args.iter().position(|x| x == flag).and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<usize>().ok());
        let (range, model, found) = (number("--demo-range"), number("--demo-model"), number("--demo-found").unwrap_or(0));
        Timer::single_shot(Duration::from_millis(1500), move || {
            a.style_show();
            if let Some(range) = range {
                a.style_pick_range(range as i32);
            }
            if let Some(p) = model.and_then(|m| prefab::PREFABS.get(m)) {
                let mut detect = prefab::Detect::new(p);
                for pin in 0..found.min(p.keys()) {
                    detect.connection(pin as u8, 255);
                }
                a.st.borrow_mut().style = Some(Style { detect, board: "DEMO".into(), chip: p.chip, slots: None, phase: StylePhase::Watching, result: None });
                a.style_refresh();
            }
        });
    }
    if args.iter().any(|a| a == "--demo-quick") {
        let a = app.clone();
        Timer::single_shot(Duration::from_millis(1500), move || {
            a.select(1);
            a.ui().global::<Backend>().set_quick_step(1);
        });
    }
    if let Some(p) = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()) {
        ui.global::<Backend>().set_page(p);
    }

    // `--demo-draft` stages two edits through the real editor code once the demo deck is up (screenshots).
    if args.iter().any(|a| a == "--demo-draft") {
        let a = app.clone();
        Timer::single_shot(Duration::from_millis(1500), move || {
            for (key, label, cat, kind) in [(5, "Scene", 7usize, 0), (14, "Light", 9, 0)] {
                a.select(key);
                {
                    let ui = a.ui();
                    let b = ui.global::<Backend>();
                    drop(b);
                    a.fill_categories(cat);
                }
                a.on_category_picked();
                {
                    let ui = a.ui();
                    let b = ui.global::<Backend>();
                    b.set_ed_pc_index(kind);
                    b.set_ed_label(label.into());
                    b.set_ed_pc_arg("Gameplay".into());
                }
                a.on_changed();
                a.save();
            }
            a.select(5);
        });
    }

    // `--demo-value` shows the value overlay a moment after start (screenshots).
    if args.iter().any(|a| a == "--demo-value") {
        let a = app.clone();
        Timer::single_shot(Duration::from_millis(1500), move || a.show_value("Volume", 0.73));
    }

    // `--tab 3` opens that tab of the Integrations page (screenshots).
    if args.iter().any(|a| a == "--screen-tab") {
        ui.global::<Backend>().set_dev_tab(1);
    }
    if let Some(t) = args.iter().position(|a| a == "--tab").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()) {
        ui.global::<Backend>().set_int_tab(t);
    }

    // `--device 1` selects the second deck once it connects (screenshots).
    if let Some(d) = args.iter().position(|a| a == "--device").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<usize>().ok()) {
        app.st.borrow_mut().want_dev = Some(d);
    }

    if !start_hidden {
        ui.show().expect("show");
    }
    slint::run_event_loop_until_quit().expect("event loop");
    if app.st.borrow().learn.as_ref().is_some_and(|l| l.probe.is_some()) {
        app.learn_cancel();
        std::thread::sleep(Duration::from_millis(800));
    }
    drop(instance);
}

#[cfg(test)]
mod show_rows_tests {
    use super::*;

    #[test]
    fn a_list_of_the_same_length_is_updated_in_place() {
        let shown: ModelRc<i32> = ModelRc::from(Rc::new(VecModel::from(vec![1, 2])));
        let mut replaced = None;
        show_rows(shown.clone(), vec![1, 5], |m| replaced = Some(m));
        assert!(replaced.is_none(), "the same list stays");
        assert_eq!(shown.iter().collect::<Vec<_>>(), [1, 5]);
        show_rows(shown, vec![1, 5, 9], |m| replaced = Some(m));
        assert_eq!(replaced.map(|m| m.row_count()), Some(3));
    }
}
