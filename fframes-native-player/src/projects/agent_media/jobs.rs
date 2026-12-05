//! Completed jobs are shared with the native panels. Grants last for one open project.
use super::*;
use crate::projects::{
    corpus::Operation,
    library::{included, under},
    processing::{Apply, Request},
};
#[derive(Debug, Default)]
pub(in crate::projects) struct Access {
    audio: Option<String>,
    corpus: Option<(String, Vec<Source>)>,
    datasets: BTreeMap<String, Vec<Source>>,
}
impl Workspace {
    pub(crate) fn start_plugin_preview(
        &mut self,
        q: crate::projects::processing::plugins::Render,
    ) -> Result<Value> {
        let v = self.render_plugin(q)?;
        self.agent_jobs.audio = v["id"].as_str().map(str::to_owned);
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
        b.processing_input = v["input"].clone();
        b.scroll = 0.;
        Ok(v)
    }
}
impl MediaDraft {
    pub fn start_audio_job(&self, q: Request, track: Option<&str>) -> Result<Value> {
        let mut w = self.bound_workspace()?;
        for i in std::iter::once(&q.input).chain(q.other.iter()) {
            if let Some(l) = &i.library {
                self.check_scope(track, &Source::parse(l)?)?;
            }
        }
        let label = w.editor_source_label(&q.input)?;
        let other = q.other.as_ref().map(|i| json!(i)).unwrap_or_default();
        let v = w.start_processing(q)?;
        w.agent_jobs.audio = v["id"].as_str().map(str::to_owned);
        let b = if w.media_tab() == "editor" {
            w.browser.as_mut().unwrap()
        } else {
            w.saved_editor.get_or_insert_with(Default::default)
        };
        b.processing_open = true;
        b.inspection = Value::Null;
        b.processing_input = v["input"].clone();
        b.processing_other = other;
        b.source_label = label;
        b.processing_state = v.clone();
        b.scroll = 0.;
        Ok(v)
    }
    pub fn render_plugin(&self, q: crate::projects::processing::plugins::Render) -> Result<Value> {
        let mut w = self.bound_workspace()?;
        w.start_plugin_preview(q)
    }
    pub fn plugin_clip(&self, asset: &str) -> Result<Value> {
        self.bound_workspace()?.plugin_clip(asset)
    }
    fn check_audio(w: &Workspace, id: &str) -> Result<()> {
        if w.agent_jobs.audio.as_deref() != Some(id) {
            return Err("Unknown Agent audio job in this project".into());
        }
        w.processing.verify(id)
    }
    pub fn audio_status(&self, id: &str, cancel: bool) -> Result<Value> {
        let w = self.bound_workspace()?;
        Self::check_audio(&w, id)?;
        if cancel {
            w.processing.cancel(id)?;
        }
        Ok(w.processing.info())
    }
    pub fn preview_output(&self, id: &str, output: Option<usize>) -> Result<Value> {
        let prefs = {
            let w = self.bound_workspace()?;
            if w.processing.info()["previous_preview_id"] != id {
                Self::check_audio(&w, id)?;
            }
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
        a: Apply,
    ) -> Result<Value> {
        let mut doc = self.doc.clone();
        doc.arrangement = doc.translate(song, true)?;
        doc.duration_seconds = *duration;
        let (pending, patch, v) = {
            let w = self.bound_workspace()?;
            Self::check_audio(&w, id)?;
            let p = w.processing.product.as_ref().ok_or("No ready output")?;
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
