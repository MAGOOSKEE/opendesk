//! Listens to ONE named deck and prints the key index of every press, so the physical order of the keys can
//! be compared with the order the firmware numbers them in. Read only: it sends nothing but the hello.
//!
//!     cargo run -p opendesk-device --example watch_keys -- COM5 60
//!
//! The port is required on purpose; it never guesses which board to open. The second argument is the number
//! of seconds to listen (default 60).

use opendesk_device::{Deck, Event};
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(port) = args.first() else {
        eprintln!("usage: watch_keys <port> [seconds]");
        std::process::exit(2);
    };
    let seconds: u64 = args.get(1).and_then(|v| v.parse().ok()).unwrap_or(60);
    let mut deck = Deck::open(port).unwrap_or_else(|e| {
        eprintln!("cannot open {port}: {e}");
        std::process::exit(1);
    });
    println!("connected: protocol {}, {} keys. Press the keys in order.", deck.caps.protocol, deck.caps.keys);
    let until = Instant::now() + Duration::from_secs(seconds);
    let mut order: Vec<usize> = Vec::new();
    while Instant::now() < until {
        match deck.poll() {
            Ok(events) => {
                for e in events {
                    if let Event::Down(i) = e {
                        println!("press {}: key index {i}", order.len() + 1);
                        order.push(i);
                    }
                }
            }
            Err(e) => {
                eprintln!("lost the deck: {e}");
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("ORDER {:?}", order);
}
