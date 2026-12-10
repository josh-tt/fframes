//! Per-project conversation. Only the window thread can commit an agent draft.
mod activity;
mod arrangement;
mod batch;
mod citations;
mod job_tools;
mod library_tools;
pub(crate) mod models;
pub mod provider;
pub(crate) mod region_search;
pub use citations::Citation;
mod reads;
pub(crate) mod settings;
mod tools;
use crate::projects::document::{atomic, id};
use fframes::SampleArrangement;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
pub use tools::Draft;

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct References {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub libraries: BTreeMap<String, crate::projects::library::Source>,
    #[serde(default)]
    pub playhead_seconds: Option<f64>,
    #[serde(default)]
    pub snap: fframes::SnapDivision,
    pub selected: BTreeSet<String>,
    pub tracks: BTreeMap<String, String>,
    pub cycle: Option<Value>,
}
impl References {
    pub fn capture(
        text: &str,
        song: &SampleArrangement,
        selection: &BTreeSet<String>,
        cycle: Option<Value>,
        prior: Option<(&str, &Self)>,
    ) -> Result<Self, String> {
        let mut r = Self {
            selected: selection.clone(),
            cycle,
            ..Default::default()
        };
        let tokens = |s: &str| {
            s.split(|c: char| !(c.is_alphanumeric() || c == '@' || c == '_'))
                .filter(|s| s.starts_with('@'))
                .map(str::to_ascii_lowercase)
                .collect::<BTreeSet<_>>()
        };
        if let Some((s, p)) = prior
            && (tokens(s).contains("@selected") || !tokens(text).contains("@selected"))
        {
            r.selected = p.selected.clone();
        }
        for t in tokens(text) {
            let previous = prior
                .filter(|(s, _)| tokens(s).contains(&t))
                .map(|(_, p)| p);
            if t == "@selected" && r.selected.is_empty() {
                return Err("No regions selected".into());
            }
            if t == "@cycle" {
                if let Some(p) = previous {
                    r.cycle = p.cycle.clone()
                }
                if r.cycle.is_none() {
                    return Err("No Cycle range marked".into());
                }
            }
            if let Some(n) = t.strip_prefix("@a").and_then(|v| v.parse::<usize>().ok()) {
                let id = previous
                    .and_then(|p| p.tracks.get(&t))
                    .cloned()
                    .or_else(|| song.tracks.get(n.checked_sub(1)?).map(|t| t.id.clone()))
                    .ok_or_else(|| format!("Unknown track {t}"))?;
                r.tracks.insert(t, id);
            }
        }
        Ok(r)
    }
}
/// Provider turn totals. Cached input is already included in input_tokens.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenUsage {
    pub input_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncached_input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_creation_input_tokens: Option<u64>,
    pub output_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_output_tokens: Option<u64>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Turn {
    /// Read-only reply displaying the original edit's live region list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_list_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_search: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_previews: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub citations: BTreeMap<String, Citation>,
    #[serde(default)]
    pub started_at_ms: Option<u64>,
    #[serde(default)]
    pub elapsed_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_api_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_usage: Option<TokenUsage>,
    #[serde(default)]
    pub settings: Option<settings::AgentSettings>,
    #[serde(default)]
    pub tool_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested: Option<Composer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    pub id: String,
    pub text: String,
    pub provider: String,
    pub model: String,
    pub plan: bool,
    pub refs: References,
    pub status: String,
    #[serde(default)]
    pub plan_base: Option<String>,
    pub answer: String,
    pub activity: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recorded: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub committed: Option<bool>,
    pub affected: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub region_changes: BTreeMap<String, String>,
}
// Handle standalone display requests locally. Compound edits, explicit table requests,
// ambiguous counts and other conversation continue through the usual provider.
fn region_list_source<'a>(message: &str, history: &'a [Turn]) -> Option<&'a Turn> {
    let normalized = message
        .trim()
        .trim_end_matches(['.', '?', '!'])
        .to_ascii_lowercase();
    // This small display grammar accepts the same words with missing spaces.
    // Match the entire request so instructions after it still reach the provider.
    let compact: String = normalized.split_whitespace().collect();
    let mut w = compact.as_str();
    w = w.strip_prefix("please").unwrap_or(w);
    w = w
        .strip_prefix("canyou")
        .or_else(|| w.strip_prefix("couldyou"))
        .unwrap_or(w);
    w = w.strip_prefix("show").or_else(|| w.strip_prefix("list"))?;
    w = w.strip_prefix("me").unwrap_or(w);
    w = w
        .strip_prefix("those")
        .or_else(|| w.strip_prefix("these"))
        .or_else(|| w.strip_prefix("the"))
        .unwrap_or(w);
    w = w.strip_suffix("please").unwrap_or(w);
    let count = w
        .strip_suffix("changedregions")
        .or_else(|| w.strip_suffix("changedregion"))
        .or_else(|| w.strip_suffix("regionsyouchanged"))?;
    let source = history
        .iter()
        .rev()
        .find(|t| t.status == "complete" && !t.affected.is_empty())?;
    match count {
        "" => Some(source),
        word => {
            let n = word.parse::<usize>().ok().or_else(|| {
                [
                    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
                    "ten", "eleven", "twelve",
                ]
                .iter()
                .position(|s| *s == word)
            })?;
            (n == source.affected.len()).then_some(source)
        }
    }
}

