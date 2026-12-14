//! Installs the OpenDesk firmware on a board from the app.
//!
//! * Pro Micro (ATmega32U4 with the Caterina bootloader): the board is told to restart into its bootloader by
//!   opening its port at 1200 baud, then the program is sent with the AVR109 protocol and read back to check it.
//! * Raspberry Pi Pico: the board is put into BOOTSEL mode (the same 1200 baud touch, or the button) and shows up as
//!   a drive; the UF2 file is copied onto it and the board restarts by itself.
//!
//! Nothing here picks a board on its own: callers name the port, or the user has put one board in its bootloader.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The firmware built from `firmware/promicro` and `firmware/pico` (see `firmware/bin/README.md`).
pub const PROMICRO_HEX: &str = include_str!("../../../firmware/bin/promicro-v2.hex");
pub const PICO_UF2: &[u8] = include_bytes!("../../../firmware/bin/pico-v2.uf2");
/// The setup firmware (`firmware/setup`), on a board only while its wiring is being found.
pub const PROMICRO_SETUP_HEX: &str = include_str!("../../../firmware/bin/promicro-setup.hex");
pub const PICO_SETUP_UF2: &[u8] = include_bytes!("../../../firmware/bin/pico-setup.uf2");

/// Which of the bundled programs to install.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Image {
    Normal,
    Setup,
}
/// The version of the bundled firmware, shown in the window.
pub const BUNDLED: &str = "2.5";

/// True when a hello `fw=` string such as `promicro-2.1.0` names a version at least as new as the bundled firmware.
pub fn firmware_is_current(fw: &str) -> bool {
    let ver = fw.rsplit('-').next().unwrap_or("");
    let num = |s: &str| s.parse::<u32>().unwrap_or(0);
    let mut it = ver.split('.');
    let have = (num(it.next().unwrap_or("")), num(it.next().unwrap_or("")));
    let mut want = BUNDLED.split('.');
    have >= (num(want.next().unwrap_or("")), num(want.next().unwrap_or("")))
}

/// True while a board is being flashed, so the device scan leaves its ports alone.
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn busy() -> bool {
    BUSY.load(Ordering::SeqCst)
}

/// Held for as long as a board is being flashed.
pub struct BusyGuard;

impl BusyGuard {
    pub fn new() -> Option<BusyGuard> {
        BUSY.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).ok().map(|_| BusyGuard)
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::SeqCst);
    }
}

// ---------------------------------------------------------------- Intel HEX

/// Turns an Intel HEX file into the program bytes, starting at address 0. Gaps are filled with 0xFF.
pub fn parse_hex(text: &str) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::new();
    let mut base: usize = 0;
    let mut seen_end = false;
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let bad = |what: &str| format!("hex file line {}: {what}", n + 1);
        let body = line.strip_prefix(':').ok_or_else(|| bad("does not start with a colon"))?;
        if body.len() < 10 || body.len() % 2 != 0 || !body.is_ascii() {
            return Err(bad("is the wrong length"));
        }
        let bytes: Vec<u8> = (0..body.len() / 2)
            .map(|i| u8::from_str_radix(&body[i * 2..i * 2 + 2], 16).map_err(|_| bad("has a character that is not hex")))
            .collect::<Result<_, _>>()?;
        let len = bytes[0] as usize;
        if bytes.len() != len + 5 {
            return Err(bad("has the wrong number of bytes"));
        }
        if bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b)) != 0 {
            return Err(bad("fails its checksum"));
        }
        let addr = ((bytes[1] as usize) << 8) | bytes[2] as usize;
        let data = &bytes[4..4 + len];
        match bytes[3] {
            0 => {
                let start = base + addr;
                if out.len() < start + len {
                    out.resize(start + len, 0xFF);
                }
                out[start..start + len].copy_from_slice(data);
            }
            1 => {
                seen_end = true;
                break;
            }
            2 if len == 2 => base = (((data[0] as usize) << 8) | data[1] as usize) << 4,
            4 if len == 2 => base = (((data[0] as usize) << 8) | data[1] as usize) << 16,
            3 | 5 => {}
            t => return Err(bad(&format!("has a record type ({t}) that is not supported"))),
        }
    }
    if !seen_end {
        return Err("hex file has no end record".into());
    }
    if out.is_empty() {
        return Err("hex file holds no program".into());
    }
    Ok(out)
}

