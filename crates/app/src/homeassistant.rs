//! Home Assistant: call a service over its REST API with a long-lived access token.
//!
//!     POST <url>/api/services/<domain>/<service>   Authorization: Bearer <token>   {"entity_id": "..."}

use serde_json::json;
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub url: String,
    pub token: String,
}

/// `homeassistant.local:8123`, `http://192.168.1.5:8123/` and friends to a base URL without a trailing slash.
pub fn base_url(s: &str) -> Result<String, String> {
    let t = s.trim().trim_end_matches('/');
    if t.is_empty() {
        return Err("Enter your Home Assistant address in Integrations.".into());
    }
    Ok(if t.contains("://") { t.to_string() } else { format!("http://{t}") })
}

/// The service to call and its body for an action: (domain, service, entity).
pub fn plan(kind: &str, arg: &str) -> Result<(String, String, String), String> {
    let a = arg.trim();
    let need = |what: &str| -> Result<String, String> {
        if a.is_empty() {
            Err(format!("Enter the {what} for this key."))
        } else {
            Ok(a.to_string())
        }
    };
    match kind {
        "ha.toggle" => Ok(("homeassistant".into(), "toggle".into(), need("entity (for example light.desk)")?)),
        "ha.on" => Ok(("homeassistant".into(), "turn_on".into(), need("entity (for example light.desk)")?)),
        "ha.off" => Ok(("homeassistant".into(), "turn_off".into(), need("entity (for example light.desk)")?)),
        "ha.scene" => Ok(("scene".into(), "turn_on".into(), need("scene (for example scene.movie)")?)),
        "ha.script" => Ok(("script".into(), "turn_on".into(), need("script (for example script.goodnight)")?)),
        "ha.service" => {
            // "light.turn_on light.desk": the service, then the entity it is for.
            let mut it = a.split_whitespace();
            let svc = it.next().ok_or("Enter the service, for example light.turn_on light.desk")?;
            let (d, s) = svc.split_once('.').ok_or("The service must look like domain.service, for example light.turn_on")?;
            Ok((d.to_string(), s.to_string(), it.next().unwrap_or("").to_string()))
        }
        _ => Err(format!("Unknown Home Assistant action {kind}")),
    }
}

pub fn run(settings: &Settings, kind: &str, arg: &str) -> Result<String, String> {
    let base = base_url(&settings.url)?;
    if settings.token.trim().is_empty() {
        return Err("Enter your Home Assistant access token in Integrations.".into());
    }
    let (domain, service, entity) = plan(kind, arg)?;
    let url = format!("{base}/api/services/{domain}/{service}");
    let body = if entity.is_empty() { json!({}) } else { json!({"entity_id": entity}) };
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(5)).build();
    match agent
        .post(&url)
        .set("Authorization", &format!("Bearer {}", settings.token.trim()))
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())
    {
        Ok(_) => Ok(if entity.is_empty() { format!("Home Assistant: {domain}.{service}") } else { format!("Home Assistant: {entity}") }),
        Err(ureq::Error::Status(401, _)) => Err("Home Assistant refused the access token.".into()),
        Err(ureq::Error::Status(404, _)) => Err(format!("Home Assistant has no service {domain}.{service}.")),
        Err(ureq::Error::Status(c, _)) => Err(format!("Home Assistant answered {c}.")),
        Err(_) => Err("Could not reach Home Assistant.".into()),
    }
}

/// Checks the address and token by asking the API root.
pub fn test(settings: &Settings) -> Result<String, String> {
    let base = base_url(&settings.url)?;
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(5)).build();
    match agent.get(&format!("{base}/api/")).set("Authorization", &format!("Bearer {}", settings.token.trim())).call() {
        Ok(_) => Ok(format!("Connected to Home Assistant at {base}")),
        Err(ureq::Error::Status(401, _)) => Err("Home Assistant refused the access token.".into()),
        Err(_) => Err("Could not reach Home Assistant.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhttp;

    #[test]
    fn urls_are_normalised() {
        assert_eq!(base_url("homeassistant.local:8123").unwrap(), "http://homeassistant.local:8123");
        assert_eq!(base_url(" https://ha.example.com/ ").unwrap(), "https://ha.example.com");
        assert!(base_url("").is_err());
    }

    #[test]
    fn actions_become_service_calls() {
        assert_eq!(plan("ha.toggle", "light.desk").unwrap(), ("homeassistant".into(), "toggle".into(), "light.desk".into()));
        assert_eq!(plan("ha.scene", "scene.movie").unwrap().0, "scene");
        assert_eq!(plan("ha.script", "script.night").unwrap().1, "turn_on");
        assert_eq!(plan("ha.service", "light.turn_on light.desk").unwrap(), ("light".into(), "turn_on".into(), "light.desk".into()));
        assert_eq!(plan("ha.service", "notify.mobile").unwrap().2, "");
        assert!(plan("ha.toggle", "  ").is_err());
        assert!(plan("ha.service", "nodot").is_err());
        assert!(plan("ha.nope", "x").is_err());
    }

    #[test]
    fn calls_a_service_with_the_token() {
        let (port, server) = testhttp::serve(vec![(200, "[]")]);
        let s = Settings { url: format!("127.0.0.1:{port}"), token: "secret-token".into() };
        let msg = run(&s, "ha.toggle", "light.desk").unwrap();
        assert_eq!(msg, "Home Assistant: light.desk");
        let seen = server.join().unwrap();
        assert_eq!((seen[0].method.as_str(), seen[0].path.as_str()), ("POST", "/api/services/homeassistant/toggle"));
        assert_eq!(seen[0].header("authorization"), Some("Bearer secret-token"));
        let sent: serde_json::Value = serde_json::from_str(&seen[0].body).unwrap();
        assert_eq!(sent["entity_id"], "light.desk");
    }

    #[test]
    fn errors_are_explained() {
        let (port, server) = testhttp::serve(vec![(401, "{}"), (404, "{}")]);
        let s = Settings { url: format!("127.0.0.1:{port}"), token: "bad".into() };
        assert!(run(&s, "ha.on", "light.x").unwrap_err().contains("token"));
        assert!(run(&s, "ha.service", "nothing.here").unwrap_err().contains("no service"));
        server.join().unwrap();
        assert!(run(&Settings { url: "127.0.0.1:1".into(), token: "t".into() }, "ha.on", "light.x").unwrap_err().contains("Could not reach"));
        assert!(run(&Settings { url: "x".into(), token: "".into() }, "ha.on", "light.x").unwrap_err().contains("token"));
    }
}
