#![windows_subsystem = "windows"]

mod config;
mod discord;
mod integrations;
mod keys;
mod obs;
mod tray;

use config::{Config, PcAction};
use integrations::{Job, Report};
use opendesk_device::{Action, Deck, Event, KEY_COUNT, MAX_TEXT, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN};
use slint::{CloseRequestResponse, ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

slint::include_modules!();

enum Cmd {
    Write(usize, Action),
    Reset,
}

enum Msg {
    Connected(String, Vec<Action>),
    Disconnected,
    Down(usize),
    Up(usize),
    Saved(usize),
    ResetDone(Vec<Action>),
    Failed(String),
    Report(Report),
}

/// Owns the serial port: finds the deck, reconnects after unplugging, and applies commands.
fn worker(rx: Receiver<Cmd>, tx: Sender<Msg>) {
    let mut deck: Option<Deck> = None;
    let mut last_try = Instant::now() - Duration::from_secs(5);
    loop {
        let Some(d) = deck.as_mut() else {
            while rx.try_recv().is_ok() {
                let _ = tx.send(Msg::Failed("The deck is not connected.".into()));
            }
            if last_try.elapsed() >= Duration::from_secs(1) {
                last_try = Instant::now();
                if let Ok(mut d) = Deck::find() {
                    if let Ok(slots) = d.read_all() {
                        let _ = tx.send(Msg::Connected(d.port_name.clone(), slots));
                        deck = Some(d);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };

        let result = match rx.recv_timeout(Duration::from_millis(10)) {
            Ok(Cmd::Write(i, a)) => d.write_slot(i, &a).map(|_| {
                let _ = tx.send(Msg::Saved(i));
            }),
            Ok(Cmd::Reset) => d.reset_defaults().and_then(|_| d.read_all()).map(|s| {
                let _ = tx.send(Msg::ResetDone(s));
            }),
            Err(RecvTimeoutError::Timeout) => Ok(()),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let result = result.and_then(|_| d.poll()).map(|events| {
            for e in events {
                let msg = match e {
                    Event::Down(i) => Msg::Down(i),
                    Event::Up(i) => Msg::Up(i),
                    // Encoders, sliders and pages arrive with the multi page update.
                    Event::Rotate(..) | Event::Slider(..) | Event::Page(_) => continue,
                };
                let _ = tx.send(msg);
            }
        });
        if result.is_err() {
            deck = None;
            let _ = tx.send(Msg::Disconnected);
        }
    }
}

struct State {
    slots: Vec<Action>,
    pending: Vec<Option<Action>>,
    down: [bool; KEY_COUNT],
    selected: Option<usize>,
    connected: bool,
    reset_armed: bool,
    toast_until: Option<Instant>,
    discord: discord::State,
    cfg: Config,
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

    fn refresh_tiles(&self) {
        let st = self.st.borrow();
        let tiles: Vec<KeyInfo> = (0..KEY_COUNT)
            .map(|i| {
                let (title, sub, kind) = keys::summary(&self.table, &st.slots[i], &st.cfg.pc[i]);
                let label = st.cfg.labels[i].trim();
                // Discord keys show the live state instead of the action name.
                let (live, warn) = match (&st.slots[i], st.cfg.pc[i].kind.as_str(), st.discord.connected) {
                    (Action::App, "discord.mute", true) => (Some(if st.discord.mute { "Mic muted" } else { "Mic live" }), st.discord.mute),
                    (Action::App, "discord.deafen", true) => (Some(if st.discord.deaf { "Deafened" } else { "Hearing" }), st.discord.deaf),
                    _ => (None, false),
                };
                let title = live.map(str::to_string).unwrap_or(title);
                KeyInfo {
                    title: if label.is_empty() { title } else { label.to_string() }.into(),
                    subtitle: sub.into(),
                    kind,
                    pressed: st.down[i],
                    selected: st.selected == Some(i),
                    warn,
                }
            })
            .collect();
        let ui = self.ui();
        let b = ui.global::<Backend>();
        b.set_keys(ModelRc::from(Rc::new(VecModel::from(tiles))));
        b.set_selected(st.selected.map_or(-1, |i| i as i32));
        b.set_selected_name(st.selected.map(|i| format!("Key {}", i + 1)).unwrap_or_default().into());
    }

    fn set_message(&self, m: &str) {
        self.ui().global::<Backend>().set_message(m.into());
    }

    fn load_editor(&self, i: usize) {
        let st = self.st.borrow();
        let ui = self.ui();
        let b = ui.global::<Backend>();
        b.set_ed_ctrl(false);
        b.set_ed_shift(false);
        b.set_ed_alt(false);
        b.set_ed_win(false);
        b.set_ed_key_index(0);
        b.set_ed_media_index(0);
        b.set_ed_text(SharedString::new());
        let pc = &st.cfg.pc[i];
        b.set_ed_pc_index(integrations::kind_index(&pc.kind) as i32);
        b.set_ed_pc_arg(pc.arg.as_str().into());
        match &st.slots[i] {
            Action::None => b.set_ed_type(0),
            Action::Key { mods, code } => {
                b.set_ed_type(1);
                b.set_ed_ctrl(mods & MOD_CTRL != 0);
                b.set_ed_shift(mods & MOD_SHIFT != 0);
                b.set_ed_alt(mods & MOD_ALT != 0);
                b.set_ed_win(mods & MOD_WIN != 0);
                b.set_ed_key_index(self.table.iter().position(|(_, c)| c == code).unwrap_or(0) as i32);
            }
            Action::Media(c) => {
                b.set_ed_type(2);
                b.set_ed_media_index(keys::MEDIA.iter().position(|(_, m)| m == c).unwrap_or(0) as i32);
            }
            Action::Text(t) => {
                b.set_ed_type(3);
                b.set_ed_text(t.as_str().into());
            }
            Action::App => b.set_ed_type(4),
            Action::Page(_) => b.set_ed_type(0),
        }
        b.set_ed_label(st.cfg.labels[i].as_str().into());
        b.set_dirty(false);
        b.set_message(SharedString::new());
        drop(st);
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

    fn select(&self, i: i32) {
        if i < 0 || i as usize >= KEY_COUNT {
            return;
        }
        {
            let mut st = self.st.borrow_mut();
            st.selected = Some(i as usize);
            st.reset_armed = false;
        }
        self.load_editor(i as usize);
        self.refresh_tiles();
    }

    fn save(&self) {
        let Some(i) = self.st.borrow().selected else { return };
        let action = self.editor_action();
        let (label, pc) = {
            let ui = self.ui();
            let b = ui.global::<Backend>();
            let kind = integrations::KINDS.get(b.get_ed_pc_index().max(0) as usize);
            (
                b.get_ed_label().to_string(),
                PcAction {
                    kind: kind.map_or(String::new(), |k| k.id.to_string()),
                    arg: b.get_ed_pc_arg().to_string(),
                },
            )
        };
        match &action {
            Action::Key { code: 0, .. } => return self.set_message("Pick a key first."),
            Action::Text(t) if t.chars().count() > MAX_TEXT => {
                self.set_message(&format!("Text is limited to {MAX_TEXT} characters; the rest will be cut."));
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
            st.cfg.labels[i] = label;
            if action == Action::App {
                st.cfg.pc[i] = pc;
            }
            st.cfg.save();
            st.pending[i] = Some(action.clone());
        }
        let _ = self.cmd.send(Cmd::Write(i, action));
    }

    fn reset_defaults(&self) {
        let armed = {
            let mut st = self.st.borrow_mut();
            let was = st.reset_armed;
            st.reset_armed = !was;
            was
        };
        if armed {
            self.st.borrow_mut().reset_armed = false;
            let _ = self.cmd.send(Cmd::Reset);
            self.set_message("Restoring the default key map...");
        } else {
            self.set_message("Click Reset all keys again to replace every key with the factory map (F13-F24 and media keys).");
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

    fn handle(&self, m: Msg) {
        match m {
            Msg::Connected(port, slots) => {
                {
                    let mut st = self.st.borrow_mut();
                    st.slots = slots;
                    st.connected = true;
                }
                let ui = self.ui();
                let b = ui.global::<Backend>();
                b.set_connected(true);
                b.set_status(format!("Deck connected on {port}").into());
                drop(ui);
                if let Some(t) = &self.tray {
                    t.set_tooltip("OpenDesk: deck connected");
                }
                self.refresh_tiles();
                let sel = self.st.borrow().selected;
                if let Some(i) = sel {
                    self.load_editor(i);
                }
            }
            Msg::Disconnected => {
                {
                    let mut st = self.st.borrow_mut();
                    st.connected = false;
                    st.down = [false; KEY_COUNT];
                    st.pending = vec![None; KEY_COUNT];
                }
                let ui = self.ui();
                let b = ui.global::<Backend>();
                b.set_connected(false);
                b.set_status("Deck unplugged. Looking for it...".into());
                drop(ui);
                if let Some(t) = &self.tray {
                    t.set_tooltip("OpenDesk: no deck");
                }
                self.refresh_tiles();
            }
            Msg::Down(i) => {
                let job = {
                    let mut st = self.st.borrow_mut();
                    st.down[i] = true;
                    (st.slots[i] == Action::App).then(|| Job::Run { kind: st.cfg.pc[i].kind.clone(), arg: st.cfg.pc[i].arg.clone() })
                };
                if let Some(j) = job {
                    let _ = self.jobs.send(j);
                }
                self.refresh_tiles();
            }
            Msg::Up(i) => {
                self.st.borrow_mut().down[i] = false;
                self.refresh_tiles();
            }
            Msg::Saved(i) => {
                {
                    let mut st = self.st.borrow_mut();
                    if let Some(a) = st.pending[i].take() {
                        st.slots[i] = a;
                    }
                }
                if self.st.borrow().selected == Some(i) {
                    let ui = self.ui();
                    let b = ui.global::<Backend>();
                    b.set_dirty(false);
                    b.set_message("Saved to the deck.".into());
                }
                self.refresh_tiles();
                self.toast(&format!("Key {} saved", i + 1));
            }
            Msg::ResetDone(slots) => {
                self.st.borrow_mut().slots = slots;
                self.refresh_tiles();
                let sel = self.st.borrow().selected;
                if let Some(i) = sel {
                    self.load_editor(i);
                }
                self.set_message("Factory key map restored.");
            }
            Msg::Failed(e) => {
                self.set_message(&e);
                self.toast(&e);
            }
            Msg::Report(Report::Done(t)) => self.toast(&t),
            Msg::Report(Report::Failed(e)) => self.toast(&e),
            Msg::Report(Report::Discord(d)) => {
                {
                    let ui = self.ui();
                    let b = ui.global::<Backend>();
                    b.set_discord_connected(d.connected);
                    b.set_discord_status(d.status.as_str().into());
                }
                self.st.borrow_mut().discord = d;
                self.refresh_tiles();
            }
            Msg::Report(Report::Obs(ok, t)) => {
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
    // One copy only: a second launch would fight over the serial port.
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
    let (msg_tx, msg_rx) = mpsc::channel();
    let worker_tx = msg_tx.clone();
    std::thread::spawn(move || worker(cmd_rx, worker_tx));
    let jobs = integrations::spawn(move |r| drop(msg_tx.send(Msg::Report(r))), cfg.obs.clone(), cfg.discord.clone());

    let tray = tray::Tray::new();
    let hide_on_close = tray.is_some();
    let start_hidden = tray.is_some() && (minimized || cfg.start_hidden);

    let app = Rc::new(App {
        ui: ui.as_weak(),
        st: RefCell::new(State {
            slots: vec![Action::None; KEY_COUNT],
            pending: vec![None; KEY_COUNT],
            down: [false; KEY_COUNT],
            selected: None,
            connected: false,
            reset_armed: false,
            toast_until: None,
            discord: discord::State::default(),
            cfg,
        }),
        table,
        cmd: cmd_tx,
        jobs,
        tray,
    });
    app.refresh_tiles();
    app.update_derived();

    let b = ui.global::<Backend>();
    {
        let a = app.clone();
        b.on_select(move |i| a.select(i));
        let a = app.clone();
        b.on_changed(move || a.on_changed());
        let a = app.clone();
        b.on_save(move || a.save());
        let a = app.clone();
        b.on_revert(move || {
            let sel = a.st.borrow().selected;
            if let Some(i) = sel {
                a.load_editor(i);
            }
        });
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
        if hide_on_close {
            CloseRequestResponse::HideWindow
        } else {
            let _ = slint::quit_event_loop();
            CloseRequestResponse::HideWindow
        }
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

    if !start_hidden {
        ui.show().expect("show");
    }
    slint::run_event_loop_until_quit().expect("event loop");
    drop(instance);
}
