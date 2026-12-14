//! Owns every connected deck on one thread: finds them, reconnects after unplugging, applies commands
//! and turns their input into messages for the window.

use opendesk_device::{Action, Caps, Deck, Descriptor, Error, Event};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

pub enum Cmd {
    Write { dev: String, slot: usize, action: Action },
    Reset(String),
    SetPage { dev: String, page: usize },
    WriteDescriptor { dev: String, desc: Descriptor },
    ScreenTest(String),
    /// Play a UI sound on a deck's buzzer (see `docs/PROTOCOL-v2.md`).
    Sound { dev: String, id: u8 },
    /// Screen brightness or backlight, 0 to 255.
    Brightness { dev: String, level: u8 },
    /// Stop or let a deck type its own actions (input testing).
    Mute { dev: String, on: bool },
    /// Install the bundled firmware on this deck (it restarts, and is found again once it is back).
    Flash(String),
    /// Install it on the one board waiting in its bootloader, which may not run OpenDesk yet.
    FlashNew,
    /// Install the setup firmware on this deck, to find its wiring.
    FlashSetup(String),
    /// Install the setup firmware on the one board waiting in its bootloader.
    FlashNewSetup,
    /// Tell a board on the setup firmware what to look for.
    Probe { dev: String, mode: u8 },
    /// Draw on a screen for the Media Display role.
    Display { dev: String, screen: usize, ops: Vec<crate::display::Op> },
}

/// Everything the window needs to show a deck that just connected.
pub struct Found {
    pub id: String,
    pub port: String,
    pub caps: Caps,
    pub desc: Descriptor,
    pub slots: Vec<Action>,
}

pub enum Msg {
    Connected(Box<Found>),
    Disconnected(String),
    Down(String, usize),
    Up(String, usize),
    Rotate(String, usize, i32),
    Slider(String, usize, u16),
    Page(String, usize),
    Probe(String, u8, u8),
    Moved(String, u8),
    /// Installing firmware failed.
    FlashFailed(String),
    Saved(String, usize),
    ResetDone(String, Vec<Action>),
    Failed(String),
    /// Something worth telling the user that is not an error.
    Notice(String),
    /// Internal: the deck was told to restart and will disconnect.
    Rebooting(String),
}

fn load(d: &mut Deck) -> Result<Found, Error> {
    // The setup firmware has no setup or keys to read.
    if d.caps.setup {
        return Ok(Found { id: d.caps.id.clone(), port: d.port_name.clone(), caps: d.caps.clone(), desc: Descriptor::factory_promicro(), slots: Vec::new() });
    }
    let desc = if d.caps.protocol >= 2 {
        // An unreadable descriptor still lets the keys be edited, on a guessed 3x5 grid.
        d.read_descriptor().unwrap_or_else(|_| Descriptor::factory_promicro())
    } else {
        Descriptor::factory_promicro()
    };
    let slots = d.read_all()?;
    let _ = d.request_page();
    Ok(Found { id: d.caps.id.clone(), port: d.port_name.clone(), caps: d.caps.clone(), desc, slots })
}

pub fn spawn(tx: Sender<Msg>, rx: Receiver<Cmd>) {
    std::thread::spawn(move || run(tx, rx));
}

