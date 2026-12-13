//! Asks each integration what it has, so a key can be set up by picking from a list instead of typing a name.
//!
//! OBS answers over its built-in WebSocket server (no plugin needed), Home Assistant over its REST API and a Hue
//! bridge over its local API.

use crate::config::ObsSettings;
use crate::obs::Obs;
use serde_json::{json, Value};
use std::time::Duration;

/// One thing that can be picked: `value` is what the action stores, `label` what the list shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

/// Where a list comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Obs,
    HomeAssistant,
    Hue,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalog {
    pub obs_scenes: Vec<Choice>,
    /// OBS inputs that have audio, so they can be muted and turned up or down.
    pub obs_inputs: Vec<Choice>,
    /// Home Assistant entities; the value is the entity id.
    pub ha: Vec<Choice>,
    /// Hue lights by name, then rooms as `group:Name`.
    pub hue: Vec<Choice>,
}

/// What one look at a source found. Only the fields of that source are filled.
pub type Answer = Result<Catalog, String>;

impl Catalog {
    /// Replaces the lists that belong to `source` with the ones just found.
    pub fn merge(&mut self, source: Source, found: Catalog) {
        match source {
            Source::Obs => {
                self.obs_scenes = found.obs_scenes;
                self.obs_inputs = found.obs_inputs;
            }
            Source::HomeAssistant => self.ha = found.ha,
            Source::Hue => self.hue = found.hue,
        }
    }

    /// One line for the status of a source, for example "3 scenes, 2 audio sources".
    pub fn summary(&self, source: Source) -> String {
        let n = |count: usize, one: &str, many: &str| format!("{count} {}", if count == 1 { one } else { many });
        match source {
            Source::Obs => format!("{}, {}", n(self.obs_scenes.len(), "scene", "scenes"), n(self.obs_inputs.len(), "audio source", "audio sources")),
            Source::HomeAssistant => n(self.ha.len(), "device", "devices"),
            Source::Hue => n(self.hue.len(), "light or room", "lights and rooms"),
        }
    }
}

/// Which source fills the list for an action, slider or encoder kind.
pub fn source_of(kind: &str) -> Option<Source> {
    match kind {
        "obs.scene" | "obs.mute" | "obs.input" => Some(Source::Obs),
        "ha.toggle" | "ha.on" | "ha.off" | "ha.scene" | "ha.script" => Some(Source::HomeAssistant),
        k if k.starts_with("hue.") => Some(Source::Hue),
        _ => None,
    }
}

/// Home Assistant domains that can be switched on and off.
const SWITCHABLE: &[&str] = &["light", "switch", "fan", "input_boolean", "media_player", "cover", "climate", "humidifier", "automation", "group"];

/// The entries that make sense for one kind.
pub fn choices(catalog: &Catalog, kind: &str) -> Vec<Choice> {
    let domain = |c: &Choice| c.value.split('.').next().unwrap_or("").to_string();
    match kind {
        "obs.scene" => catalog.obs_scenes.clone(),
        "obs.mute" | "obs.input" => catalog.obs_inputs.clone(),
        "ha.scene" => catalog.ha.iter().filter(|c| domain(c) == "scene").cloned().collect(),
        "ha.script" => catalog.ha.iter().filter(|c| domain(c) == "script").cloned().collect(),
        "ha.toggle" | "ha.on" | "ha.off" => catalog.ha.iter().filter(|c| SWITCHABLE.contains(&domain(c).as_str())).cloned().collect(),
        k if k.starts_with("hue.") => catalog.hue.clone(),
        _ => Vec::new(),
    }
}

fn plain(name: &str) -> Choice {
    Choice { value: name.to_string(), label: name.to_string() }
}

pub fn obs(settings: &ObsSettings) -> Answer {
    let mut client = Obs::connect(settings)?;
    let scenes = client.request("GetSceneList", json!({}))?;
    // OBS lists scenes from the bottom of its panel up.
    let obs_scenes = scenes["scenes"].as_array().map_or_else(Vec::new, |a| a.iter().rev().filter_map(|s| s["sceneName"].as_str()).map(plain).collect());
    let inputs = client.request("GetInputList", json!({}))?;
    let mut obs_inputs = Vec::new();
    for name in inputs["inputs"].as_array().into_iter().flatten().filter_map(|i| i["inputName"].as_str()) {
        // Only an input with audio answers this; a picture or a text source is refused.
        if client.request("GetInputMute", json!({"inputName": name})).is_ok() {
            obs_inputs.push(plain(name));
        }
    }
    Ok(Catalog { obs_scenes, obs_inputs, ..Catalog::default() })
}

