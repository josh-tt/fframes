//! Application preferences. Only the window thread changes these. Workers use a turn snapshot.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{LazyLock, Mutex},
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub(crate) enum Workers {
    #[default]
    #[serde(rename = "1")]
    One,
    #[serde(rename = "2")]
    Two,
    #[serde(rename = "4")]
    Four,
    #[serde(rename = "8")]
    Eight,
    #[serde(rename = "automatic")]
    Automatic,
}
impl Workers {
    pub fn limit(self) -> usize {
        match self {
            Self::One => 1,
            Self::Two => 2,
            Self::Four | Self::Automatic => 4,
            Self::Eight => 8,
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct AgentSettings {
    pub composition: bool,
    pub patterns: bool,
    pub variations: bool,
    pub balance: bool,
    pub mix_check: bool,
    pub batching: bool,
    pub workers: Workers,
    pub search_metadata: bool,
    pub project_details: bool,
    pub rhythm: bool,
    pub token_logging: bool,
    pub tool_timing: bool,
}
impl Default for AgentSettings {
    fn default() -> Self {
        Self::preset(true)
    }
}
impl AgentSettings {
    pub fn preset(on: bool) -> Self {
        Self {
            composition: on,
            patterns: on,
            variations: on,
            balance: on,
            mix_check: on,
            batching: on,
            workers: if on { Workers::Automatic } else { Workers::One },
            search_metadata: on,
            project_details: on,
            rhythm: on,
            token_logging: true,
            tool_timing: true,
        }
    }
    fn named_preset(name: &str) -> Result<Self, String> {
        match name {
            "auto" => Ok(Self::preset(true)),
            "iterative" => Ok(Self {
                composition: false,
                ..Self::preset(true)
            }),
            "legacy" => Ok(Self::preset(false)),
            _ => Err("Expected auto, iterative or legacy".into()),
        }
    }

    // Derive the label from the running configuration. Diagnostics and inactive
    // child values have no effect on the composition workflow.
    fn preset_name(self) -> &'static str {
        let comparable = Self {
            token_logging: true,
            tool_timing: true,
            ..self.effective()
        };
        ["auto", "iterative", "legacy"]
            .into_iter()
            .find(|name| Self::named_preset(name).unwrap().effective() == comparable)
            .unwrap_or("custom")
    }

    fn disabled(self) -> Vec<&'static str> {
        let mut v = vec![];
        if !self.composition {
            v.extend(["patterns", "balance", "mix_check"]);
        }
        if !self.composition || !self.patterns {
            v.push("variations");
        }
        if !self.batching {
            v.push("workers");
        }
        v
    }
    fn effective(mut self) -> Self {
        self.patterns &= self.composition;
        self.variations &= self.patterns;
        self.balance &= self.composition;
        self.mix_check &= self.composition;
        if !self.batching {
            self.workers = Workers::One;
        }
        self
    }
}
pub(crate) fn worker_override() -> Option<Workers> {
    let value = std::env::var("FFRAMES_MIX_ANALYSIS_WORKERS").ok()?;
    serde_json::from_value(json!(value)).ok()
}
fn overrides() -> Value {
    let mut v = json!({});
    for (key, var) in [
        ("composition", "FFRAMES_AGENT_COMPOSITION"),
        ("batching", "FFRAMES_AGENT_BATCHING"),
    ] {
        match std::env::var(var).as_deref() {
            Ok("1") => v[key] = json!(true),
            Ok("0") => v[key] = json!(false),
            _ => (),
        }
    }
    if let Some(n) = worker_override() {
        v["workers"] = json!(n);
    }
    v
}
fn read(path: &Path) -> AgentSettings {
    match std::fs::read(path)
        .map_err(|e| e.to_string())
        .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
    {
        Ok(s) => s,
        Err(e) => {
            if path.exists() {
                eprintln!("Could not read Agent settings: {e}");
            }
            AgentSettings::default()
        }
    }
}
static SAVED: LazyLock<Mutex<AgentSettings>> = LazyLock::new(|| {
    Mutex::new(
        crate::projects::preferences()
            .map(|p| read(&p.join("agent-settings.json")))
            .unwrap_or_default(),
    )
});
fn configured(saved: AgentSettings, forced: &Value) -> AgentSettings {
    let mut v = json!(saved);
    for (k, val) in forced.as_object().unwrap() {
        v[k] = val.clone();
    }
    serde_json::from_value(v).unwrap()
}
pub fn current() -> AgentSettings {
    configured(*SAVED.lock().unwrap(), &overrides()).effective()
}
pub fn state() -> Value {
    let saved = *SAVED.lock().unwrap();
    let forced = overrides();
    let configured = configured(saved, &forced);
    json!({"preset":configured.preset_name(),"saved":saved,"configured":configured,"effective":configured.effective(),"disabled":configured.disabled(),"overrides":forced})
}
fn changed(
    saved: AgentSettings,
    key: &str,
    value: &str,
    forced: &Value,
) -> Result<AgentSettings, String> {
    let mut v = json!(saved);
    if key == "preset" {
        let mut p = AgentSettings::named_preset(value)?;
        p.token_logging = saved.token_logging;
        p.tool_timing = saved.tool_timing;
        let mut next = json!(p);
        for k in forced.as_object().unwrap().keys() {
            next[k] = v[k].take();
        }
        v = next;
    } else {
        if forced.get(key).is_some() {
            return Err(format!("{key} is forced by the environment"));
        }
        if configured(saved, forced).disabled().contains(&key) {
            return Err(format!("{key} is disabled"));
        }
        let field = v.get_mut(key).ok_or("Unknown Agent setting")?;
        *field = if key == "workers" {
            json!(value)
        } else {
            json!(
                value
                    .parse::<bool>()
                    .map_err(|_| "Expected true or false")?
            )
        };
    }
    serde_json::from_value(v).map_err(|e| e.to_string())
}
pub fn set(key: &str, value: &str) -> Result<Value, String> {
    let mut saved = SAVED.lock().unwrap();
    let next = changed(*saved, key, value, &overrides())?;
    let dir = crate::projects::preferences()?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    super::atomic(
        &dir.join("agent-settings.json"),
        &serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?,
    )?;
    *saved = next;
    drop(saved);
    Ok(state())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_keep_diagnostics_and_overrides_out_of_preferences() {
        let forced = json!({"composition":false,"workers":"2"});
        let saved = AgentSettings {
            token_logging: false,
            tool_timing: false,
            composition: true,
            ..AgentSettings::preset(false)
        };
        let on = changed(saved, "preset", "auto", &forced).unwrap();
        assert!(on.composition && on.patterns && on.variations && on.batching);
        assert_eq!(on.workers, Workers::One);
        assert!(!on.token_logging && !on.tool_timing);
        let active = configured(on, &forced).effective();
        assert!(
            !active.composition
                && !active.patterns
                && !active.variations
                && !active.balance
                && !active.mix_check
        );
        assert_eq!(active.workers, Workers::Two);
        assert!(changed(on, "workers", "8", &forced).is_err());
        assert!(changed(on, "balance", "false", &forced).is_err());
        assert_eq!(changed(on, "preset", "legacy", &forced).unwrap(), saved);
    }
    #[test]
    fn composition_presets_match_the_three_benchmarks() {
        let none = json!({});
        let auto = AgentSettings::default();
        assert_eq!(auto, AgentSettings::preset(true));
        assert_eq!(auto.preset_name(), "auto");
        let legacy = changed(auto, "preset", "legacy", &none).unwrap();
        assert_eq!(legacy, AgentSettings::preset(false));
        assert_eq!(legacy.preset_name(), "legacy");
        let iterative = changed(legacy, "preset", "iterative", &none).unwrap();
        assert_eq!(
            iterative,
            AgentSettings {
                composition: false,
                ..auto
            }
        );
        assert_eq!(iterative.effective().preset_name(), "iterative");
        assert!(
            iterative.batching
                && iterative.rhythm
                && iterative.search_metadata
                && iterative.project_details
        );
        assert!(!iterative.effective().patterns && !iterative.effective().mix_check);
        let custom = changed(iterative, "workers", "2", &none).unwrap();
        assert_eq!(custom.preset_name(), "custom");
        assert_eq!(changed(custom, "preset", "auto", &none).unwrap(), auto);
        assert_eq!(
            configured(auto, &json!({"composition":false})).preset_name(),
            "iterative"
        );
        assert!(changed(auto, "preset", "custom", &none).is_err());
        assert_eq!(
            serde_json::from_value::<AgentSettings>(json!(legacy)).unwrap(),
            legacy
        );
    }
    #[test]
    fn saved_children_survive_disable_and_reload() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("agent-settings.json");
        assert_eq!(read(&file), AgentSettings::default());
        std::fs::write(&file, b"{").unwrap();
        assert_eq!(read(&file), AgentSettings::default());
        std::fs::write(&file, br#"{"batching":true}"#).unwrap();
        assert_eq!(
            read(&file),
            AgentSettings {
                batching: true,
                ..Default::default()
            }
        );
        let saved = changed(AgentSettings::preset(true), "patterns", "false", &json!({})).unwrap();
        super::super::atomic(&file, &serde_json::to_vec(&saved).unwrap()).unwrap();
        let loaded = read(&file);
        assert!(loaded.variations && !loaded.effective().variations);
        assert!(
            changed(loaded, "patterns", "true", &json!({}))
                .unwrap()
                .effective()
                .variations
        );
        assert!(changed(loaded, "workers", "3", &json!({})).is_err());
        assert!(changed(loaded, "other", "false", &json!({})).is_err());
    }
}
