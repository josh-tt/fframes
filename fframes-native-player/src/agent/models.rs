//! Composer choices come from the local CLI catalog. Never send the catalog's
//! model instructions, account data or other provider configuration to the WebView.
use super::Composer;
use serde::Serialize;
use serde_json::Value;
use std::sync::LazyLock;

#[derive(Serialize)]
pub(crate) struct Model {
    provider: &'static str,
    id: String,
    label: String,
    #[serde(skip)]
    audio_input: bool,
    efforts: Vec<String>,
    speeds: Vec<String>,
    default_effort: Option<String>,
}

const EFFORTS: &[&str] = &["minimal", "low", "medium", "high", "xhigh", "max", "ultra"];

fn catalog(data: &Value) -> Vec<Model> {
    let mut models = Vec::new();
    for m in data["models"].as_array().into_iter().flatten() {
        let Some(id) = m["slug"].as_str() else {
            continue;
        };
        if m["visibility"] != "list" || id.is_empty() {
            continue;
        }
        let efforts = m["supported_reasoning_levels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r["effort"].as_str())
            .filter(|e| EFFORTS.contains(e))
            .map(str::to_owned)
            .collect();
        let speeds = m["service_tiers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| match v["id"].as_str()? {
                "priority" => Some("fast".to_owned()),
                "ultrafast" => Some("ultrafast".to_owned()),
                _ => None,
            })
            .collect();
        models.push(Model {
            provider: "codex",
            id: id.into(),
            audio_input: m["input_modalities"]
                .as_array()
                .is_some_and(|v| v.iter().any(|x| x == "audio")),
            label: m["display_name"].as_str().unwrap_or(id).into(),
            efforts,
            speeds,
            default_effort: m["default_reasoning_level"].as_str().map(str::to_owned),
        });
    }
    for (id, label) in [
        ("opus", "Claude Opus"),
        ("sonnet", "Claude Sonnet"),
        ("haiku", "Claude Haiku"),
    ] {
        models.push(Model {
            provider: "claude",
            id: id.into(),
            label: label.into(),
            audio_input: false,
            efforts: ["low", "medium", "high", "xhigh", "max"]
                .map(String::from)
                .to_vec(),
            speeds: vec![],
            default_effort: None,
        });
    }
    models
}

pub(crate) static MODELS: LazyLock<Vec<Model>> = LazyLock::new(|| {
    let home = std::env::var_os("CODEX_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .map(|p| std::path::PathBuf::from(p).join(".codex"))
        });
    let cache: Value = home
        .and_then(|h| std::fs::read(h.join("models_cache.json")).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    // Desktop and standalone Codex share a cache, even when their model catalogs differ.
    let output = |args: &[&str]| {
        let result = super::provider::cli("codex").ok()?.args(args).output().ok()?;
        result.status.success().then_some(result.stdout)
    };
    let version = output(&["--version"]).and_then(|bytes| String::from_utf8(bytes).ok());
    if let Some(version) = version.as_deref().and_then(|s| s.split_whitespace().last())
        && cache["client_version"].as_str() != Some(version)
        && let Some(bytes) = output(&["debug", "models"])
        && let Ok(current) = serde_json::from_slice::<Value>(&bytes)
        && current["models"].is_array()
    {
        return catalog(&current);
    }
    catalog(&cache)
});

impl Composer {
    pub fn supports_audio_input(&self) -> bool {
        MODELS
            .iter()
            .any(|m| m.provider == self.provider && m.id == self.model && m.audio_input)
    }

    pub fn updated(
        mut self,
        provider: Option<String>,
        model: Option<String>,
        effort: Option<String>,
        speed: Option<String>,
        plan: Option<bool>,
    ) -> Result<Self, String> {
        if let Some(p) = provider
            && self.provider != p
        {
            self.provider = p;
            self.model.clear();
            self.effort = None;
            self.speed = None;
        }
        if let Some(m) = model
            && self.model != m
        {
            self.model = m;
            self.effort = None;
            self.speed = None;
        }
        if let Some(e) = effort {
            self.effort = (e != "default").then_some(e);
        }
        if let Some(s) = speed {
            self.speed = (s != "standard").then_some(s);
        }
        if let Some(p) = plan {
            self.plan = p;
        }
        self.validate(&MODELS)?;
        Ok(self)
    }
    fn validate(&self, models: &[Model]) -> Result<(), String> {
        if !matches!(self.provider.as_str(), "codex" | "claude") {
            return Err("Choose Codex or Claude".into());
        }
        let model = models
            .iter()
            .find(|m| m.provider == self.provider && m.id == self.model);
        if let Some(e) = &self.effort
            && (!EFFORTS.contains(&e.as_str())
                || (self.provider == "claude" && matches!(e.as_str(), "minimal" | "ultra"))
                || model.is_some_and(|m| !m.efforts.contains(e)))
        {
            return Err("Unsupported reasoning effort for this model".into());
        }
        if let Some(s) = &self.speed
            && !model.is_some_and(|m| m.speeds.contains(s))
        {
            return Err("Choose a Codex model that supports this speed".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_visible_models_and_known_settings_reach_composer() {
        let models = catalog(&json!({"models":[
            {"slug":"hidden","visibility":"hide"},
            {"slug":"sol","visibility":"list","instructions":"private",
             "supported_reasoning_levels":[{"effort":"low"}],
             "service_tiers":[{"id":"priority"},{"id":"ultrafast"},{"id":"other"}]}
        ]}));
        assert_eq!(models.iter().filter(|m| m.provider == "codex").count(), 1);
        assert!(!json!(models).to_string().contains("private"));
        let mut c = Composer {
            model: "sol".into(),
            effort: Some("low".into()),
            speed: Some("fast".into()),
            ..Default::default()
        };
        assert!(c.validate(&models).is_ok());
        c.speed = Some("ultrafast".into());
        assert!(c.validate(&models).is_ok());
        c.effort = Some("high".into());
        assert!(c.validate(&models).is_err());
        let claude = c
            .updated(
                Some("claude".into()),
                Some("sonnet".into()),
                None,
                None,
                None,
            )
            .unwrap();
        assert_eq!((claude.effort.clone(), claude.speed.clone()), (None, None));
        assert!(
            claude
                .updated(None, None, None, Some("fast".into()), None)
                .is_err()
        );
    }
}