// ---------------------------------------------------------------- AVR109 (Caterina)

/// What the programmer needs from a serial connection. A real port implements it, and so does the fake used in tests.
pub trait Link {
    fn send(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn recv(&mut self, n: usize) -> io::Result<Vec<u8>>;
}

/// The bootloader of the ATmega32U4 starts at 0x7000, so a program has to fit below it.
pub const PROMICRO_FLASH_LIMIT: usize = 28 * 1024;

fn expect(link: &mut dyn Link, cmd: &[u8], reply: &[u8], what: &str) -> Result<(), String> {
    link.send(cmd).map_err(|e| format!("{what}: {e}"))?;
    let got = link.recv(reply.len()).map_err(|e| format!("{what}: no answer from the bootloader ({e})"))?;
    if got == reply {
        Ok(())
    } else {
        Err(format!("{what}: the bootloader answered {got:02X?}, expected {reply:02X?}"))
    }
}

/// Writes `image` to flash from address 0 and reads it back. `progress` gets (bytes done, bytes in all) and is
/// called for the write and again for the check, so a bar can go twice across.
pub fn avr109_program(link: &mut dyn Link, image: &[u8], progress: &mut dyn FnMut(usize, usize)) -> Result<(), String> {
    if image.is_empty() {
        return Err("The firmware file is empty.".into());
    }
    if image.len() > PROMICRO_FLASH_LIMIT {
        return Err(format!("The firmware ({} bytes) does not fit below the bootloader.", image.len()));
    }
    link.send(b"S").map_err(|e| e.to_string())?;
    let id = link.recv(7).map_err(|e| format!("No answer from the bootloader ({e})"))?;
    if id != b"CATERIN" {
        return Err(format!("This is not a Caterina bootloader (it said {}).", String::from_utf8_lossy(&id)));
    }
    // Block size the bootloader takes in one go.
    link.send(b"b").map_err(|e| e.to_string())?;
    let b = link.recv(3).map_err(|e| format!("No answer from the bootloader ({e})"))?;
    if b[0] != b'Y' {
        return Err("The bootloader cannot write blocks.".into());
    }
    let block = (((b[1] as usize) << 8) | b[2] as usize).clamp(2, 256);
    expect(link, b"P", b"\r", "Entering programming mode")?;

    let total = image.len().div_ceil(block) * block;
    let mut padded = image.to_vec();
    padded.resize(total, 0xFF);

    for (i, chunk) in padded.chunks(block).enumerate() {
        let word = (i * block / 2) as u16;
        expect(link, &[b'A', (word >> 8) as u8, word as u8], b"\r", "Setting the address")?;
        let mut cmd = vec![b'B', (block >> 8) as u8, block as u8, b'F'];
        cmd.extend_from_slice(chunk);
        expect(link, &cmd, b"\r", "Writing the program")?;
        progress((i + 1) * block, total);
    }

    // Read it back and compare.
    for (i, chunk) in padded.chunks(block).enumerate() {
        let word = (i * block / 2) as u16;
        expect(link, &[b'A', (word >> 8) as u8, word as u8], b"\r", "Setting the address")?;
        link.send(&[b'g', (block >> 8) as u8, block as u8, b'F']).map_err(|e| e.to_string())?;
        let back = link.recv(block).map_err(|e| format!("Reading the program back failed ({e})"))?;
        if back != chunk {
            return Err(format!("The program read back from the board differs near byte {}.", i * block));
        }
        progress(total + (i + 1) * block, total * 2);
    }

    expect(link, b"L", b"\r", "Leaving programming mode")?;
    // Start the new program.
    expect(link, b"E", b"\r", "Starting the program")?;
    Ok(())
}

struct PortLink(Box<dyn serialport::SerialPort>);

impl Link for PortLink {
    fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        use std::io::Write;
        self.0.write_all(bytes)?;
        self.0.flush()
    }

    fn recv(&mut self, n: usize) -> io::Result<Vec<u8>> {
        use std::io::Read;
        let mut buf = vec![0u8; n];
        self.0.read_exact(&mut buf)?;
        Ok(buf)
    }
}

