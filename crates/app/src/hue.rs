//! Philips Hue: control lights and rooms through the bridge's local API (v1).
//!
//! Pairing: press the round link button on the bridge, then POST `{"devicetype":"opendesk#pc"}` to `/api` and
//! keep the `username` it returns. After that `/api/<username>/lights` and `/groups` list and change things.

use serde_json::{json, Value};
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub ip: String,
    pub user: String,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(4)).build()
}

pub fn bridge_url(ip: &str) -> Result<String, String> {
    let t = ip.trim().trim_end_matches('/');
    if t.is_empty() {
        return Err("Enter your Hue bridge's address in Integrations.".into());
    }
    Ok(if t.contains("://") { t.to_string() } else { format!("http://{t}") })
}

/// Asks the bridge for a new user. The link button must have been pressed in the last 30 seconds.
pub fn pair(ip: &str) -> Result<String, String> {
    let base = bridge_url(ip)?;
    let text = agent()
        .post(&format!("{base}/api"))
        .set("Content-Type", "application/json")
        .send_string(&json!({"devicetype": "opendesk#pc"}).to_string())
        .map_err(|_| "Could not reach the Hue bridge.".to_string())?
        .into_string()
        .map_err(|e| e.to_string())?;
    parse_pairing(&text)
}

pub fn parse_pairing(text: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(text).map_err(|_| "The bridge sent something unexpected.".to_string())?;
    if let Some(u) = v[0]["success"]["username"].as_str() {
        return Ok(u.to_string());
    }
    if v[0]["error"]["type"] == 101 {
        return Err("Press the round link button on the bridge, then try again within 30 seconds.".into());
    }
    Err(v[0]["error"]["description"].as_str().map_or("The bridge refused to pair.".to_string(), |d| format!("The bridge said: {d}")))
}

/// What an action is aimed at: a light or a group (room).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub group: bool,
    pub id: String,
    pub name: String,
    pub on: bool,
}

/// Finds the light or group an action argument names: `3`, `Desk lamp`, or `group:Living room`. A name matches
/// exactly (ignoring case) before it matches as a part of a name.
pub fn resolve(lights: &Value, groups: &Value, arg: &str) -> Option<Target> {
    let a = arg.trim();
    let (group, name) = match a.strip_prefix("group:") {
        Some(rest) => (true, rest.trim()),
        None => (false, a),
    };
    if name.is_empty() {
        return None;
    }
    let map = if group { groups } else { lights }.as_object()?;
    let on_of = |v: &Value| {
        if group {
            v["state"]["any_on"].as_bool().unwrap_or(false)
        } else {
            v["state"]["on"].as_bool().unwrap_or(false)
        }
    };
    let make = |id: &String, v: &Value| Target { group, id: id.clone(), name: v["name"].as_str().unwrap_or("").to_string(), on: on_of(v) };
    if let Some(v) = map.get(name) {
        return Some(make(&name.to_string(), v));
    }
    let lower = name.to_lowercase();
    let mut entries: Vec<(&String, &Value)> = map.iter().collect();
    entries.sort_by_key(|(k, _)| k.parse::<u32>().unwrap_or(u32::MAX));
    entries
        .iter()
        .find(|(_, v)| v["name"].as_str().is_some_and(|n| n.to_lowercase() == lower))
        .or_else(|| entries.iter().find(|(_, v)| v["name"].as_str().is_some_and(|n| n.to_lowercase().contains(&lower))))
        .map(|(id, v)| make(id, v))
}

/// The state change an action asks for.
pub fn next_body(kind: &str, on: bool) -> Option<Value> {
    Some(match kind {
        "hue.toggle" => json!({"on": !on}),
        "hue.on" => json!({"on": true}),
        "hue.off" => json!({"on": false}),
        "hue.bright.up" => json!({"on": true, "bri_inc": 40}),
        "hue.bright.down" => json!({"bri_inc": -40}),
        _ => return None,
    })
}

