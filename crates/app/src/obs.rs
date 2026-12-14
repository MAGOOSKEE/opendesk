//! Minimal obs-websocket v5 client (OBS 28 and newer have the server built in).
//! Protocol: https://github.com/obsproject/obs-websocket/blob/master/docs/generated/protocol.md

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::{Message, WebSocket};

use crate::config::ObsSettings;

pub struct Obs {
    ws: WebSocket<TcpStream>,
    next_id: u64,
}

/// `base64(sha256(base64(sha256(password + salt)) + challenge))`
pub fn auth_string(password: &str, salt: &str, challenge: &str) -> String {
    let secret = B64.encode(Sha256::digest(format!("{password}{salt}")));
    B64.encode(Sha256::digest(format!("{secret}{challenge}")))
}

impl Obs {
    pub fn connect(s: &ObsSettings) -> Result<Obs, String> {
        let addr = (s.host.as_str(), s.port)
            .to_socket_addrs()
            .map_err(|e| format!("Bad OBS address: {e}"))?
            .next()
            .ok_or("Bad OBS address")?;
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))
            .map_err(|_| "Could not reach OBS. Is it running with the WebSocket server enabled?".to_string())?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
        let _ = stream.set_nodelay(true);

        let mut req = format!("ws://{}:{}", s.host, s.port).into_client_request().map_err(|e| e.to_string())?;
        req.headers_mut().insert("Sec-WebSocket-Protocol", HeaderValue::from_static("obswebsocket.json"));
        let (ws, _) = tungstenite::client(req, stream).map_err(|e| format!("OBS handshake failed: {e}"))?;
        let mut obs = Obs { ws, next_id: 1 };

        // Hello (op 0), then Identify (op 1), then Identified (op 2).
        let hello = obs.read_json()?;
        if hello["op"] != 0 {
            return Err("Unexpected reply from OBS".into());
        }
        let mut identify = json!({"rpcVersion": 1, "eventSubscriptions": 0});
        if let Some(a) = hello["d"].get("authentication").filter(|a| !a.is_null()) {
            if s.password.is_empty() {
                return Err("OBS needs a password. Enter it in Integrations.".into());
            }
            let salt = a["salt"].as_str().unwrap_or_default();
            let challenge = a["challenge"].as_str().unwrap_or_default();
            identify["authentication"] = json!(auth_string(&s.password, salt, challenge));
        }
        obs.send(json!({"op": 1, "d": identify}))?;
        let reply = obs.read_json().map_err(|_| "OBS rejected the password.".to_string())?;
        if reply["op"] != 2 {
            return Err("OBS rejected the password.".into());
        }
        Ok(obs)
    }

    fn send(&mut self, v: Value) -> Result<(), String> {
        self.ws.send(Message::Text(v.to_string())).map_err(|e| e.to_string())
    }

    fn read_json(&mut self) -> Result<Value, String> {
        loop {
            match self.ws.read().map_err(|e| e.to_string())? {
                Message::Text(t) => return serde_json::from_str(&t).map_err(|e| e.to_string()),
                Message::Close(_) => return Err("OBS closed the connection".into()),
                _ => {}
            }
        }
    }

    pub fn request(&mut self, ty: &str, data: Value) -> Result<Value, String> {
        let id = format!("od{}", self.next_id);
        self.next_id += 1;
        self.send(json!({"op": 6, "d": {"requestType": ty, "requestId": id, "requestData": data}}))?;
        loop {
            let v = self.read_json()?;
            if v["op"] == 7 && v["d"]["requestId"] == id.as_str() {
                let st = &v["d"]["requestStatus"];
                if st["result"] == true {
                    return Ok(v["d"]["responseData"].clone());
                }
                return Err(st["comment"].as_str().unwrap_or("OBS refused the request").to_string());
            }
        }
    }
}

/// Whether OBS is recording.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Recording {
    #[default]
    Off,
    On,
    Paused,
}

/// Reads the answer to `GetRecordStatus`.
fn recording_from(v: &Value) -> Recording {
    if v["outputPaused"] == true {
        Recording::Paused
    } else if v["outputActive"] == true {
        Recording::On
    } else {
        Recording::Off
    }
}