/// USB ids a Pro Micro style board shows while its bootloader is running.
pub fn is_caterina(vid: u16, pid: u16) -> bool {
    matches!((vid, pid), (0x1B4F, 0x9205) | (0x1B4F, 0x9203) | (0x1B4F, 0x9207) | (0x2341, 0x0036) | (0x2341, 0x8036) | (0x2A03, 0x0036))
}

fn bootloader_port() -> Option<String> {
    serialport::available_ports().ok()?.into_iter().find_map(|p| match p.port_type {
        serialport::SerialPortType::UsbPort(u) if is_caterina(u.vid, u.pid) => Some(p.port_name),
        _ => None,
    })
}

/// Opens the port at 1200 baud and lets go of it: boards with an Arduino style core restart into their bootloader.
fn touch_1200(port: &str) -> Result<(), String> {
    let mut p = serialport::new(port, 1200).timeout(Duration::from_millis(200)).open().map_err(|e| format!("Could not open {port}: {e}"))?;
    let _ = p.write_data_terminal_ready(false);
    drop(p);
    Ok(())
}

/// Puts a Pro Micro into its bootloader (if it is not already there) and returns the bootloader's port.
fn enter_caterina(app_port: Option<&str>, say: &mut dyn FnMut(&str)) -> Result<String, String> {
    if let Some(p) = bootloader_port() {
        return Ok(p);
    }
    let Some(app) = app_port else {
        return Err("No board is waiting in its bootloader. Double-tap the reset button and try again.".into());
    };
    say("Restarting the board into its bootloader...");
    // A board can restart while its port is still being opened, which makes the open fail although it worked,
    // so the wait goes on; the failure is only reported if the bootloader never shows up.
    let touched = touch_1200(app);
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(250));
        if let Some(p) = bootloader_port() {
            std::thread::sleep(Duration::from_millis(300));
            return Ok(p);
        }
    }
    let why = touched.err().map(|e| format!(" ({e})")).unwrap_or_default();
    Err(format!("The board did not show up in its bootloader{why}. Try double-tapping its reset button, then Install again."))
}

/// Installs the Pro Micro firmware. `app_port` is the port of the running board, or None when it is already waiting
/// in its bootloader.
pub fn flash_promicro(_busy: &BusyGuard, app_port: Option<&str>, hex: &str, say: &mut dyn FnMut(&str), progress: &mut dyn FnMut(usize, usize)) -> Result<(), String> {
    let image = parse_hex(hex)?;
    let port = enter_caterina(app_port, say)?;
    say("Writing the firmware...");
    let sp = serialport::new(&port, 57_600).timeout(Duration::from_secs(3)).open().map_err(|e| format!("Could not open the bootloader on {port}: {e}"))?;
    let mut link = PortLink(sp);
    avr109_program(&mut link, &image, progress)?;
    say("Done. The board is restarting.");
    Ok(())
}

// ---------------------------------------------------------------- Pico (UF2 drive)

/// A drive that is a Pico waiting for a program: it holds `INFO_UF2.TXT` naming an RP2 chip.
pub fn is_rp2_drive(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("INFO_UF2.TXT")).is_ok_and(|t| t.contains("RPI-RP2") || t.contains("RP2350") || t.contains("RP2040"))
}