fn run(tx: Sender<Msg>, rx: Receiver<Cmd>) {
    let mut decks: Vec<Deck> = Vec::new();
    // Ports that answered nothing sensible; do not poke them again for a while.
    let mut bad: HashMap<String, Instant> = HashMap::new();
    let mut last_scan = Instant::now() - Duration::from_secs(10);

    loop {
        if last_scan.elapsed() >= Duration::from_secs(2) && !crate::flasher::busy() {
            last_scan = Instant::now();
            bad.retain(|_, t| t.elapsed() < Duration::from_secs(20));
            let mut skip: Vec<String> = decks.iter().map(|d| d.port_name.clone()).collect();
            skip.extend(bad.keys().cloned());
            for name in opendesk_device::candidate_ports().unwrap_or_default() {
                if skip.contains(&name) {
                    continue;
                }
                let Ok(mut d) = Deck::open(&name) else {
                    bad.insert(name, Instant::now());
                    continue;
                };
                if decks.iter().any(|x| x.caps.id == d.caps.id) {
                    bad.insert(name, Instant::now()); // a second board claiming the same id
                    continue;
                }
                match load(&mut d) {
                    Ok(found) => {
                        let _ = tx.send(Msg::Connected(Box::new(found)));
                        decks.push(d);
                    }
                    Err(_) => {
                        bad.insert(name, Instant::now());
                    }
                }
            }
        }

        let mut cmds = Vec::new();
        match rx.recv_timeout(Duration::from_millis(10)) {
            Ok(c) => cmds.push(c),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        for c in cmds {
            handle(&mut decks, c, &tx);
        }

        decks.retain_mut(|d| {
            let id = d.caps.id.clone();
            match d.poll() {
                Ok(events) => {
                    for e in events {
                        let _ = tx.send(match e {
                            Event::Down(i) => Msg::Down(id.clone(), i),
                            Event::Up(i) => Msg::Up(id.clone(), i),
                            Event::Rotate(e, n) => Msg::Rotate(id.clone(), e, n),
                            Event::Slider(i, v) => Msg::Slider(id.clone(), i, v),
                            Event::Page(p) => Msg::Page(id.clone(), p),
                            Event::Probe(a, b) => Msg::Probe(id.clone(), a, b),
                            Event::Moved(p) => Msg::Moved(id.clone(), p),
                        });
                    }
                    true
                }
                Err(_) => {
                    let _ = tx.send(Msg::Disconnected(id));
                    false
                }
            }
        });

        if decks.is_empty() {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn handle(decks: &mut Vec<Deck>, cmd: Cmd, tx: &Sender<Msg>) {
    match cmd {
        Cmd::Write { dev, slot, action } => {
            let id = dev.clone();
            run_on(decks, &id, tx, move |d| d.write_slot(slot, &action).map(|_| Msg::Saved(dev, slot)));
        }
        Cmd::Reset(dev) => {
            let id = dev.clone();
            run_on(decks, &id, tx, move |d| {
                d.reset_defaults()?;
                Ok(Msg::ResetDone(dev, d.read_all()?))
            });
        }
        Cmd::SetPage { dev, page } => {
            let id = dev.clone();
            run_on(decks, &id, tx, move |d| d.set_page(page).map(|_| Msg::Page(dev, page)));
        }
        Cmd::WriteDescriptor { dev, desc } => {
            let id = dev.clone();
            run_on(decks, &id, tx, move |d| d.write_descriptor(&desc).map(|_| Msg::Rebooting(dev)));
        }
        Cmd::Probe { dev, mode } => run_quiet(decks, &dev, tx, move |d| d.probe(mode)),
        cmd @ (Cmd::Flash(_) | Cmd::FlashSetup(_)) => {
            let image = if matches!(cmd, Cmd::FlashSetup(_)) { crate::flasher::Image::Setup } else { crate::flasher::Image::Normal };
            let (Cmd::Flash(dev) | Cmd::FlashSetup(dev)) = cmd else { return };
            let Some(pos) = decks.iter().position(|d| d.caps.id == dev) else {
                let _ = tx.send(Msg::FlashFailed("That deck is not connected.".into()));
                return;
            };
            let Some(busy) = crate::flasher::BusyGuard::new() else {
                let _ = tx.send(Msg::FlashFailed("A board is already being flashed.".into()));
                return;
            };
            // Let go of the port before the board is restarted.
            let deck = decks.remove(pos);
            let (port, chip) = (deck.port_name.clone(), deck.caps.chip_kind());
            drop(deck);
            let _ = tx.send(Msg::Disconnected(dev));
            match chip {
                Some(chip) => spawn_flash(busy, chip, Some(port), image, tx.clone()),
                None => {
                    let _ = tx.send(Msg::FlashFailed("This board's kind is not known, so its firmware was not touched.".into()));
                }
            }
        }
        cmd @ (Cmd::FlashNew | Cmd::FlashNewSetup) => {
            let image = if matches!(cmd, Cmd::FlashNewSetup) { crate::flasher::Image::Setup } else { crate::flasher::Image::Normal };
            let Some(busy) = crate::flasher::BusyGuard::new() else {
                let _ = tx.send(Msg::Failed("A board is already being flashed.".into()));
                return;
            };
            match crate::flasher::waiting_board() {
                Some(chip) => spawn_flash(busy, chip, None, image, tx.clone()),
                None => {
                    let _ = tx.send(Msg::FlashFailed(
                        "No single board is waiting in bootloader mode. On a Pro Micro double-tap reset; on a Pico hold BOOTSEL while plugging it in.".into(),
                    ));
                }
            }
        }
        Cmd::Sound { dev, id } => run_quiet(decks, &dev, tx, move |d| d.sound(id)),
        Cmd::Mute { dev, on } => run_quiet(decks, &dev, tx, move |d| d.mute(on)),
        Cmd::Brightness { dev, level } => run_quiet(decks, &dev, tx, move |d| {
            for n in 0..d.caps.screen_count().max(1) {
                d.brightness_of(n, level)?;
            }
            Ok(())
        }),
        Cmd::Display { dev, screen, ops } => {
            run_quiet(decks, &dev, tx, move |d| {
                d.select_screen(screen)?;
                for op in &ops {
                    match op {
                        crate::display::Op::Clear => d.text_clear()?,
                        crate::display::Op::Text(r, c, t) => d.text_write(*r, *c, t)?,
                        crate::display::Op::Bar(r, c, w, p) => d.text_bar(*r, *c, *w, *p)?,
                    }
                }
                Ok(())
            });
        }
        Cmd::ScreenTest(dev) => {
            let id = dev.clone();
            run_on(decks, &id, tx, move |d| {
                for p in 0..d.caps.pages {
                    d.page_name(p, &format!("Page {}", p + 1))?;
                }
                let count = d.caps.screen_count().max(1);
                for n in 0..count {
                    d.select_screen(n)?;
                    let (cols, rows) = d.caps.screen_cells(n);
                    d.text_clear()?;
                    d.text_write(0, 0, "OpenDesk")?;
                    d.text_write(1.min(rows.saturating_sub(1)), 0, &format!("Screen {}", n + 1))?;
                    if rows > 3 {
                        d.text_bar(3, 0, cols.clamp(4, 16), 60)?;
                    }
                }
                Ok(Msg::Notice(if count > 1 { format!("Test text sent to all {count} screens.") } else { "Test text sent to the screen.".into() }))
            });
        }
    }
}

/// Flashes on its own thread (it takes ten seconds or so), reporting to the window as it goes.
fn spawn_flash(busy: crate::flasher::BusyGuard, chip: opendesk_device::descriptor::Chip, port: Option<String>, image: crate::flasher::Image, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let mut say = |s: &str| drop(tx.send(Msg::Notice(s.to_string())));
        match crate::flasher::install(&busy, chip, port.as_deref(), image, &mut say) {
            Ok(()) => drop(tx.send(Msg::Notice("Firmware installed. The board restarts and reconnects in a few seconds.".into()))),
            Err(e) => drop(tx.send(Msg::FlashFailed(format!("Firmware update failed: {e}")))),
        }
    });
}

/// Like `run_on`, but a refusal from the deck is not worth telling the user about (used for the frequent
/// screen updates); only a lost connection is reported.
fn run_quiet(decks: &mut Vec<Deck>, id: &str, tx: &Sender<Msg>, f: impl FnOnce(&mut Deck) -> Result<(), Error>) {
    let Some(pos) = decks.iter().position(|d| d.caps.id == id) else { return };
    match f(&mut decks[pos]) {
        Ok(()) | Err(Error::Protocol(_)) => {}
        Err(_) => {
            decks.remove(pos);
            let _ = tx.send(Msg::Disconnected(id.to_string()));
        }
    }
}

/// Runs a command on the deck with this id. A protocol error is reported; any other error means the
/// deck is gone.
fn run_on(decks: &mut Vec<Deck>, id: &str, tx: &Sender<Msg>, f: impl FnOnce(&mut Deck) -> Result<Msg, Error>) {
    let Some(pos) = decks.iter().position(|d| d.caps.id == id) else {
        let _ = tx.send(Msg::Failed("That deck is not connected.".into()));
        return;
    };
    match f(&mut decks[pos]) {
        // A page switch is confirmed by the device's own `P` event, not by us.
        Ok(Msg::Page(..)) => {}
        // The deck restarts into its new setup: forget it now and let the scan find it again.
        Ok(Msg::Rebooting(id)) => {
            decks.remove(pos);
            let _ = tx.send(Msg::Disconnected(id));
            let _ = tx.send(Msg::Notice("Written. The deck is restarting with its new setup...".into()));
        }
        Ok(m) => {
            let _ = tx.send(m);
        }
        Err(Error::Protocol(e)) => {
            let _ = tx.send(Msg::Failed(format!("The deck said: {e}")));
        }
        Err(_) => {
            decks.remove(pos);
            let _ = tx.send(Msg::Disconnected(id.to_string()));
        }
    }
}
