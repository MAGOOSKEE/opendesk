//! Direct Discord control over Discord's local IPC (the same channel Rich Presence uses).
//!
//! Needs a free Discord application the user creates themselves: its Client ID and Secret go into
//! OpenDesk, `http://localhost` is added as a redirect, and the user approves one prompt inside
//! Discord. After that OpenDesk can mute and deafen, and always knows the current state.
//!
//! Protocol notes: https://docs.discord.com/developers/topics/rpc

use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

const SCOPES: [&str; 3] = ["rpc", "rpc.voice.read", "rpc.voice.write"];
const REDIRECT_URI: &str = "http://localhost";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub client_id: String,
    pub client_secret: String,
}

/// What the window shows and what the keys reflect.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub connected: bool,
    pub mute: bool,
    pub deaf: bool,
    pub status: String,
    /// Speaker and microphone volume in percent, as Discord reports them.
    pub output_volume: f32,
    pub input_volume: f32,
}

pub enum Job {
    /// New credentials from the window. Also counts as permission to show the approval prompt.
    Configure(Settings),
    ToggleMute,
    ToggleDeafen,
    /// Speaker (`output`) or microphone volume, 0.0 to 1.0 of the normal level.
    Volume { output: bool, level: f32 },
    /// Change the speaker or microphone volume by a step (a fraction of the range), from where it is now.
    VolumeStep { output: bool, delta: f32, calib: crate::calib::Calib },
}

pub enum Event {
    /// A volume the user just changed with an encoder: which one (true for speakers) and the new percentage.
    Level(bool, f32),
    State(State),
    Failed(String),
}

// ---- IPC connection ----

struct Frame {
    op: u32,
    data: Value,
}

pub struct Conn {
    writer: Box<dyn Write + Send>,
    frames: Receiver<Option<Frame>>,
    nonce: u64,
    /// Events that arrived while waiting for a reply.
    backlog: VecDeque<Value>,
}

impl Conn {
    pub fn new(reader: impl Read + Send + 'static, writer: impl Write + Send + 'static) -> Conn {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || read_frames(reader, tx));
        Conn { writer: Box::new(writer), frames: rx, nonce: 0, backlog: VecDeque::new() }
    }

    /// Tries `discord-ipc-0` to `-9` in the places Discord puts them.
    pub fn open() -> io::Result<Conn> {
        #[cfg(windows)]
        {
            for i in 0..10 {
                let path = format!(r"\\?\pipe\discord-ipc-{i}");
                if let Ok(f) = std::fs::OpenOptions::new().read(true).write(true).open(&path) {
                    let f = std::sync::Arc::new(f);
                    return Ok(Conn::new(PipeReader(f.clone()), PipeWriter(f)));
                }
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::net::UnixStream;
            let mut dirs: Vec<PathBuf> = Vec::new();
            for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
                if let Some(d) = std::env::var_os(var) {
                    dirs.push(PathBuf::from(d));
                }
            }
            dirs.push("/tmp".into());
            let mut candidates = Vec::new();
            for d in dirs {
                candidates.push(d.clone());
                // Flatpak and Snap keep it in a sub folder.
                candidates.push(d.join("app/com.discordapp.Discord"));
                candidates.push(d.join("snap.discord"));
            }
            for dir in candidates {
                for i in 0..10 {
                    if let Ok(s) = UnixStream::connect(dir.join(format!("discord-ipc-{i}"))) {
                        let w = s.try_clone()?;
                        return Ok(Conn::new(s, w));
                    }
                }
            }
        }
        Err(io::Error::new(io::ErrorKind::NotFound, "Discord is not running"))
    }

    fn send(&mut self, op: u32, v: &Value) -> Result<(), String> {
        let body = v.to_string();
        let mut buf = Vec::with_capacity(8 + body.len());
        buf.extend_from_slice(&op.to_le_bytes());
        buf.extend_from_slice(&(body.len() as u32).to_le_bytes());
        buf.extend_from_slice(body.as_bytes());
        self.writer.write_all(&buf).and_then(|_| self.writer.flush()).map_err(|_| "Lost the connection to Discord".to_string())
    }

    fn next_frame(&mut self, deadline: Instant) -> Result<Frame, String> {
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            match self.frames.recv_timeout(wait) {
                Ok(Some(f)) => match f.op {
                    3 => self.send(4, &f.data)?, // ping -> pong
                    2 => return Err(f.data["message"].as_str().unwrap_or("Discord closed the connection").to_string()),
                    _ => return Ok(f),
                },
                Ok(None) | Err(RecvTimeoutError::Disconnected) => return Err("Discord closed the connection".into()),
                Err(RecvTimeoutError::Timeout) => return Err("Discord did not answer in time".into()),
            }
        }
    }

    fn handshake(&mut self, client_id: &str) -> Result<(), String> {
        self.send(0, &json!({"v": 1, "client_id": client_id}))?;
        let f = self.next_frame(Instant::now() + Duration::from_secs(5))?;
        if f.data["evt"] == "READY" {
            Ok(())
        } else {
            Err(f.data["message"].as_str().unwrap_or("Discord refused the Client ID").to_string())
        }
    }

    fn request(&mut self, cmd: &str, args: Value, timeout: Duration) -> Result<Value, String> {
        self.nonce += 1;
        let nonce = format!("od{}", self.nonce);
        self.send(1, &json!({"cmd": cmd, "args": args, "nonce": nonce}))?;
        let deadline = Instant::now() + timeout;
        loop {
            let f = self.next_frame(deadline)?;
            if f.data["nonce"] == nonce.as_str() {
                if f.data["evt"] == "ERROR" {
                    let code = f.data["data"]["code"].as_i64().unwrap_or(0);
                    let msg = f.data["data"]["message"].as_str().unwrap_or("Discord reported an error");
                    return Err(format!("{code}: {msg}"));
                }
                return Ok(f.data["data"].clone());
            } else if f.data["evt"].is_string() {
                self.backlog.push_back(f.data);
            }
        }
    }
}