fn get_json(url: &str, bearer: Option<&str>) -> Result<Value, ureq::Error> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(8)).build();
    let mut req = agent.get(url);
    if let Some(token) = bearer {
        req = req.set("Authorization", &format!("Bearer {token}"));
    }
    let text = req.call()?.into_string()?;
    Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
}

pub fn home_assistant(settings: &crate::homeassistant::Settings) -> Answer {
    let base = crate::homeassistant::base_url(&settings.url)?;
    let states = get_json(&format!("{base}/api/states"), Some(settings.token.trim())).map_err(|e| match e {
        ureq::Error::Status(401, _) => "Home Assistant refused the access token.".to_string(),
        _ => "Could not reach Home Assistant.".to_string(),
    })?;
    let mut ha: Vec<Choice> = states
        .as_array()
        .ok_or("Home Assistant sent something unexpected.")?
        .iter()
        .filter_map(|s| {
            let id = s["entity_id"].as_str()?;
            let label = match s["attributes"]["friendly_name"].as_str() {
                Some(name) if !name.is_empty() => format!("{name}  ({id})"),
                _ => id.to_string(),
            };
            Some(Choice { value: id.to_string(), label })
        })
        .collect();
    ha.sort_by_key(|c| c.label.to_lowercase());
    Ok(Catalog { ha, ..Catalog::default() })
}

pub fn hue(settings: &crate::hue::Settings) -> Answer {
    let base = crate::hue::bridge_url(&settings.ip)?;
    let user = settings.user.trim();
    if user.is_empty() {
        return Err("Pair OpenDesk with your Hue bridge first.".into());
    }
    let mut hue = Vec::new();
    for (path, prefix, note) in [("lights", "", ""), ("groups", "group:", "Room: ")] {
        let v = get_json(&format!("{base}/api/{user}/{path}"), None).map_err(|_| "Could not reach the Hue bridge.".to_string())?;
        let map = v.as_object().ok_or("The bridge rejected the pairing. Pair again in Integrations.")?;
        let mut names: Vec<&str> = map.values().filter_map(|x| x["name"].as_str()).collect();
        names.sort_by_key(|n| n.to_lowercase());
        hue.extend(names.into_iter().map(|n| Choice { value: format!("{prefix}{n}"), label: format!("{note}{n}") }));
    }
    Ok(Catalog { hue, ..Catalog::default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhttp;

    fn c(value: &str) -> Choice {
        plain(value)
    }

    #[test]
    fn each_kind_lists_only_what_it_can_use() {
        let cat = Catalog { obs_scenes: vec![c("Game")], obs_inputs: vec![c("Mic/Aux")], ha: vec![c("light.desk"), c("scene.movie"), c("script.night"), c("sensor.temp")], hue: vec![c("Desk")] };
        let values = |k: &str| choices(&cat, k).into_iter().map(|c| c.value).collect::<Vec<_>>();
        assert_eq!(values("obs.scene"), ["Game"]);
        assert_eq!(values("obs.input"), ["Mic/Aux"]);
        assert_eq!(values("ha.toggle"), ["light.desk"]);
        assert_eq!(values("ha.scene"), ["scene.movie"]);
        assert_eq!(values("ha.script"), ["script.night"]);
        assert_eq!(values("hue.on"), ["Desk"]);
        assert!(values("ha.service").is_empty() && values("obs.record").is_empty());
    }

    #[test]
    fn home_assistant_entities_are_named_and_sorted() {
        let states = r#"[{"entity_id":"light.b","attributes":{"friendly_name":"Zed"}},{"entity_id":"light.a","attributes":{}}]"#;
        let (port, server) = testhttp::serve(vec![(200, states)]);
        let s = crate::homeassistant::Settings { url: format!("127.0.0.1:{port}"), token: "t".into() };
        let found = home_assistant(&s).unwrap();
        assert_eq!(found.ha.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["light.a", "Zed  (light.b)"]);
        assert_eq!(server.join().unwrap()[0].path, "/api/states");
    }

    #[test]
    fn hue_lists_lights_then_rooms() {
        let (port, server) = testhttp::serve(vec![(200, r#"{"1":{"name":"Lamp"}}"#), (200, r#"{"1":{"name":"Office"}}"#)]);
        let s = crate::hue::Settings { ip: format!("127.0.0.1:{port}"), user: "u".into() };
        let found = hue(&s).unwrap();
        assert_eq!(found.hue.iter().map(|c| c.value.as_str()).collect::<Vec<_>>(), ["Lamp", "group:Office"]);
        server.join().unwrap();
    }
}
