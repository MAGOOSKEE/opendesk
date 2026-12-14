//! Writes a test configuration to ONE named board, or erases it back to the built in default.
//!
//!     cargo run -p opendesk-device --example configure -- COM8 show
//!     cargo run -p opendesk-device --example configure -- COM8 demo     (3 pages, 2 encoders, 1 slider)
//!     cargo run -p opendesk-device --example configure -- COM8 page 2   (switch page, print the events)
//!     cargo run -p opendesk-device --example configure -- COM8 oled     (keys off GP4/GP5, SSD1306 on GP4/GP5, 2 pages)
//!     cargo run -p opendesk-device --example configure -- COM8 display  (like oled, but the Media Display role)
//!     cargo run -p opendesk-device --example configure -- COM8 text     (clear the screen and draw sample text and a bar)
//!     cargo run -p opendesk-device --example configure -- COM8 factory  (erase the stored configuration)
//!
//! The port is required on purpose: this writes to the board's memory, so it never guesses which one.

use opendesk_device::descriptor::{Encoder, Indicator, Keys, Screen, Slider, NONE};
use opendesk_device::{Chip, Deck, Descriptor};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(port), Some(what)) = (args.first(), args.get(1)) else {
        eprintln!("usage: configure <port> show|demo|factory");
        std::process::exit(2);
    };
    let mut deck = Deck::open(port).unwrap_or_else(|e| {
        eprintln!("cannot open {port}: {e}");
        std::process::exit(1);
    });
    println!("hello: {:?}", deck.caps);
    if deck.caps.protocol < 2 {
        eprintln!("this board runs v1 firmware; nothing to configure");
        std::process::exit(1);
    }
    match what.as_str() {
        "show" => {
            let d = deck.read_descriptor().expect("read descriptor");
            println!("{d:#?}");
            println!("problems: {:?}", d.check(deck.caps.chip_kind().unwrap_or(Chip::Pico), Some(deck.caps.slots)));
        }
        "demo" => {
            let mut d = deck.read_descriptor().expect("read descriptor");
            d.name = "Demo".into();
            d.pages = 3;
            d.indicator = Indicator::None;
            d.encoders = vec![
                Encoder { a: 11, b: 12, button: 13, reverse: false, half_steps: false },
                Encoder { a: 21, b: 22, button: NONE, reverse: false, half_steps: false },
            ];
            d.sliders = vec![Slider { pin: 27, invert: false }];
            let chip = deck.caps.chip_kind().unwrap_or(Chip::Pico);
            let problems = d.check(chip, Some(deck.caps.slots));
            for p in &problems {
                println!("{}: {}", if p.error { "ERROR" } else { "warning" }, p.text);
            }
            if problems.iter().any(|p| p.error) {
                std::process::exit(1);
            }
            deck.write_descriptor(&d).expect("write descriptor");
            println!("written; the board reboots now");
        }
        "oled" | "display" => {
            let mut d = deck.read_descriptor().expect("read descriptor");
            d.name = if what == "display" { "Media Display".into() } else { "OLED test".into() };
            // Free GP4 and GP5 for the I2C screen: move those two keys to unused pins.
            d.keys = Keys::Direct(vec![2, 3, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 18, 19]);
            if what == "display" {
                d.role = 2;
                d.pages = 1;
                d.indicator = Indicator::None;
            } else {
                d.pages = 2;
                d.indicator = Indicator::Screen;
            }
            d.screen = Some(Screen::Oled { kind: 1, addr: 0x3C, sda: 4, scl: 5, flip: false });
            let chip = deck.caps.chip_kind().unwrap_or(Chip::Pico);
            let problems = d.check(chip, Some(deck.caps.slots));
            for p in &problems {
                println!("{}: {}", if p.error { "ERROR" } else { "warning" }, p.text);
            }
            if problems.iter().any(|p| p.error) {
                std::process::exit(1);
            }
            deck.write_descriptor(&d).expect("write descriptor");
            println!("written; the board reboots now");
        }
        "text" => {
            deck.page_name(0, "Main").expect("name 0");
            deck.page_name(1, "Streaming").expect("name 1");
            deck.text_clear().expect("clear");
            deck.text_write(0, 0, "OpenDesk on Pico").expect("write");
            deck.text_write(2, 0, "CPU").expect("write");
            deck.text_bar(2, 4, 10, 65).expect("bar");
            deck.text_write(4, 0, "Hello from the app").expect("write");
            deck.text_bar(6, 0, 16, 30).expect("bar");
            println!("sent; cols={} rows={}", deck.caps.cols, deck.caps.rows);
        }
        "page" => {
            let n: usize = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(1);
            deck.set_page(n).expect("set page");
            deck.request_page().expect("ask page");
            let until = std::time::Instant::now() + std::time::Duration::from_millis(800);
            while std::time::Instant::now() < until {
                for e in deck.poll().expect("poll") {
                    println!("event: {e:?}");
                }
            }
            deck.set_page(0).expect("back to page 0");
        }
        "factory" => {
            deck.factory_reset_descriptor().expect("erase descriptor");
            println!("erased; the board reboots into its default");
        }
        other => {
            eprintln!("unknown action {other}");
            std::process::exit(2);
        }
    }
    let _ = Descriptor::factory_promicro;
}
