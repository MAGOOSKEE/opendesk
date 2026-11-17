//! Elgato Key Light (and Key Light Air, Ring Light): the lights have a small HTTP API on port 9123.
//!
//!     GET  http://<host>:9123/elgato/lights   ->  {"numberOfLights":1,"lights":[{"on":1,"brightness":20,"temperature":213}]}
//!     PUT  http://<host>:9123/elgato/lights   with the same shape sets it.
//!
//! Brightness is 3 to 100 percent. Temperature is in mireds, 143 (cool, 7000 K) to 344 (warm, 2900 K).

use serde_json::{json, Value};
use std::time::Duration;

pub const MIN_BRIGHTNESS: u8 = 3;
pub const MAX_BRIGHTNESS: u8 = 100;
pub const MIN_TEMP: u16 = 143;
pub const MAX_TEMP: u16 = 344;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LightState {
    pub on: bool,
    pub brightness: u8,
    pub temperature: u16,
}

/// `192.168.1.50` or `192.168.1.50:9123` or `http://192.168.1.50:9123/` to host and port.
pub fn parse_target(s: &str) -> Result<(String, u16), String> {
    let t = s.trim().trim_start_matches("http://").trim_end_matches('/');
    if t.is_empty() {
        return Err("Enter the Key Light's address in Integrations.".into());
    }
    match t.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => {
            Ok((h.to_string(), p.parse().map_err(|_| "Bad port number.".to_string())?))
        }
        _ => Ok((t.to_string(), 9123)),
    }
}

pub fn parse_state(v: &Value) -> Result<LightState, String> {
    let l = v["lights"].get(0).ok_or("The light did not report its state.")?;
    Ok(LightState {
        on: l["on"].as_i64().unwrap_or(0) != 0,
        brightness: l["brightness"].as_u64().unwrap_or(20).clamp(MIN_BRIGHTNESS as u64, MAX_BRIGHTNESS as u64) as u8,
        temperature: l["temperature"].as_u64().unwrap_or(213).clamp(MIN_TEMP as u64, MAX_TEMP as u64) as u16,
    })
}

pub fn body(s: &LightState) -> String {
    json!({"numberOfLights": 1, "lights": [{"on": s.on as u8, "brightness": s.brightness, "temperature": s.temperature}]}).to_string()
}

/// What an action does to a light's state: toggle, on, off, brighter, dimmer, warmer, cooler.
pub fn next_state(kind: &str, cur: &LightState) -> Option<LightState> {
    let mut s = *cur;
    match kind {
        "keylight.toggle" => s.on = !cur.on,
        "keylight.on" => s.on = true,
        "keylight.off" => s.on = false,
        "keylight.bright.up" => {
            s.brightness = (cur.brightness.saturating_add(10)).min(MAX_BRIGHTNESS);
            s.on = true;
        }
        "keylight.bright.down" => s.brightness = cur.brightness.saturating_sub(10).max(MIN_BRIGHTNESS),
        "keylight.temp.warmer" => s.temperature = (cur.temperature + 20).min(MAX_TEMP),
        "keylight.temp.cooler" => s.temperature = cur.temperature.saturating_sub(20).max(MIN_TEMP),
        _ => return None,
    }
    Some(s)
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build()
}

pub fn get(host: &str, port: u16) -> Result<LightState, String> {
    let url = format!("http://{host}:{port}/elgato/lights");
    let text = agent().get(&url).call().map_err(|_| format!("Could not reach the Key Light at {host}."))?.into_string().map_err(|e| e.to_string())?;
    parse_state(&serde_json::from_str(&text).map_err(|_| "The light sent something unexpected.".to_string())?)
}

pub fn put(host: &str, port: u16, s: &LightState) -> Result<(), String> {
    let url = format!("http://{host}:{port}/elgato/lights");
    agent()
        .put(&url)
        .set("Content-Type", "application/json")
        .send_string(&body(s))
        .map(|_| ())
        .map_err(|_| format!("The Key Light at {host} did not accept the change."))
}