pub fn recording(obs: &mut Obs) -> Result<Recording, String> {
    obs.request("GetRecordStatus", json!({})).map(|v| recording_from(&v))
}

/// What the watcher is told.
pub enum Watch {
    Settings(ObsSettings),
    /// Something is showing the recording state, or nothing is.
    Wanted(bool),
}

/// Keeps an eye on the recording state while something shows it, over its own connection so a closed OBS never
/// holds up a key. Reports only changes: `None` means OBS cannot be reached.
pub fn watch(initial: ObsSettings, report: impl Fn(Option<Recording>) + Send + 'static) -> std::sync::mpsc::Sender<Watch> {
    use std::sync::mpsc::RecvTimeoutError;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut settings = initial;
        let mut wanted = false;
        let mut client: Option<Obs> = None;
        let mut last: Option<Option<Recording>> = None;
        loop {
            let pause = Duration::from_millis(if client.is_some() { 700 } else { 3000 });
            match rx.recv_timeout(pause) {
                Ok(Watch::Settings(s)) => {
                    settings = s;
                    client = None;
                    last = None;
                }
                Ok(Watch::Wanted(on)) => {
                    wanted = on;
                    if !on {
                        client = None;
                        last = None;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if !wanted {
                continue;
            }
            if client.is_none() {
                client = Obs::connect(&settings).ok();
            }
            let now = client.as_mut().and_then(|c| recording(c).ok());
            if now.is_none() {
                client = None;
            }
            if last != Some(now) {
                last = Some(now);
                report(now);
            }
        }
    });
    tx
}

/// Sets an input's volume as an amplitude multiplier (0.0 silent, 1.0 unchanged).
pub fn set_volume(obs: &mut Obs, input: &str, mul: f32) -> Result<(), String> {
    obs.request("SetInputVolume", json!({"inputName": input, "inputVolumeMul": mul.clamp(0.0, 1.0)})).map(|_| ())
}

/// Changes an input's volume by `delta` of the slider range (OBS volume is an amplitude, so the same
/// squared curve as the sliders is used). Reads the current volume first, so it works after OBS changed it.
pub fn volume_step(obs: &mut Obs, input: &str, delta: f32, calib: crate::calib::Calib) -> Result<f32, String> {
    let r = obs.request("GetInputVolume", json!({"inputName": input}))?;
    let mul = r["inputVolumeMul"].as_f64().ok_or("OBS sent no volume")? as f32;
    let level = mul.max(0.0).sqrt();
    let new = calib.step(level, delta);
    set_volume(obs, input, new * new)?;
    Ok(new)
}

/// Maps a key action to an OBS request.
pub fn run(obs: &mut Obs, kind: &str, arg: &str) -> Result<String, String> {
    match kind {
        "obs.scene" => {
            obs.request("SetCurrentProgramScene", json!({"sceneName": arg}))?;
            Ok(format!("OBS scene: {arg}"))
        }
        "obs.record" => {
            let r = obs.request("ToggleRecord", json!({}))?;
            Ok(if r["outputActive"] == true { "OBS recording started" } else { "OBS recording stopped" }.into())
        }
        "obs.stream" => {
            let r = obs.request("ToggleStream", json!({}))?;
            Ok(if r["outputActive"] == true { "OBS streaming started" } else { "OBS streaming stopped" }.into())
        }
        "obs.mute" => {
            let r = obs.request("ToggleInputMute", json!({"inputName": arg}))?;
            Ok(if r["inputMuted"] == true { format!("{arg} muted") } else { format!("{arg} unmuted") })
        }
        "obs.replay" => {
            obs.request("SaveReplayBuffer", json!({}))?;
            Ok("OBS replay saved".into())
        }
        "obs.vcam" => {
            let r = obs.request("ToggleVirtualCam", json!({}))?;
            Ok(if r["outputActive"] == true { "OBS virtual camera on" } else { "OBS virtual camera off" }.into())
        }
        _ => Err(format!("Unknown OBS action {kind}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use tungstenite::handshake::server::{Request, Response};

    #[test]
    fn auth_matches_protocol_docs() {
        // Example from the obs-websocket protocol documentation.
        assert_eq!(
            auth_string(
                "supersecretpassword",
                "lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=",
                "+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY="
            ),
            "1Ct943GAT+6YQUUX47Ia/ncufilbe6+oD6lY+5kaCu4="
        );
    }

    /// A tiny fake OBS: Hello with auth, Identify check, then answers one request.
    #[test]
    fn steps_an_input_volume_relative_to_where_it_is() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept_hdr(sock, |_: &Request, mut resp: Response| {
                resp.headers_mut().insert("Sec-WebSocket-Protocol", HeaderValue::from_static("obswebsocket.json"));
                Ok(resp)
            })
            .unwrap();
            ws.send(Message::Text(json!({"op":0,"d":{"obsWebSocketVersion":"5.5.0","rpcVersion":1}}).to_string())).unwrap();
            let _identify = ws.read().unwrap();
            ws.send(Message::Text(json!({"op":2,"d":{"negotiatedRpcVersion":1}}).to_string())).unwrap();
            // GetInputVolume: the input sits at level 0.5 (amplitude 0.25).
            let get: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(get["d"]["requestType"], "GetInputVolume");
            assert_eq!(get["d"]["requestData"]["inputName"], "Mic/Aux");
            ws.send(Message::Text(
                json!({"op":7,"d":{"requestType":"GetInputVolume","requestId":get["d"]["requestId"],
                    "requestStatus":{"result":true,"code":100},"responseData":{"inputVolumeMul":0.25,"inputVolumeDb":-12.0}}})
                .to_string(),
            ))
            .unwrap();
            // SetInputVolume: one step of +0.1 makes level 0.6, amplitude 0.36.
            let set: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(set["d"]["requestType"], "SetInputVolume");
            let mul = set["d"]["requestData"]["inputVolumeMul"].as_f64().unwrap();
            assert!((mul - 0.36).abs() < 0.001, "{mul}");
            ws.send(Message::Text(
                json!({"op":7,"d":{"requestType":"SetInputVolume","requestId":set["d"]["requestId"],
                    "requestStatus":{"result":true,"code":100}}})
                .to_string(),
            ))
            .unwrap();
        });
        let s = ObsSettings { host: "127.0.0.1".into(), port, password: String::new() };
        let mut obs = Obs::connect(&s).unwrap();
        volume_step(&mut obs, "Mic/Aux", 0.1, crate::calib::Calib::default()).unwrap();
        server.join().unwrap();
    }

    #[test]
    fn record_status_is_read() {
        assert_eq!(recording_from(&json!({"outputActive": false, "outputPaused": false})), Recording::Off);
        assert_eq!(recording_from(&json!({"outputActive": true, "outputPaused": false})), Recording::On);
        assert_eq!(recording_from(&json!({"outputActive": true, "outputPaused": true})), Recording::Paused);
    }

    #[test]
    fn talks_to_a_mock_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept_hdr(sock, |req: &Request, mut resp: Response| {
                assert_eq!(req.headers().get("Sec-WebSocket-Protocol").unwrap(), "obswebsocket.json");
                resp.headers_mut().insert("Sec-WebSocket-Protocol", HeaderValue::from_static("obswebsocket.json"));
                Ok(resp)
            })
            .unwrap();
            let (salt, challenge) = ("saltsalt", "challenge");
            ws.send(Message::Text(
                json!({"op":0,"d":{"obsWebSocketVersion":"5.5.0","rpcVersion":1,
                    "authentication":{"challenge":challenge,"salt":salt}}})
                .to_string(),
            ))
            .unwrap();
            let id: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(id["d"]["authentication"], auth_string("pw", salt, challenge));
            ws.send(Message::Text(json!({"op":2,"d":{"negotiatedRpcVersion":1}}).to_string())).unwrap();
            let req: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(req["d"]["requestType"], "ToggleRecord");
            ws.send(Message::Text(
                json!({"op":7,"d":{"requestType":"ToggleRecord","requestId":req["d"]["requestId"],
                    "requestStatus":{"result":true,"code":100},"responseData":{"outputActive":true}}})
                .to_string(),
            ))
            .unwrap();
        });
        let s = ObsSettings { host: "127.0.0.1".into(), port, password: "pw".into() };
        let mut obs = Obs::connect(&s).unwrap();
        assert_eq!(run(&mut obs, "obs.record", "").unwrap(), "OBS recording started");
        server.join().unwrap();
    }
}
