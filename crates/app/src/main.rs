#![windows_subsystem = "windows"]

mod config;
mod devices;
mod discord;
mod integrations;
mod keys;
mod obs;
mod tray;

use config::{Config, PcAction};
use devices::{Cmd, Found, Msg as DevMsg};
use integrations::{Job, Report};
use opendesk_device::descriptor::NONE;
use opendesk_device::{
    max_text, Action, Caps, Descriptor, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN, PAGE_GOTO, PAGE_NEXT, PAGE_PREV,
};
use slint::{CloseRequestResponse, ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

slint::include_modules!();

enum Msg {
    Device(DevMsg),
    Report(Report),
}

/// A connected deck as the window knows it.
struct Dev {
    id: String,
    port: String,
    caps: Caps,
    desc: Descriptor,
    slots: Vec<Action>,
    pending: HashMap<usize, Action>,
    page: usize,
    down: Vec<bool>,
    sliders: Vec<u16>,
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
            page: 0,
            down: vec![false; keys],
            sliders: vec![0; sliders],
        }
    }

    fn slot(&self, input: usize) -> usize {
        self.caps.slot_index(self.page, input)
    }

    fn action(&self, input: usize) -> Action {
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
    reset_armed: bool,
    toast_until: Option<Instant>,
    discord: discord::State,
    cfg: Config,
    /// Deck to switch to once it has connected (the `--device` option).
    want_dev: Option<usize>,
}

impl State {
    fn dev(&self) -> Option<&Dev> {
        self.devs.get(self.cur)
    }
}