pub fn run(s: &Settings, kind: &str, arg: &str) -> Result<String, String> {
    let base = bridge_url(&s.ip)?;
    if s.user.trim().is_empty() {
        return Err("Pair OpenDesk with your Hue bridge in Integrations first.".into());
    }
    let user = s.user.trim();
    let fetch = |what: &str| -> Result<Value, String> {
        let t = agent()
            .get(&format!("{base}/api/{user}/{what}"))
            .call()
            .map_err(|_| "Could not reach the Hue bridge.".to_string())?
            .into_string()
            .map_err(|e| e.to_string())?;
        serde_json::from_str(&t).map_err(|_| "The bridge sent something unexpected.".to_string())
    };
    let wants_group = arg.trim().starts_with("group:");
    let (lights, groups) = if wants_group { (Value::Null, fetch("groups")?) } else { (fetch("lights")?, Value::Null) };
    if lights.get(0).is_some_and(|x| x["error"].is_object()) || groups.get(0).is_some_and(|x| x["error"].is_object()) {
        return Err("The bridge rejected the pairing. Pair again in Integrations.".into());
    }
    let t = resolve(&lights, &groups, arg).ok_or_else(|| format!("No Hue {} called \"{}\".", if wants_group { "room" } else { "light" }, arg.trim().trim_start_matches("group:").trim()))?;
    let body = next_body(kind, t.on).ok_or_else(|| format!("Unknown Hue action {kind}"))?;
    let path = if t.group { format!("groups/{}/action", t.id) } else { format!("lights/{}/state", t.id) };
    agent()
        .put(&format!("{base}/api/{user}/{path}"))
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())
        .map_err(|_| "The Hue bridge did not accept the change.".to_string())?;
    Ok(format!("Hue: {}", t.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhttp;

    fn world() -> (Value, Value) {
        (
            json!({"1": {"name": "Desk lamp", "state": {"on": true}}, "2": {"name": "Ceiling", "state": {"on": false}}, "10": {"name": "Desk strip", "state": {"on": false}}}),
            json!({"1": {"name": "Living room", "state": {"any_on": true}}, "2": {"name": "Office", "state": {"any_on": false}}}),
        )
    }

    #[test]
    fn pairing_answers_are_understood() {
        assert_eq!(parse_pairing(r#"[{"success":{"username":"abc123"}}]"#).unwrap(), "abc123");
        let e = parse_pairing(r#"[{"error":{"type":101,"description":"link button not pressed"}}]"#).unwrap_err();
        assert!(e.contains("link button"), "{e}");
        assert!(parse_pairing(r#"[{"error":{"type":7,"description":"bad"}}]"#).unwrap_err().contains("bad"));
        assert!(parse_pairing("junk").is_err());
    }

    #[test]
    fn lights_and_rooms_are_found_by_id_or_name() {
        let (l, g) = world();
        assert_eq!(resolve(&l, &g, "2").unwrap().name, "Ceiling");
        assert_eq!(resolve(&l, &g, "desk lamp").unwrap().id, "1");
        assert_eq!(resolve(&l, &g, "strip").unwrap().id, "10", "part of a name");
        assert_eq!(resolve(&l, &g, "desk").unwrap().id, "1", "the lowest id wins among partial matches");
        let r = resolve(&l, &g, "group: living").unwrap();
        assert!(r.group && r.on && r.name == "Living room");
        assert!(resolve(&l, &g, "nothing").is_none());
        assert!(resolve(&l, &g, "").is_none());
        assert!(resolve(&l, &g, "group:").is_none());
    }

    #[test]
    fn actions_become_state_changes() {
        assert_eq!(next_body("hue.toggle", true).unwrap(), json!({"on": false}));
        assert_eq!(next_body("hue.toggle", false).unwrap(), json!({"on": true}));
        assert_eq!(next_body("hue.bright.up", false).unwrap(), json!({"on": true, "bri_inc": 40}));
        assert_eq!(next_body("hue.bright.down", true).unwrap(), json!({"bri_inc": -40}));
        assert!(next_body("hue.nope", true).is_none());
    }

    #[test]
    fn toggles_a_light_through_a_bridge() {
        let lights = r#"{"1":{"name":"Desk lamp","state":{"on":true}}}"#;
        let (port, server) = testhttp::serve(vec![(200, lights), (200, "[{\"success\":{}}]")]);
        let s = Settings { ip: format!("127.0.0.1:{port}"), user: "user1".into() };
        assert_eq!(run(&s, "hue.toggle", "Desk lamp").unwrap(), "Hue: Desk lamp");
        let seen = server.join().unwrap();
        assert_eq!((seen[0].method.as_str(), seen[0].path.as_str()), ("GET", "/api/user1/lights"));
        assert_eq!((seen[1].method.as_str(), seen[1].path.as_str()), ("PUT", "/api/user1/lights/1/state"));
        assert_eq!(serde_json::from_str::<Value>(&seen[1].body).unwrap(), json!({"on": false}));
    }

    #[test]
    fn rooms_use_the_group_action_endpoint() {
        let groups = r#"{"2":{"name":"Office","state":{"any_on":false}}}"#;
        let (port, server) = testhttp::serve(vec![(200, groups), (200, "[]")]);
        let s = Settings { ip: format!("127.0.0.1:{port}"), user: "u".into() };
        assert_eq!(run(&s, "hue.on", "group:Office").unwrap(), "Hue: Office");
        let seen = server.join().unwrap();
        assert_eq!(seen[1].path, "/api/u/groups/2/action");
    }

    #[test]
    fn problems_are_explained() {
        assert!(run(&Settings { ip: "".into(), user: "u".into() }, "hue.on", "x").unwrap_err().contains("address"));
        assert!(run(&Settings { ip: "127.0.0.1:1".into(), user: "".into() }, "hue.on", "x").unwrap_err().contains("Pair"));
        let (port, server) = testhttp::serve(vec![(200, r#"[{"error":{"type":1,"description":"unauthorized user"}}]"#)]);
        let s = Settings { ip: format!("127.0.0.1:{port}"), user: "stale".into() };
        assert!(run(&s, "hue.on", "x").unwrap_err().contains("Pair again"));
        server.join().unwrap();
        let (port, server) = testhttp::serve(vec![(200, r#"{"1":{"name":"A","state":{"on":true}}}"#)]);
        let s = Settings { ip: format!("127.0.0.1:{port}"), user: "u".into() };
        assert!(run(&s, "hue.on", "Missing").unwrap_err().contains("No Hue light"));
        server.join().unwrap();
    }
}