/// Runs an action against the light at `target` and says what happened.
pub fn run(kind: &str, target: &str) -> Result<String, String> {
    let (host, port) = parse_target(target)?;
    let cur = get(&host, port)?;
    let next = next_state(kind, &cur).ok_or_else(|| format!("Unknown Key Light action {kind}"))?;
    put(&host, port, &next)?;
    Ok(match kind {
        "keylight.toggle" | "keylight.on" | "keylight.off" => if next.on { "Key Light on".into() } else { "Key Light off".into() },
        "keylight.bright.up" | "keylight.bright.down" => format!("Key Light {}%", next.brightness),
        _ => format!("Key Light {} K", 1_000_000 / next.temperature as u32),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhttp;

    fn st(on: bool, b: u8, t: u16) -> LightState {
        LightState { on, brightness: b, temperature: t }
    }

    #[test]
    fn targets_parse() {
        assert_eq!(parse_target("192.168.1.50").unwrap(), ("192.168.1.50".into(), 9123));
        assert_eq!(parse_target(" http://light.local:9999/ ").unwrap(), ("light.local".into(), 9999));
        assert!(parse_target("  ").is_err());
    }

    #[test]
    fn actions_change_the_right_thing_within_limits() {
        let cur = st(false, 50, 213);
        assert_eq!(next_state("keylight.toggle", &cur), Some(st(true, 50, 213)));
        assert_eq!(next_state("keylight.off", &st(true, 50, 213)), Some(st(false, 50, 213)));
        assert_eq!(next_state("keylight.bright.up", &cur), Some(st(true, 60, 213)), "brighter also switches it on");
        assert_eq!(next_state("keylight.bright.up", &st(true, 98, 213)).unwrap().brightness, 100);
        assert_eq!(next_state("keylight.bright.down", &st(true, 5, 213)).unwrap().brightness, 3);
        assert_eq!(next_state("keylight.temp.warmer", &st(true, 50, 340)).unwrap().temperature, 344);
        assert_eq!(next_state("keylight.temp.cooler", &st(true, 50, 150)).unwrap().temperature, 143);
        assert_eq!(next_state("nope", &cur), None);
    }

    #[test]
    fn the_wire_format_matches_elgatos() {
        let v: Value = serde_json::from_str(r#"{"numberOfLights":1,"lights":[{"on":1,"brightness":42,"temperature":250}]}"#).unwrap();
        assert_eq!(parse_state(&v).unwrap(), st(true, 42, 250));
        let sent: Value = serde_json::from_str(&body(&st(false, 3, 143))).unwrap();
        assert_eq!(sent["lights"][0]["on"], 0);
        assert_eq!(sent["numberOfLights"], 1);
        // Out of range values from a light are pulled into range.
        let wild: Value = serde_json::from_str(r#"{"lights":[{"on":0,"brightness":1,"temperature":999}]}"#).unwrap();
        assert_eq!(parse_state(&wild).unwrap(), st(false, 3, 344));
        assert!(parse_state(&serde_json::json!({"lights": []})).is_err());
    }

    #[test]
    fn toggles_a_light_over_http() {
        let (port, server) = testhttp::serve(vec![
            (200, r#"{"numberOfLights":1,"lights":[{"on":0,"brightness":30,"temperature":200}]}"#),
            (200, "{}"),
        ]);
        let msg = run("keylight.toggle", &format!("127.0.0.1:{port}")).unwrap();
        assert_eq!(msg, "Key Light on");
        let seen = server.join().unwrap();
        assert_eq!((seen[0].method.as_str(), seen[0].path.as_str()), ("GET", "/elgato/lights"));
        assert_eq!((seen[1].method.as_str(), seen[1].path.as_str()), ("PUT", "/elgato/lights"));
        let sent: Value = serde_json::from_str(&seen[1].body).unwrap();
        assert_eq!(sent["lights"][0]["on"], 1);
        assert_eq!(sent["lights"][0]["brightness"], 30);
    }

    #[test]
    fn an_unreachable_light_gives_a_readable_error() {
        let e = run("keylight.toggle", "127.0.0.1:1").unwrap_err();
        assert!(e.contains("Could not reach"), "{e}");
    }
}
