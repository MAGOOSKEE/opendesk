//! System tray icon. The window hides to the tray when closed; the keys keep working either way
//! because the deck is a normal USB keyboard, and PC keys keep running because this process stays up.

use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub enum TrayAction {
    Open,
    Quit,
}

pub struct Tray {
    open: MenuId,
    quit: MenuId,
    // On Linux the icon lives on its own GTK thread instead.
    #[cfg(not(target_os = "linux"))]
    icon: TrayIcon,
}

fn icon() -> Icon {
    let rgba = include_bytes!("../../../assets/tray-32.rgba").to_vec();
    Icon::from_rgba(rgba, 32, 32).expect("tray icon")
}

fn menu() -> (Menu, MenuId, MenuId) {
    let open = MenuItem::new("Open OpenDesk", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    let _ = menu.append_items(&[&open, &quit]);
    (menu, open.id().clone(), quit.id().clone())
}

fn build(menu: Menu) -> Option<TrayIcon> {
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_icon(icon())
        .with_tooltip("OpenDesk")
        .build()
        .ok()
}

impl Tray {
    #[cfg(not(target_os = "linux"))]
    pub fn new() -> Option<Tray> {
        let (m, open, quit) = menu();
        let icon = build(m)?;
        Some(Tray { open, quit, icon })
    }

    /// Linux tray icons need a GTK main loop, which cannot share a thread with the window's event loop.
    #[cfg(target_os = "linux")]
    pub fn new() -> Option<Tray> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if gtk::init().is_err() {
                let _ = tx.send(None);
                return;
            }
            let (m, open, quit) = menu();
            let Some(icon) = build(m) else {
                let _ = tx.send(None);
                return;
            };
            let _ = tx.send(Some((open, quit)));
            gtk::main();
            drop(icon);
        });
        let (open, quit) = rx.recv().ok()??;
        Some(Tray { open, quit })
    }

    pub fn set_tooltip(&self, text: &str) {
        #[cfg(not(target_os = "linux"))]
        let _ = self.icon.set_tooltip(Some(text));
        #[cfg(target_os = "linux")]
        let _ = text;
    }

    pub fn poll(&self) -> Vec<TrayAction> {
        let mut out = Vec::new();
        while let Ok(e) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                out.push(TrayAction::Open);
            }
        }
        while let Ok(e) = MenuEvent::receiver().try_recv() {
            if e.id == self.open {
                out.push(TrayAction::Open);
            } else if e.id == self.quit {
                out.push(TrayAction::Quit);
            }
        }
        out
    }
}