// Only used to detect changes between a plan and its implementation, never as an identity.
pub fn fingerprint(song: &SampleArrangement) -> String {
    use std::hash::{DefaultHasher, Hasher};
    let mut h = DefaultHasher::new();
    h.write(&serde_json::to_vec(song).expect("serializable arrangement"));
    format!("{:016x}", h.finish())
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Composer {
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub speed: Option<String>,
    pub provider: String,
    pub model: String,
    pub plan: bool,
}
impl Turn {
    pub fn requested_composer(&self) -> Composer {
        self.requested.clone().unwrap_or_else(|| Composer {
            provider: self.provider.clone(),
            model: self.model.clone(),
            plan: self.plan,
            ..Default::default()
        })
    }
}
impl Default for Composer {
    fn default() -> Self {
        Self {
            provider: "codex".into(),
            effort: None,
            speed: None,
            model: String::new(),
            plan: false,
        }
    }
}
#[derive(Default, Serialize, Deserialize)]
pub struct History {
    pub turns: Vec<Turn>,
    pub paused: bool,
    #[serde(default)]
    pub composer: Composer,
}
pub enum Event {
    Activity(String),
    ProviderInfo(Option<String>, Option<String>, Option<String>),
    Answer(String),
    Usage(TokenUsage),
    ProviderApiMs(u64),
    Done(Result<(), String>),
}
pub struct Run {
    pub started: std::time::Instant,
    pub id: String,
    pub draft: Arc<Mutex<Draft>>,
    pub cancel: Arc<AtomicBool>,
    pub events: mpsc::Receiver<Event>,
}
impl Drop for Run {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
pub struct Chat {
    pub history: History,
    path: PathBuf,
    pub run: Option<Run>,
    pub dirty: bool,
}
impl Chat {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        Self::open_after_reload(path, None)
    }
    pub(crate) fn open_after_reload(path: PathBuf, queued: Option<&str>) -> Result<Self, String> {
        let mut h: History = match std::fs::read(&path) {
            Ok(b) => {
                serde_json::from_slice(&b).map_err(|e| format!("Cannot read Agent history: {e}"))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => History::default(),
            Err(e) => return Err(e.to_string()),
        };
        let interrupted = h.turns.iter().any(|t| t.status == "running");
        for t in &mut h.turns {
            if t.status == "running" {
                t.status = "interrupted".into()
            }
        }
        h.paused = h
            .turns
            .iter()
            .find(|t| t.status == "queued")
            .is_some_and(|t| interrupted || h.paused || Some(t.id.as_str()) != queued);
        Ok(Self {
            history: h,
            path,
            run: None,
            dirty: true,
        })
    }
    pub fn save(&mut self) -> Result<(), String> {
        self.dirty = true;
        atomic(
            &self.path,
            &serde_json::to_vec(&self.history).map_err(|e| e.to_string())?,
        )
    }
    #[cfg(test)]
    pub fn enqueue(
        &mut self,
        text: String,
        provider: String,
        model: String,
        plan: bool,
        refs: References,
    ) -> Result<(), String> {
        self.enqueue_turn(
            text,
            Composer {
                provider,
                model,
                plan,
                ..Default::default()
            },
            refs,
            None,
        )
    }
    pub fn enqueue_turn(
        &mut self,
        text: String,
        composer: Composer,
        refs: References,
        source: Option<&Turn>,
    ) -> Result<(), String> {
        if text.trim().is_empty() || text.len() > 32000 {
            return Err("Enter a message of up to 32000 bytes".into());
        }
        let Composer {
            provider,
            model,
            plan,
            effort,
            speed,
        } = composer.clone();
        if !matches!(provider.as_str(), "codex" | "claude") {
            return Err("Choose Codex or Claude".into());
        }
        self.history.turns.push(Turn {
            region_list_from: None,
            region_search: None,
            audio_previews: Vec::new(),
            citations: source.map(|t| t.citations.clone()).unwrap_or_default(),
            region_changes: Default::default(),
            started_at_ms: None,
            elapsed_ms: None,
            provider_api_ms: None,
            token_usage: None,
            settings: Some(
                source
                    .and_then(|t| t.settings)
                    .unwrap_or_else(settings::current),
            ),
            tool_count: 0,
            requested: Some(composer),
            reasoning_effort: effort,
            speed,
            id: id(),
            text,
            provider,
            model,
            plan,
            refs,
            plan_base: source.and_then(|t| t.plan_base.clone()),
            status: "queued".into(),
            answer: String::new(),
            activity: vec![],
            recorded: false,
            committed: None,
            affected: Default::default(),
        });
        if let Err(e) = self.save() {
            self.history.turns.pop();
            return Err(e);
        }
        Ok(())
    }
    pub fn start(
        &mut self,
        song: &SampleArrangement,
        duration: f64,
        workspace: crate::projects::Shared,
    ) -> Result<(), String> {
        if self.run.is_some() || self.history.paused {
            return Ok(());
        }
        let Some(i) = self.history.turns.iter().position(|t| t.status == "queued") else {
            return Ok(());
        };
        let t = &self.history.turns[i];
        if let Some(source) = region_list_source(&t.text, &self.history.turns[..i]) {
            let (source_id, n) = (source.id.clone(), source.affected.len());
            let reply = &mut self.history.turns[i];
            reply.region_list_from = Some(source_id);
            reply.answer = format!(
                "Showing {} changed {} from the previous edit.",
                n,
                if n == 1 { "region" } else { "regions" }
            );
            reply.status = "complete".into();
            reply.elapsed_ms = Some(0);
            return self.save();
        }
        for id in t.refs.tracks.values() {
            if !song.tracks.iter().any(|s| &s.id == id) {
                return Err("Referenced track no longer exists".into());
            }
        }
        if !t.refs.selected.is_empty()
            && song
                .tracks
                .iter()
                .flat_map(|t| &t.regions)
                .filter(|r| t.refs.selected.contains(&r.id))
                .count()
                != t.refs.selected.len()
        {
            return Err("Referenced region no longer exists".into());
        }
        if t.plan_base
            .as_ref()
            .is_some_and(|base| base != &fingerprint(song))
        {
            return Err("The song changed since this plan. Ask for an updated plan.".into());
        }
        let context=self.history.turns[..i].iter().rev().filter(|t|t.status=="complete").take(16).map(|t|json!({"turn_id":t.id,"user":t.text,"assistant":t.answer,"citations":t.citations,"affected_regions":t.affected,"references":t.refs})).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>();
        let mut input = json!({"editor":"Use the fframes tools for song reads and edits. Region IDs identify sample placements. When naming a sample or library folder in your reply, insert the exact citation token from its tool result in place of the filename. The app displays its name.","conversation":context,"references":t.refs,"request":t.text,"mode":if t.plan{"plan (read only)"}else{"edit"}});
        let settings = t.settings.unwrap_or_default();
        if settings.composition {
            input["sample_selection"] = json!(
                "For open-ended new songs, first review all eligible pack names and counts via list_library_folders with trailing slash and next_offset. Respect requested packs. Alphabetical order is navigation only. Cite chosen samples in the plan using exact {{ref:...}} tokens. Reuse those citations as source_ref in arrangement tracks. Search only for missing roles or unavailable samples. Use find_compatible_sounds requests for independent roles when available, e.g. {\"requests\":[{\"pack\":\"Example Library\",\"query\":\"kick\",\"limit\":6},{\"pack\":\"Example Library\",\"query\":\"bass\",\"limit\":6}]}. Use exact folder paths from the overview. Compare shortlists before paging. Name tracks when creating them."
            );
        }
        if settings.composition
            && !t.plan
            && song.tracks.len() == 1
            && song.tracks[0].regions.is_empty()
            && song.sections.is_empty()
        {
            input["composition"] = json!(
                "For a new song, find_compatible_sounds and create_arrangement can place any audio at precise times, including one-shots and overlapping free-time material. Choose musical structure and tools to suit the request. Regular blocks are optional."
            );
        }
        if t.plan {
            input["edit_mode_tools"] = json!(Draft::catalog_for_mode(false, settings));
            input["planning"] = json!(
                "These are all tools available to Implement. Check each requested outcome against them. State unsupported steps explicitly before proposing executable steps. Plan itself is read-only. For arrangement plans, use a plain Markdown list with one item per section. Put the section name, bar or time range, and musical details together. State a shared tempo once. Use a table only if requested."
            );
        }
        let mut draft = Draft::with_settings(song.clone(), duration, t.plan, settings);
        draft.last_changed_turn = self.history.turns[..i]
            .iter()
            .rev()
            .find(|t| t.status == "complete" && !t.affected.is_empty())
            .map(|t| t.id.clone());
        draft.citation_turn = i + 1;
        for previous in self.history.turns[..i]
            .iter()
            .rev()
            .filter(|v| v.status == "complete")
            .take(16)
        {
            draft.citations.extend(previous.citations.clone());
        }
        draft.citations.extend(t.citations.clone());
        draft.media = Some(crate::projects::agent_media::MediaDraft::with_settings(
            workspace,
            t.refs.libraries.values().cloned().collect(),
            settings,
        )?);
        draft.playhead_seconds = t.refs.playhead_seconds;
        draft.snap = t.refs.snap;
        draft.cycle_beats = t.refs.cycle.as_ref().is_some_and(|c| c["beats"] == true);
        draft.cycle_enabled = t.refs.cycle.as_ref().is_some_and(|c| c["enabled"] == true);
        draft.selected = t.refs.selected.clone();
        draft.cycle = t
            .refs
            .cycle
            .as_ref()
            .and_then(|c| Some(c["start_seconds"].as_f64()?..c["end_seconds"].as_f64()?));
        let draft = Arc::new(Mutex::new(draft));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, events) = mpsc::channel();
        let run = Run {
            started: std::time::Instant::now(),
            id: t.id.clone(),
            draft: draft.clone(),
            cancel: cancel.clone(),
            events,
        };
        let composer = t.requested_composer();
        if t.plan {
            self.history.turns[i].plan_base = Some(fingerprint(song));
        }
        self.history.turns[i].started_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_millis() as u64);
        let activity_dir = self.path.with_file_name("AgentActivity");
        let turn_id = run.id.clone();
        self.history.turns[i].recorded = true;
        self.history.turns[i].status = "running".into();
        self.save()?;
        let origin = run.started;
        self.run = Some(run);
        std::thread::spawn(move || {
            let result = provider::run(&composer, input, draft.clone(), cancel, tx.clone(), origin);
            let record = std::mem::take(&mut draft.lock().unwrap().record);
            if let Err(e) = record.save(&activity_dir, &turn_id) {
                eprintln!("Agent activity unavailable: {e}");
            }
            let _ = tx.send(Event::Done(result));
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests;
impl References {
    pub fn capture_libraries(
        &mut self,
        text: &str,
        workspace: &crate::projects::Shared,
        prior: Option<&Self>,
    ) -> Result<(), String> {
        let mut rest = text;
        while let Some((_, tail)) = rest.split_once("@library:") {
            let mut stream = serde_json::Deserializer::from_str(tail).into_iter::<String>();
            let (label, len) = if tail.starts_with('"') {
                let label = stream
                    .next()
                    .and_then(|r| r.ok())
                    .ok_or("Choose a complete library mention")?;
                (label, stream.byte_offset())
            } else {
                let l = tail.split_whitespace().next().unwrap_or("");
                (l.to_owned(), l.len())
            };
            if label.is_empty() {
                return Err("Choose a library folder".into());
            }
            rest = &tail[len..];
            if let Some(s) = prior.and_then(|p| p.libraries.get(&label)) {
                self.libraries.insert(label, s.clone());
                continue;
            }
            let rows = workspace
                .lock()
                .unwrap()
                .agent_folder_choices(&label, usize::MAX);
            let mut matches = rows
                .as_array()
                .unwrap()
                .iter()
                .filter(|r| r["label"] == label);
            let row = matches.next().ok_or_else(|| {
                format!("Unknown library folder {label}. Pick it from autocomplete.")
            })?;
            if matches.next().is_some() {
                return Err("Ambiguous library folder".into());
            }
            self.libraries.insert(
                label,
                crate::projects::library::Source {
                    library: row["library"].as_str().unwrap().into(),
                    path: row["path"].as_str().unwrap().into(),
                },
            );
        }
        Ok(())
    }
}