/// Windows serializes calls on one pipe handle, so a blocking read would stop writes from going out.
/// The reader therefore polls for data and only reads when some is waiting.
#[cfg(windows)]
struct PipeReader(std::sync::Arc<std::fs::File>);
#[cfg(windows)]
struct PipeWriter(std::sync::Arc<std::fs::File>);

#[cfg(windows)]
impl Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        use std::os::windows::io::AsRawHandle;
        loop {
            let mut avail = 0u32;
            let ok = unsafe {
                windows_sys::Win32::System::Pipes::PeekNamedPipe(
                    self.0.as_raw_handle() as _,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &mut avail,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            if avail > 0 {
                return (&*self.0).read(buf);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(windows)]
impl Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&*self.0).write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        (&*self.0).flush()
    }
}

fn read_frames(mut r: impl Read, tx: Sender<Option<Frame>>) {
    loop {
        let mut head = [0u8; 8];
        if r.read_exact(&mut head).is_err() {
            let _ = tx.send(None);
            return;
        }
        let op = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        if len > 1 << 20 {
            let _ = tx.send(None);
            return;
        }
        let mut body = vec![0u8; len];
        if r.read_exact(&mut body).is_err() {
            let _ = tx.send(None);
            return;
        }
        let data = serde_json::from_slice(&body).unwrap_or(Value::Null);
        if tx.send(Some(Frame { op, data })).is_err() {
            return;
        }
    }
}

// ---- tokens ----

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub access: String,
    pub refresh: String,
}

fn load_token(path: &PathBuf) -> Option<Token> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut it = text.lines();
    let access = it.next()?.trim().to_string();
    let refresh = it.next().unwrap_or("").trim().to_string();
    (!access.is_empty()).then_some(Token { access, refresh })
}

fn save_token(path: &PathBuf, t: &Token) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, format!("{}\n{}\n", t.access, t.refresh));
}

pub fn token_path() -> Option<PathBuf> {
    crate::config::path().map(|p| p.with_file_name("discord-token.txt"))
}