struct App {
    ui: slint::Weak<MainWindow>,
    st: RefCell<State>,
    table: Vec<(String, u8)>,
    cmd: Sender<Cmd>,
    jobs: Sender<Job>,
    tray: Option<tray::Tray>,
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
        KeyInfo {
            title: if label.is_empty() { title } else { label.to_string() }.into(),
            subtitle: sub.into(),
            kind,
            pressed: dev.down.get(input).copied().unwrap_or(false),
            selected: st.sel == Some(input),
            warn,
            caption: caption.into(),
            input: input as i32,
        }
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
                selected: i == st.cur,
            })
            .collect();
        b.set_devices(ModelRc::from(Rc::new(VecModel::from(infos))));
        b.set_connected(!st.devs.is_empty());
        b.set_has_device(!st.devs.is_empty());
        b.set_status(
            match st.devs.len() {
                0 => "Looking for a deck...".to_string(),
                1 => format!("{} connected on {}", st.cfg.display_name(&st.devs[0].id, &st.devs[0].caps.name), st.devs[0].port),
                n => format!("{n} decks connected"),
            }
            .into(),
        );

        let Some(dev) = st.dev() else {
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
        b.set_keys(ModelRc::from(Rc::new(VecModel::from(keys))));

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
                extras.push(KeyInfo { title: "No button".into(), subtitle: "".into(), kind: 0, pressed: false, selected: false, warn: false, caption: format!("E{n}").into(), input: -1 });
            }
            extras.push(self.tile(&st, dev, dev.caps.keys + 2 * e, format!("E{n} R")));
        }
        b.set_extras(ModelRc::from(Rc::new(VecModel::from(extras))));

        let pages: Vec<PageInfo> = (0..dev.caps.pages)
            .map(|p| PageInfo { label: format!("Page {}", p + 1).into(), active: p == dev.page })
            .collect();
        b.set_pages(ModelRc::from(Rc::new(VecModel::from(pages))));
        let mut targets: Vec<SharedString> = vec!["Next page".into(), "Previous page".into()];
        targets.extend((0..dev.caps.pages).map(|p| SharedString::from(format!("Go to page {}", p + 1))));
        b.set_page_targets(ModelRc::from(Rc::new(VecModel::from(targets))));

        b.set_selected(st.sel.map_or(-1, |i| i as i32));
        b.set_selected_name(st.sel.map(|i| dev.input_name(i)).unwrap_or_default().into());
        drop(st);
        drop(ui);
        self.refresh_sliders();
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
                    .map(|(i, v)| SliderInfo { name: format!("Slider {}", i + 1).into(), value: *v as f32 / 1023.0 })
                    .collect()
            })
            .unwrap_or_default();
        ui.global::<Backend>().set_sliders(ModelRc::from(Rc::new(VecModel::from(list))));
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
        b.set_ed_pc_index(integrations::kind_index(&pc.kind) as i32);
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
        b.set_ed_label(st.cfg.label(&dev.id, slot).into());
        b.set_dirty(false);
        b.set_message(SharedString::new());
        drop(st);
        drop(ui);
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
        let hint = integrations::KINDS.get(b.get_ed_pc_index().max(0) as usize).map_or("", |k| k.hint);
        b.set_pc_hint(hint.into());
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
            st.reset_armed = false;
        }
        self.load_editor();
        self.refresh_ui();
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
            let kind = integrations::KINDS.get(b.get_ed_pc_index().max(0) as usize);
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
                let needs_arg = integrations::KINDS.iter().any(|k| k.id == pc.kind && !k.hint.is_empty());
                if needs_arg && pc.arg.trim().is_empty() {
                    return self.set_message("This action needs a value. Fill in the box above.");
                }
            }
            _ => {}
        }
        {
            let mut st = self.st.borrow_mut();
            st.cfg.set_label(&dev_id, slot, &label);
            if action == Action::App {
                st.cfg.set_pc(&dev_id, slot, pc);
            }
            st.cfg.save();
            let cur = st.cur;
            if let Some(d) = st.devs.get_mut(cur) {
                d.pending.insert(slot, action.clone());
            }
        }
        let _ = self.cmd.send(Cmd::Write { dev: dev_id, slot, action });
    }

    fn reset_defaults(&self) {
        let (armed, dev) = {
            let mut st = self.st.borrow_mut();
            let was = st.reset_armed;
            st.reset_armed = !was;
            (was, st.dev().map(|d| d.id.clone()))
        };
        let Some(dev) = dev else { return };
        if armed {
            self.st.borrow_mut().reset_armed = false;
            let _ = self.cmd.send(Cmd::Reset(dev));
            self.set_message("Restoring the default key map...");
        } else {
            self.set_message("Click Reset all keys again to replace every key on this deck with the factory map.");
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
            (d.action(input) == Action::App).then(|| {
                let pc = st.cfg.pc_action(&d.id, d.slot(input));
                (pc.kind, pc.arg)
            })
        };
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
        }
    }

    fn handle_device(&self, m: DevMsg) {
        match m {
            DevMsg::Connected(found) => {
                {
                    let mut st = self.st.borrow_mut();
                    let dev = Dev::new(*found);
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
                self.refresh_ui();
                self.load_editor();
            }
            DevMsg::Disconnected(id) => {
                {
                    let mut st = self.st.borrow_mut();
                    st.devs.retain(|d| d.id != id);
                    st.cur = st.cur.min(st.devs.len().saturating_sub(1));
                    st.sel = None;
                }
                if let Some(t) = &self.tray {
                    let none = self.st.borrow().devs.is_empty();
                    t.set_tooltip(if none { "OpenDesk: no deck" } else { "OpenDesk" });
                }
                self.refresh_ui();
            }
            DevMsg::Down(id, i) => {
                {
                    let mut st = self.st.borrow_mut();
                    if let Some(d) = st.devs.iter_mut().find(|d| d.id == id) {
                        if let Some(x) = d.down.get_mut(i) {
                            *x = true;
                        }
                    }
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
                let input = {
                    let st = self.st.borrow();
                    st.devs.iter().find(|d| d.id == id).map(|d| d.caps.keys + 2 * e + usize::from(n < 0))
                };
                if let Some(input) = input {
                    self.run_pc(&id, input, n.unsigned_abs() as usize);
                }
            }
            DevMsg::Slider(id, i, v) => {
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
                }
                if changed_current {
                    self.refresh_sliders();
                }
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
                self.refresh_ui();
                self.toast("Saved");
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
                self.refresh_ui();
            }
            Report::Obs(ok, t) => {
                let ui = self.ui();
                let b = ui.global::<Backend>();
                b.set_obs_connected(ok);
                b.set_obs_status(t.into());
            }
        }
    }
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

fn main() {
    // One copy only: a second launch would fight over the serial ports.
    let instance = single_instance::SingleInstance::new("opendesk-8c1f2a").ok();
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
        let pc: Vec<SharedString> = integrations::KINDS.iter().map(|k| k.label.into()).collect();
        b.set_pc_kinds(ModelRc::from(Rc::new(VecModel::from(pc))));
        b.set_obs_host(cfg.obs.host.as_str().into());
        b.set_obs_port(cfg.obs.port.to_string().into());
        b.set_obs_password(cfg.obs.password.as_str().into());
        b.set_discord_client_id(cfg.discord.client_id.as_str().into());
        b.set_discord_secret(cfg.discord.client_secret.as_str().into());
        b.set_start_hidden(cfg.start_hidden);
        b.set_autostart(auto_launch().and_then(|a| a.is_enabled().ok()).unwrap_or(false));
        b.set_version(env!("CARGO_PKG_VERSION").into());
        b.set_config_path(config::path().map(|p| p.display().to_string()).unwrap_or_default().into());
    }

    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (msg_tx, msg_rx) = mpsc::channel::<Msg>();
    {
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
    let jobs = integrations::spawn(move |r| drop(msg_tx.send(Msg::Report(r))), cfg.obs.clone(), cfg.discord.clone());

    let tray = tray::Tray::new();
    let hide_on_close = tray.is_some();
    let start_hidden = tray.is_some() && (minimized || cfg.start_hidden);

    let app = Rc::new(App {
        ui: ui.as_weak(),
        st: RefCell::new(State {
            devs: Vec::new(),
            cur: 0,
            sel: None,
            reset_armed: false,
            toast_until: None,
            discord: discord::State::default(),
            cfg,
            want_dev: None,
        }),
        table,
        cmd: cmd_tx,
        jobs,
        tray,
    });
    app.refresh_ui();
    app.update_derived();

    let b = ui.global::<Backend>();
    {
        let a = app.clone();
        b.on_select(move |i| a.select(i));
        let a = app.clone();
        b.on_select_device(move |i| a.select_device(i));
        let a = app.clone();
        b.on_select_page(move |i| a.select_page(i));
        let a = app.clone();
        b.on_rename_device(move |i, n| a.rename_device(i, &n));
        let a = app.clone();
        b.on_changed(move || a.on_changed());
        let a = app.clone();
        b.on_save(move || a.save());
        let a = app.clone();
        b.on_revert(move || a.load_editor());
        let a = app.clone();
        b.on_reset_defaults(move || a.reset_defaults());
        let a = app.clone();
        b.on_capture(move |t, c, s, al, m| a.capture(&t, c, s, al, m));
        let a = app.clone();
        b.on_obs_apply(move || a.obs_apply());
        let a = app.clone();
        b.on_discord_apply(move || a.discord_apply());
        let a = app.clone();
        b.on_settings_changed(move || a.settings_changed());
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
        timer.start(TimerMode::Repeated, Duration::from_millis(25), move || {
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

    // `--page 1` opens straight to a page (0 Keys, 1 Integrations, 2 Settings); handy for screenshots.
    let args: Vec<String> = std::env::args().collect();
    if let Some(p) = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()) {
        ui.global::<Backend>().set_page(p);
    }

    // `--device 1` selects the second deck once it connects (screenshots).
    if let Some(d) = args.iter().position(|a| a == "--device").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<usize>().ok()) {
        app.st.borrow_mut().want_dev = Some(d);
    }

    if !start_hidden {
        ui.show().expect("show");
    }
    slint::run_event_loop_until_quit().expect("event loop");
    drop(instance);
}