fn drive_candidates() -> Vec<PathBuf> {
    let mut v = Vec::new();
    #[cfg(windows)]
    for letter in b'A'..=b'Z' {
        v.push(PathBuf::from(format!("{}:\\", letter as char)));
    }
    #[cfg(target_os = "macos")]
    if let Ok(rd) = std::fs::read_dir("/Volumes") {
        v.extend(rd.flatten().map(|e| e.path()));
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    for base in ["/media", "/run/media", "/mnt"] {
        if let Ok(rd) = std::fs::read_dir(base) {
            for e in rd.flatten() {
                let p = e.path();
                v.push(p.clone());
                // /media/<user>/<label>
                if let Ok(inner) = std::fs::read_dir(&p) {
                    v.extend(inner.flatten().map(|e| e.path()));
                }
            }
        }
    }
    v
}

/// The kind of board that is waiting in its bootloader right now, if there is exactly one kind.
pub fn waiting_board() -> Option<opendesk_device::descriptor::Chip> {
    use opendesk_device::descriptor::Chip;
    match (find_rp2_drive().is_some(), bootloader_port().is_some()) {
        (true, false) => Some(Chip::Pico),
        (false, true) => Some(Chip::ProMicro),
        _ => None,
    }
}

/// Installs one of the bundled programs on a board of this kind. `app_port` is its running port, or None when it is already
/// waiting in its bootloader.
pub fn install(busy: &BusyGuard, chip: opendesk_device::descriptor::Chip, app_port: Option<&str>, image: Image, say: &mut dyn FnMut(&str)) -> Result<(), String> {
    use opendesk_device::descriptor::Chip;
    let setup = image == Image::Setup;
    match chip {
        Chip::ProMicro => flash_promicro(busy, app_port, if setup { PROMICRO_SETUP_HEX } else { PROMICRO_HEX }, say, &mut |_, _| {}),
        Chip::Pico => flash_pico(busy, app_port, if setup { PICO_SETUP_UF2 } else { PICO_UF2 }, say),
    }
}

pub fn find_rp2_drive() -> Option<PathBuf> {
    drive_candidates().into_iter().find(|d| is_rp2_drive(d))
}

/// Installs the Pico firmware. `app_port` is the running board's port, or None when the board is already in BOOTSEL
/// mode (its drive is showing).
pub fn flash_pico(_busy: &BusyGuard, app_port: Option<&str>, uf2: &[u8], say: &mut dyn FnMut(&str)) -> Result<(), String> {
    check_uf2(uf2)?;
    let drive = match find_rp2_drive() {
        Some(d) => d,
        None => {
            let Some(app) = app_port else {
                return Err("No Pico is waiting in BOOTSEL mode. Hold the BOOTSEL button while plugging it in, then try again.".into());
            };
            say("Restarting the Pico into BOOTSEL mode...");
            // The Pico restarts while its port is being opened, so the open can fail although it worked (it did on
            // real hardware); keep waiting for the drive and only mention the failure if it never appears.
            let touched = touch_1200(app);
            let until = Instant::now() + Duration::from_secs(12);
            loop {
                if let Some(d) = find_rp2_drive() {
                    break d;
                }
                if Instant::now() > until {
                    let why = touched.err().map(|e| format!(" ({e})")).unwrap_or_default();
                    return Err(format!("The Pico did not show up as a drive{why}. Hold BOOTSEL while plugging it in, then Install again."));
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        }
    };
    say("Copying the firmware...");
    copy_uf2(&drive, uf2)?;
    say("Done. The Pico is restarting.");
    Ok(())
}

pub fn copy_uf2(drive: &Path, uf2: &[u8]) -> Result<(), String> {
    std::fs::write(drive.join("OpenDesk.uf2"), uf2).map_err(|e| format!("Could not copy to {}: {e}", drive.display()))
}

/// A UF2 file is a list of 512 byte blocks that each start and end with fixed magic numbers.
pub fn check_uf2(data: &[u8]) -> Result<(), String> {
    if data.is_empty() || data.len() % 512 != 0 {
        return Err("The Pico firmware file is damaged.".into());
    }
    for b in data.chunks(512) {
        let word = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        if word(0) != 0x0A32_4655 || word(4) != 0x9E5D_5157 || word(508) != 0x0AB1_6F30 {
            return Err("The Pico firmware file is damaged.".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for a Caterina bootloader on an ATmega32U4.
    struct FakeCaterina {
        flash: Vec<u8>,
        addr: usize,
        inbox: Vec<u8>,
        outbox: Vec<u8>,
        pub exited: bool,
        pub corrupt_reads: bool,
    }

    impl FakeCaterina {
        fn new() -> Self {
            FakeCaterina { flash: vec![0xAA; PROMICRO_FLASH_LIMIT], addr: 0, inbox: Vec::new(), outbox: Vec::new(), exited: false, corrupt_reads: false }
        }

        fn pump(&mut self) {
            loop {
                let Some(&c) = self.inbox.first() else { return };
                let need = match c {
                    b'A' => 3,
                    b'B' if self.inbox.len() >= 4 => 4 + (((self.inbox[1] as usize) << 8) | self.inbox[2] as usize),
                    b'B' => return,
                    b'g' => 4,
                    _ => 1,
                };
                if self.inbox.len() < need {
                    return;
                }
                let cmd: Vec<u8> = self.inbox.drain(..need).collect();
                match cmd[0] {
                    b'S' => self.outbox.extend_from_slice(b"CATERIN"),
                    b'b' => self.outbox.extend_from_slice(&[b'Y', 0x00, 0x80]),
                    b'P' | b'L' => self.outbox.push(b'\r'),
                    b'E' => {
                        self.exited = true;
                        self.outbox.push(b'\r');
                    }
                    b'A' => {
                        self.addr = (((cmd[1] as usize) << 8) | cmd[2] as usize) * 2;
                        self.outbox.push(b'\r');
                    }
                    b'B' => {
                        let data = &cmd[4..];
                        self.flash[self.addr..self.addr + data.len()].copy_from_slice(data);
                        self.addr += data.len();
                        self.outbox.push(b'\r');
                    }
                    b'g' => {
                        let n = ((cmd[1] as usize) << 8) | cmd[2] as usize;
                        let mut d = self.flash[self.addr..self.addr + n].to_vec();
                        if self.corrupt_reads {
                            d[0] ^= 0xFF;
                        }
                        self.addr += n;
                        self.outbox.extend_from_slice(&d);
                    }
                    other => panic!("unexpected command {other:#x}"),
                }
            }
        }
    }

    impl Link for FakeCaterina {
        fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.inbox.extend_from_slice(bytes);
            self.pump();
            Ok(())
        }

        fn recv(&mut self, n: usize) -> io::Result<Vec<u8>> {
            if self.outbox.len() < n {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "timed out"));
            }
            Ok(self.outbox.drain(..n).collect())
        }
    }

    fn ihex(addr: u16, data: &[u8], kind: u8) -> String {
        let mut b = vec![data.len() as u8, (addr >> 8) as u8, addr as u8, kind];
        b.extend_from_slice(data);
        let sum = b.iter().fold(0u8, |a, x| a.wrapping_add(*x));
        b.push(sum.wrapping_neg());
        format!(":{}\n", b.iter().map(|x| format!("{x:02X}")).collect::<String>())
    }

    #[test]
    fn hex_files_are_read_with_gaps_and_checksums() {
        let text = ihex(0, &[1, 2, 3, 4], 0) + &ihex(8, &[9, 9], 0) + &ihex(0, &[], 1);
        assert_eq!(parse_hex(&text).unwrap(), vec![1, 2, 3, 4, 0xFF, 0xFF, 0xFF, 0xFF, 9, 9]);
        // An extended address moves the base.
        let far = ihex(0, &[0, 1], 2) + &ihex(0, &[7], 0) + &ihex(0, &[], 1);
        assert_eq!(parse_hex(&far).unwrap().len(), 0x10 + 1);
        // Damage is noticed.
        let bad = text.replace(":04000000010203", ":04000000010204");
        assert!(parse_hex(&bad).unwrap_err().contains("checksum"));
        assert!(parse_hex("garbage").unwrap_err().contains("colon"));
        assert!(parse_hex(&ihex(0, &[1], 0)).unwrap_err().contains("end record"));
        assert!(parse_hex(&ihex(0, &[], 1)).unwrap_err().contains("no program"));
    }

    #[test]
    fn the_bundled_promicro_firmware_is_a_valid_program_that_fits() {
        let image = parse_hex(PROMICRO_HEX).unwrap();
        assert!(image.len() > 8 * 1024 && image.len() <= PROMICRO_FLASH_LIMIT, "{} bytes", image.len());
        // The ATmega32U4 starts with a jump (RJMP 0xCxxx or JMP 0x940C) at its reset vector.
        assert!(image[1] & 0xF0 == 0xC0 || (image[0] == 0x0C && image[1] == 0x94), "{:02X} {:02X}", image[0], image[1]);
    }

    #[test]
    fn the_bundled_pico_firmware_is_a_valid_uf2() {
        check_uf2(PICO_UF2).unwrap();
        assert!(PICO_UF2.len() > 50 * 1024);
        let mut bad = PICO_UF2.to_vec();
        bad[0] ^= 1;
        assert!(check_uf2(&bad).is_err());
        assert!(check_uf2(&bad[..100]).is_err());
    }

    #[test]
    fn programs_and_verifies_through_the_bootloader() {
        let image: Vec<u8> = (0..300u32).map(|i| (i * 7 + 3) as u8).collect();
        let mut dev = FakeCaterina::new();
        let mut marks = Vec::new();
        avr109_program(&mut dev, &image, &mut |d, t| marks.push((d, t))).unwrap();
        assert_eq!(&dev.flash[..300], &image[..]);
        // The last block is padded with erased bytes, and nothing beyond it is touched.
        assert!(dev.flash[300..384].iter().all(|b| *b == 0xFF));
        assert_eq!(dev.flash[384], 0xAA);
        assert!(dev.exited);
        // Progress goes up to the end twice: once writing, once checking.
        assert_eq!(marks.first(), Some(&(128, 384)));
        assert_eq!(marks.last(), Some(&(768, 768)));
        assert!(marks.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn a_bad_read_back_is_an_error_and_the_program_is_not_started() {
        let mut dev = FakeCaterina::new();
        dev.corrupt_reads = true;
        let err = avr109_program(&mut dev, &[1, 2, 3, 4], &mut |_, _| {}).unwrap_err();
        assert!(err.contains("differs"), "{err}");
        assert!(!dev.exited);
    }

    #[test]
    fn a_wrong_bootloader_or_a_silent_one_is_explained() {
        struct Silent;
        impl Link for Silent {
            fn send(&mut self, _: &[u8]) -> io::Result<()> {
                Ok(())
            }
            fn recv(&mut self, _: usize) -> io::Result<Vec<u8>> {
                Err(io::Error::new(io::ErrorKind::TimedOut, "timed out"))
            }
        }
        assert!(avr109_program(&mut Silent, &[1], &mut |_, _| {}).unwrap_err().contains("No answer"));
        struct Other;
        impl Link for Other {
            fn send(&mut self, _: &[u8]) -> io::Result<()> {
                Ok(())
            }
            fn recv(&mut self, n: usize) -> io::Result<Vec<u8>> {
                Ok(vec![b'X'; n])
            }
        }
        assert!(avr109_program(&mut Other, &[1], &mut |_, _| {}).unwrap_err().contains("not a Caterina"));
        assert!(avr109_program(&mut FakeCaterina::new(), &vec![0; PROMICRO_FLASH_LIMIT + 1], &mut |_, _| {}).unwrap_err().contains("does not fit"));
        assert!(avr109_program(&mut FakeCaterina::new(), &[], &mut |_, _| {}).is_err());
    }

    #[test]
    fn bootloader_ids_are_recognised() {
        assert!(is_caterina(0x1B4F, 0x9205));
        assert!(is_caterina(0x2341, 0x0036));
        assert!(!is_caterina(0x1B4F, 0x9206), "the running OpenDesk board is not its bootloader");
        assert!(!is_caterina(0x2E8A, 0x000A));
    }

    #[test]
    fn a_pico_drive_is_told_by_its_info_file_and_gets_the_firmware() {
        let dir = std::env::temp_dir().join(format!("opendesk-flash-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!is_rp2_drive(&dir));
        std::fs::write(dir.join("INFO_UF2.TXT"), "UF2 Bootloader v3.0\r\nModel: Raspberry Pi RP2\r\nBoard-ID: RPI-RP2\r\n").unwrap();
        assert!(is_rp2_drive(&dir));
        copy_uf2(&dir, PICO_UF2).unwrap();
        assert_eq!(std::fs::read(dir.join("OpenDesk.uf2")).unwrap(), PICO_UF2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn firmware_versions_are_compared() {
        assert!(firmware_is_current("promicro-2.5.0"));
        assert!(firmware_is_current("pico-2.5.1"));
        assert!(firmware_is_current("pico-3.0"));
        assert!(!firmware_is_current("promicro-2.2.0"), "the previous version is not current any more");
        assert!(!firmware_is_current("promicro-2.0.4"));
        assert!(!firmware_is_current("deck-1.0"));
        assert!(!firmware_is_current(""));
    }

    #[test]
    fn only_one_flash_runs_at_a_time() {
        let g = BusyGuard::new().expect("first");
        assert!(busy());
        assert!(BusyGuard::new().is_none());
        drop(g);
        assert!(!busy());
    }
}