/// Trades an authorization code (or a refresh token) for access tokens at Discord's OAuth endpoint.
pub fn http_exchange(s: &Settings, grant: &str, value: &str) -> Result<Token, String> {
    let mut form: Vec<(&str, &str)> = vec![
        ("client_id", &s.client_id),
        ("client_secret", &s.client_secret),
        ("grant_type", grant),
    ];
    if grant == "authorization_code" {
        form.push(("code", value));
        form.push(("redirect_uri", REDIRECT_URI));
    } else {
        form.push(("refresh_token", value));
    }
    match ureq::post("https://discord.com/api/oauth2/token").timeout(Duration::from_secs(15)).send_form(&form) {
        Ok(resp) => {
            let v: Value = serde_json::from_str(&resp.into_string().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            Ok(Token {
                access: v["access_token"].as_str().ok_or("Discord sent no token")?.to_string(),
                refresh: v["refresh_token"].as_str().unwrap_or("").to_string(),
            })
        }
        Err(ureq::Error::Status(code, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            Err(match v["error"].as_str() {
                Some("invalid_client") => "Discord rejected the Client Secret. Check the Client ID and Secret.".to_string(),
                Some("invalid_grant") => "Discord rejected the approval. Add http://localhost under OAuth2 Redirects in your app, then try again.".to_string(),
                Some(e) => format!("Discord said {e} ({code})"),
                None => format!("Discord token request failed ({code})"),
            })
        }
        Err(e) => Err(format!("Could not reach discord.com: {e}")),
    }
}

// ---- session ----

type Exchange = Box<dyn Fn(&Settings, &str, &str) -> Result<Token, String> + Send>;
type Connect = Box<dyn Fn() -> io::Result<Conn> + Send>;

struct Ctx {
    settings: Settings,
    /// The user asked for the approval prompt; never show it unprompted.
    authorize: bool,
    token_path: Option<PathBuf>,
    connect: Connect,
    exchange: Exchange,
    state: State,
}

enum End {
    /// Try again shortly (Discord closed, not started yet).
    Retry(String),
    /// Nothing to retry until the user acts.
    Idle(String),
}

fn publish(notify: &dyn Fn(Event), ctx: &mut Ctx, connected: bool, status: &str) {
    ctx.state.connected = connected;
    ctx.state.status = status.to_string();
    if !connected {
        ctx.state.mute = false;
        ctx.state.deaf = false;
    }
    notify(Event::State(ctx.state.clone()));
}

fn authenticate(conn: &mut Conn, ctx: &mut Ctx, notify: &dyn Fn(Event)) -> Result<(), End> {
    let auth = |conn: &mut Conn, t: &Token| conn.request("AUTHENTICATE", json!({"access_token": t.access}), Duration::from_secs(8));
    let stored = ctx.token_path.as_ref().and_then(load_token);

    if let Some(t) = stored {
        if auth(conn, &t).is_ok() {
            return Ok(());
        }
        // Expired: renew silently.
        if !t.refresh.is_empty() {
            if let Ok(n) = (ctx.exchange)(&ctx.settings, "refresh_token", &t.refresh) {
                if let Some(p) = &ctx.token_path {
                    save_token(p, &n);
                }
                if auth(conn, &n).is_ok() {
                    return Ok(());
                }
            }
        }
    }

    if !ctx.authorize {
        return Err(End::Idle("Click Save and connect to approve OpenDesk in Discord.".into()));
    }
    ctx.authorize = false;
    publish(notify, ctx, false, "Approve OpenDesk in the Discord window...");
    let reply = conn
        .request("AUTHORIZE", json!({"client_id": ctx.settings.client_id, "scopes": SCOPES}), Duration::from_secs(120))
        .map_err(|e| End::Idle(format!("Not approved ({e}). Click Save and connect to try again.")))?;
    let code = reply["code"].as_str().ok_or_else(|| End::Idle("Discord sent no approval code.".into()))?.to_string();
    let token = (ctx.exchange)(&ctx.settings, "authorization_code", &code).map_err(End::Idle)?;
    if let Some(p) = &ctx.token_path {
        save_token(p, &token);
    }
    auth(conn, &token).map_err(|e| End::Idle(format!("Discord refused the login ({e}).")))?;
    Ok(())
}

fn apply_voice(ctx: &mut Ctx, v: &Value) {
    if let Some(m) = v["mute"].as_bool() {
        ctx.state.mute = m;
    }
    if let Some(d) = v["deaf"].as_bool() {
        ctx.state.deaf = d;
    }
    if let Some(x) = v["output"]["volume"].as_f64() {
        ctx.state.output_volume = x as f32;
    }
    if let Some(x) = v["input"]["volume"].as_f64() {
        ctx.state.input_volume = x as f32;
    }
}

/// The volume (0.0 to 1.0 of the normal level) after a step from `current` percent.
pub fn stepped_level(current_percent: f32, delta: f32, calib: crate::calib::Calib) -> f32 {
    calib.step(current_percent / 100.0, delta)
}

fn session(ctx: &mut Ctx, jobs: &Receiver<Job>, notify: &dyn Fn(Event)) -> End {
    let mut conn = match (ctx.connect)() {
        Ok(c) => c,
        Err(_) => return End::Retry("Discord is not running".into()),
    };
    if let Err(e) = conn.handshake(&ctx.settings.client_id) {
        return End::Idle(format!("{e}. Check the Client ID."));
    }
    if let Err(e) = authenticate(&mut conn, ctx, notify) {
        return e;
    }
    // Subscribe without waiting; the acknowledgement is ignored when it arrives.
    if let Err(e) = conn.send(
        1,
        &json!({"cmd": "SUBSCRIBE", "evt": "VOICE_SETTINGS_UPDATE", "args": {}, "nonce": "od-sub"}),
    ) {
        return End::Retry(e);
    }
    match conn.request("GET_VOICE_SETTINGS", json!({}), Duration::from_secs(5)) {
        Ok(v) => apply_voice(ctx, &v),
        Err(e) => return End::Retry(e),
    }
    publish(notify, ctx, true, "Connected to Discord");

    loop {
        while let Some(ev) = conn.backlog.pop_front() {
            if ev["evt"] == "VOICE_SETTINGS_UPDATE" {
                apply_voice(ctx, &ev["data"]);
                publish(notify, ctx, true, "Connected to Discord");
            }
        }
        match jobs.try_recv() {
            Ok(Job::ToggleMute) => {
                let want = !ctx.state.mute;
                match conn.request("SET_VOICE_SETTINGS", json!({"mute": want}), Duration::from_secs(5)) {
                    Ok(v) => {
                        apply_voice(ctx, &v);
                        publish(notify, ctx, true, "Connected to Discord");
                    }
                    Err(e) => notify(Event::Failed(format!("Discord: {e}"))),
                }
                continue;
            }
            Ok(Job::ToggleDeafen) => {
                let want = !ctx.state.deaf;
                match conn.request("SET_VOICE_SETTINGS", json!({"deaf": want}), Duration::from_secs(5)) {
                    Ok(v) => {
                        apply_voice(ctx, &v);
                        publish(notify, ctx, true, "Connected to Discord");
                    }
                    Err(e) => notify(Event::Failed(format!("Discord: {e}"))),
                }
                continue;
            }
            Ok(Job::Volume { output, level }) => {
                let v = (level.clamp(0.0, 1.0) * 100.0).round();
                let args = if output { json!({"output": {"volume": v}}) } else { json!({"input": {"volume": v}}) };
                if let Err(e) = conn.request("SET_VOICE_SETTINGS", args, Duration::from_secs(5)) {
                    notify(Event::Failed(format!("Discord: {e}")));
                }
                continue;
            }
            Ok(Job::VolumeStep { output, delta, calib }) => {
                let cur = if output { ctx.state.output_volume } else { ctx.state.input_volume };
                let v = (stepped_level(cur, delta, calib) * 100.0).round();
                let args = if output { json!({"output": {"volume": v}}) } else { json!({"input": {"volume": v}}) };
                match conn.request("SET_VOICE_SETTINGS", args, Duration::from_secs(5)) {
                    Ok(reply) => {
                        apply_voice(ctx, &reply);
                        // Some Discord versions answer without the new volume: keep our own count right.
                        if output {
                            ctx.state.output_volume = v;
                        } else {
                            ctx.state.input_volume = v;
                        }
                        notify(Event::Level(output, v));
                    }
                    Err(e) => notify(Event::Failed(format!("Discord: {e}"))),
                }
                continue;
            }
            Ok(Job::Configure(s)) => {
                apply_settings(ctx, s);
                return End::Retry("Reconnecting...".into());
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => return End::Idle(String::new()),
        }
        // Wait briefly for Discord pushing an update.
        match conn.next_frame(Instant::now() + Duration::from_millis(150)) {
            Ok(f) => {
                if f.data["evt"] == "VOICE_SETTINGS_UPDATE" {
                    apply_voice(ctx, &f.data["data"]);
                    publish(notify, ctx, true, "Connected to Discord");
                }
            }
            Err(e) if e == "Discord did not answer in time" => {}
            Err(e) => return End::Retry(e),
        }
    }
}

fn apply_settings(ctx: &mut Ctx, s: Settings) {
    if s.client_id != ctx.settings.client_id {
        if let Some(p) = &ctx.token_path {
            let _ = std::fs::remove_file(p);
        }
    }
    ctx.settings = s;
    ctx.authorize = true;
}

fn run(mut ctx: Ctx, jobs: Receiver<Job>, notify: impl Fn(Event)) {
    loop {
        let end = if ctx.settings.client_id.trim().is_empty() {
            End::Idle("Enter your Discord application's Client ID and Secret".into())
        } else {
            session(&mut ctx, &jobs, &notify)
        };
        let (wait, text) = match end {
            End::Retry(t) => (Some(Duration::from_secs(3)), t),
            End::Idle(t) => (None, t),
        };
        if !text.is_empty() || ctx.state.connected {
            publish(&notify, &mut ctx, false, &text);
        }
        loop {
            let job = match wait {
                Some(d) => match jobs.recv_timeout(d) {
                    Ok(j) => Some(j),
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match jobs.recv() {
                    Ok(j) => Some(j),
                    Err(_) => return,
                },
            };
            match job {
                Some(Job::Configure(s)) => {
                    apply_settings(&mut ctx, s);
                    break;
                }
                // A slider dragged while Discord is closed is not worth a message every tenth of a second.
                Some(Job::Volume { .. }) | Some(Job::VolumeStep { .. }) => {}
                Some(_) => notify(Event::Failed("Discord is not connected.".into())),
                None => break,
            }
        }
    }
}

pub fn spawn(notify: impl Fn(Event) + Send + 'static, initial: Settings) -> Sender<Job> {
    let (tx, rx) = mpsc::channel();
    let ctx = Ctx {
        settings: initial,
        authorize: false,
        token_path: token_path(),
        connect: Box::new(Conn::open),
        exchange: Box::new(http_exchange),
        state: State { status: String::new(), ..State::default() },
    };
    std::thread::spawn(move || run(ctx, rx, notify));
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};

    fn read_frame(s: &mut TcpStream) -> (u32, Value) {
        let mut h = [0u8; 8];
        s.read_exact(&mut h).unwrap();
        let op = u32::from_le_bytes([h[0], h[1], h[2], h[3]]);
        let len = u32::from_le_bytes([h[4], h[5], h[6], h[7]]) as usize;
        let mut b = vec![0u8; len];
        s.read_exact(&mut b).unwrap();
        (op, serde_json::from_slice(&b).unwrap())
    }

    fn write_frame(s: &mut TcpStream, op: u32, v: Value) {
        let b = v.to_string();
        s.write_all(&op.to_le_bytes()).unwrap();
        s.write_all(&(b.len() as u32).to_le_bytes()).unwrap();
        s.write_all(b.as_bytes()).unwrap();
    }

    /// A fake Discord: READY, accepts the stored token, reports unmuted, then honours one mute toggle.
    #[test]
    fn mutes_through_a_mock_discord() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let (op, hello) = read_frame(&mut s);
            assert_eq!((op, hello["client_id"].as_str()), (0, Some("123")));
            write_frame(&mut s, 1, json!({"cmd":"DISPATCH","evt":"READY","data":{}}));
            loop {
                let (_, req) = read_frame(&mut s);
                let nonce = req["nonce"].clone();
                match req["cmd"].as_str().unwrap() {
                    "AUTHENTICATE" => {
                        assert_eq!(req["args"]["access_token"], "tok");
                        write_frame(&mut s, 1, json!({"cmd":"AUTHENTICATE","data":{},"evt":null,"nonce":nonce}));
                    }
                    "SUBSCRIBE" => write_frame(&mut s, 1, json!({"cmd":"SUBSCRIBE","data":{"evt":"VOICE_SETTINGS_UPDATE"},"evt":null,"nonce":nonce})),
                    "GET_VOICE_SETTINGS" => write_frame(&mut s, 1, json!({"cmd":req["cmd"],"data":{"mute":false,"deaf":false},"evt":null,"nonce":nonce})),
                    "SET_VOICE_SETTINGS" => {
                        assert_eq!(req["args"]["mute"], true);
                        write_frame(&mut s, 1, json!({"cmd":req["cmd"],"data":{"mute":true,"deaf":false},"evt":null,"nonce":nonce}));
                        // Discord also pushes the update event.
                        write_frame(&mut s, 1, json!({"cmd":"DISPATCH","evt":"VOICE_SETTINGS_UPDATE","data":{"mute":true,"deaf":false}}));
                        return;
                    }
                    other => panic!("unexpected {other}"),
                }
            }
        });

        let dir = std::env::temp_dir().join(format!("opendesk-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tp = dir.join("discord-token.txt");
        save_token(&tp, &Token { access: "tok".into(), refresh: "ref".into() });

        let ctx = Ctx {
            settings: Settings { client_id: "123".into(), client_secret: "s".into() },
            authorize: false,
            token_path: Some(tp),
            connect: Box::new(move || {
                let s = TcpStream::connect(addr)?;
                let w = s.try_clone()?;
                Ok(Conn::new(s, w))
            }),
            exchange: Box::new(|_, _, _| Err("not used".into())),
            state: State::default(),
        };
        let (ev_tx, ev_rx) = mpsc::channel();
        let jobs = {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || run(ctx, rx, move |e| drop(ev_tx.send(e))));
            tx
        };

        let wait_state = |want: &dyn Fn(&State) -> bool| loop {
            match ev_rx.recv_timeout(Duration::from_secs(5)).expect("timed out waiting for Discord state") {
                Event::State(s) if want(&s) => return s,
                _ => {}
            }
        };
        let s = wait_state(&|s| s.connected);
        assert!(!s.mute && !s.deaf);
        jobs.send(Job::ToggleMute).unwrap();
        let s = wait_state(&|s| s.connected && s.mute);
        assert!(s.mute);
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Talks to a real, running Discord with a made-up Client ID. Run with `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn real_discord_answers_the_handshake() {
        let mut c = Conn::open().expect("Discord must be running");
        let t = Instant::now();
        let r = c.handshake("111111111111111111");
        println!("handshake reply after {:?}: {r:?}", t.elapsed());
        assert!(r.is_err(), "a bogus client id should not be accepted");
    }

    #[test]
    fn volume_steps_start_from_what_discord_reports() {
        let mut ctx = Ctx {
            settings: Settings::default(),
            authorize: false,
            token_path: None,
            connect: Box::new(|| Err(io::Error::new(io::ErrorKind::NotFound, "x"))),
            exchange: Box::new(|_, _, _| Err("no".into())),
            state: State::default(),
        };
        apply_voice(&mut ctx, &json!({"mute": false, "deaf": false, "output": {"volume": 80.0}, "input": {"volume": 55.0}}));
        assert_eq!((ctx.state.output_volume, ctx.state.input_volume), (80.0, 55.0));
        // A reply without volumes leaves them alone.
        apply_voice(&mut ctx, &json!({"mute": true}));
        assert_eq!(ctx.state.output_volume, 80.0);
        assert!(ctx.state.mute);
        let plain = crate::calib::Calib::default();
        assert!((stepped_level(80.0, 0.05, plain) - 0.85).abs() < 1e-6);
        assert_eq!(stepped_level(98.0, 0.05, plain), 1.0);
        assert_eq!(stepped_level(2.0, -0.05, plain), 0.0);
        // A maximum stops it short of the top.
        let capped = crate::calib::Calib::new(0, 60, false);
        assert!((stepped_level(58.0, 0.05, capped) - 0.6).abs() < 1e-6);
    }

    #[test]
    fn not_running_retries_and_reports() {
        let ctx = Ctx {
            settings: Settings { client_id: "123".into(), client_secret: "s".into() },
            authorize: false,
            token_path: None,
            connect: Box::new(|| Err(io::Error::new(io::ErrorKind::NotFound, "x"))),
            exchange: Box::new(|_, _, _| Err("no".into())),
            state: State { connected: true, ..State::default() },
        };
        let (ev_tx, ev_rx) = mpsc::channel();
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::spawn(move || run(ctx, rx, move |e| drop(ev_tx.send(e))));
        match ev_rx.recv_timeout(Duration::from_secs(3)).unwrap() {
            Event::State(s) => assert_eq!((s.connected, s.status.as_str()), (false, "Discord is not running")),
            _ => panic!(),
        }
        drop(tx);
    }
}
