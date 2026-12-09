//! Completed jobs are shared with the native panels. Grants last for one open project.
use super::*;
use crate::projects::{
    corpus::Operation,
    library::{included, under},
    processing::Request,
};
#[derive(Debug, Default)]
pub(in crate::projects) struct Access {
    corpus: Option<(String, Vec<Source>)>,
    datasets: BTreeMap<String, Vec<Source>>,
}
impl Workspace {
    pub(crate) fn remove_sample_plugin(&mut self, slot: usize) -> Result<Value> {
        let b = self
            .browser
            .as_mut()
            .filter(|b| b.editor)
            .or(self.saved_editor.as_mut())
            .ok_or("Open Sample Editor")?;
        if matches!(
            b.processing_state["status"].as_str(),
            Some("running" | "cancelling")
        ) {
            return Err("Wait for the render to finish or cancel it first".into());
        }
        let mut draft = if b.plugin_draft.is_object() {
            b.plugin_draft.clone()
        } else {
            let mut r = b.processing_state["result"]["recipe"].clone();
            if r.is_object() {
                r["base"] = json!({"from_job":b.processing_state["id"]});
            }
            r
        };
        let primary = draft["plugin"]
            .as_str()
            .ok_or("The chain is empty")?
            .to_owned();
        let mut fx = draft["effects"].as_array().cloned().unwrap_or_default();
        if slot == 0 || slot > fx.len() + 1 {
            return Err("Choose an existing plug-in slot (starting at 1)".into());
        }
        let mut info = b.plugin_info.clone();
        if slot == 1 && fx.is_empty() {
            draft = Value::Null;
            info = Value::Null;
        } else {
            if slot == 1 {
                let next = fx.remove(0);
                draft.as_object_mut().unwrap().remove("base");
                for key in ["plugin", "parameters", "automation"] {
                    draft[key] = next[key].clone();
                }
                if draft["input"].is_null() {
                    draft["input"] = b.processing_input.clone();
                }
                if draft["input"].is_null() {
                    return Err("Choose a sample source before removing the instrument".into());
                }
                draft["kind"] = json!("effect");
                draft["notes"] = json!([]);
                info = crate::projects::processing::plugins::inspect_ui(
                    draft["plugin"].as_str().ok_or("Missing effect")?,
                )?;
            } else {
                fx.remove(slot - 2);
                if !info.is_object() {
                    info = crate::projects::processing::plugins::inspect_ui(&primary)?;
                }
            }
            draft["effects"] = json!(fx);
            info["selected_fx"] = Value::Null;
        }
        b.plugin_candidates = None;
        b.plugin_adding_effect = false;
        b.missing_take_plugins.clear();
        b.processing_state = Value::Null;
        b.plugin_info = info;
        b.plugin_draft = draft;
        Ok(json!({"removed_slot":slot,"plugin_draft":b.plugin_draft}))
    }
    pub(crate) fn start_plugin_preview(
        &mut self,
        q: crate::projects::processing::plugins::Render,
    ) -> Result<Value> {
        let v = self.render_plugin(q)?;
        self.processing.agent_access = true;
        let b = if self.media_tab() == "editor" {
            self.browser.as_mut().unwrap()
        } else {
            self.saved_editor.get_or_insert_with(Default::default)
        };
        b.plugin_draft = Value::Null;
        b.plugin_info = Value::Null;
        b.plugin_candidates = None;
        b.processing_open = true;
        b.processing_state = v.clone();
        b.missing_take_plugins.clear();
        b.processing_input = v["input"].clone();
        b.scroll = 0.;
        Ok(v)
    }
}
impl MediaDraft {
    pub fn remove_sample_plugin(&self, slot: usize) -> Result<Value> {
        let prefs = self.bound_workspace()?.prefs.clone();
        crate::session::request_bound(
            &prefs,
            Some(std::process::id()),
            Some(self.session.clone()),
            crate::session::SessionCommand::RemoveSamplePlugin { slot },
        )
        .map_err(|e| e.to_string())
    }
    pub fn start_audio_job(&self, q: Request, track: Option<&str>) -> Result<Value> {
        let mut w = self.bound_workspace()?;
        for i in std::iter::once(&q.input).chain(q.other.iter()) {
            if let Some(l) = &i.library {
                self.check_scope(track, &Source::parse(l)?)?;
            }
        }
        let v = w.start_processing(q)?;
        w.processing.grant_for_turn(&self.preview_lifetime);
        Ok(v)
    }
    pub fn render_plugin(&self, q: crate::projects::processing::plugins::Render) -> Result<Value> {
        let mut w = self.bound_workspace()?;
        let v = w.render_plugin(q)?;
        w.processing.grant_for_turn(&self.preview_lifetime);
        Ok(v)
    }
    pub fn plugin_clip(&self, asset: &str) -> Result<Value> {
        let _workspace = self.bound_workspace()?;
        self.doc.plugin_clip(asset)
    }
    pub fn has_audio_job(&self, id: &str) -> bool {
        self.bound_workspace()
            .is_ok_and(|w| w.processing.granted(id))
    }
    fn check_audio(w: &Workspace, id: &str) -> Result<()> {
        if !w.processing.granted(id) {
            return Err("Unknown Agent audio job in this project".into());
        }
        Ok(())
    }
    pub fn audio_status(&self, id: &str, cancel: bool) -> Result<Value> {
        let w = self.bound_workspace()?;
        Self::check_audio(&w, id)?;
        if cancel {
            w.processing.cancel(id)?;
        }
        w.processing.status(id)
    }
    pub fn preview_output(&self, id: &str, output: Option<usize>) -> Result<Value> {
        let prefs = {
            let w = self.bound_workspace()?;
            Self::check_audio(&w, id)?;
            w.prefs.clone()
        };
        crate::session::request_bound(
            &prefs,
            Some(std::process::id()),
            Some(self.session.clone()),
            crate::session::SessionCommand::AuditionAudioProcessing {
                id: id.to_owned(),
                output,
            },
        )
        .map_err(|e| e.to_string())
    }
    pub fn apply_output(
        &mut self,
        song: &mut SampleArrangement,
        duration: &mut f64,
        id: &str,
        a: Value,
    ) -> Result<Value> {
        let mut doc = self.doc.clone();
        doc.arrangement = doc.translate(song, true)?;
        doc.duration_seconds = *duration;
        let (pending, patch, v) = {
            let w = self.bound_workspace()?;
            Self::check_audio(&w, id)?;
            let p = w.processing.output(id)?;
            let a = p.parse_apply(a)?;
            let (new, v) = p.prepare_apply(id, a, &mut doc, |name| {
                let data = self
                    .staged
                    .iter()
                    .find(|(_, a, _)| a.name == name)
                    .map(|(_, _, d)| d)
                    .or_else(|| w.song().ok()?.media.get(name))?;
                match data {
                    AudioData::Preloaded(p) => Some(p.duration_in_seconds() as f64),
                    _ => None,
                }
            })?;
            let patch = new
                .as_ref()
                .map(|(a, _)| p.stage_patch(&self.root, a))
                .transpose()?
                .flatten();
            let pending = if let Some((asset, path)) = new {
                let dir = self.root.join("Samples");
                if dir.canonicalize().ok().as_ref() != Some(&dir) {
                    return Err("Invalid Samples directory".into());
                }
                let mut tmp = tempfile::Builder::new()
                    .suffix(".wav")
                    .tempfile_in(dir)
                    .map_err(|e| e.to_string())?;
                std::io::copy(
                    &mut fs::File::open(path).map_err(|e| e.to_string())?,
                    &mut tmp,
                )
                .map_err(|e| e.to_string())?;
                let data = document::decode(tmp.path())?;
                Some((tmp, asset, data))
            } else {
                None
            };
            (pending, patch, v)
        };
        *song = doc.translate(&doc.arrangement, false)?;
        *duration = doc.duration_seconds;
        self.doc = doc;
        self.staged.extend(pending);
        self.patches.extend(patch);
        Ok(v)
    }
    fn check_folders(&self, scopes: &[Source], track: Option<&str>) -> Result<()> {
        let (_, inc, exc, ok) = self.rules(track, true);
        if !ok
            || scopes.is_empty()
            || scopes.iter().any(|s| {
                !included(inc, exc, &s.library, &s.path)
                    || exc
                        .iter()
                        .any(|e| e.library == s.library && under(&e.path, &s.path))
            })
        {
            return Err("Corpus requires fully approved folders".into());
        }
        Ok(())
    }
    pub fn start_corpus_job(&self, op: Operation, track: Option<&str>) -> Result<Value> {
        let mut w = self.bound_workspace()?;
        let scopes = match &op {
            Operation::Fit { spec } => spec
                .scopes
                .iter()
                .map(|s| Source::parse(s))
                .collect::<Result<Vec<_>>>()?,
            Operation::List | Operation::Delete { .. } | Operation::DeleteModel { .. } => {
                return Err("Global corpus management is only available in Libraries".into());
            }
            _ => {
                let v = json!(op);
                let h = v["dataset"].as_str().ok_or("Missing dataset")?;
                w.agent_jobs
                    .datasets
                    .get(h)
                    .cloned()
                    .ok_or("Unknown Agent dataset in this project")?
            }
        };
        self.check_folders(&scopes, track)?;
        let c = w.catalog.clone();
        let prefs = w.prefs.clone();
        let v = w.corpus.submit(prefs, c, op)?;
        w.agent_jobs.corpus = Some((v["id"].as_str().unwrap().into(), scopes));
        Ok(v)
    }
    pub fn corpus_status(&self, id: &str, cancel: bool) -> Result<Value> {
        let mut w = self.bound_workspace()?;
        let (_, scopes) = w
            .agent_jobs
            .corpus
            .clone()
            .filter(|(k, _)| k == id && w.corpus.state["id"] == id)
            .ok_or("Unknown Agent corpus job in this project")?;
        if cancel {
            w.corpus.cancel(id)?;
        }
        let v = w.corpus.state.clone();
        if v["operation"] == "fit"
            && let Some(h) = v["result"]["dataset"].as_str()
        {
            w.agent_jobs.datasets.insert(h.to_owned(), scopes);
        }
        Ok(v)
    }
}
