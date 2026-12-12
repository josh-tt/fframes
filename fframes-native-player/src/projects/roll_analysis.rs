//! Explicit, local analysis of a project reference. This never indexes a library.
use super::{
    FileStamp, Workspace,
    document::{self, Result},
    file_analysis,
    library::RollFilter,
    semantic,
};
use fframes_embeddings::{Encoder, SemanticModel, pack};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug)]
pub(crate) struct Need {
    pub asset: String,
    pub track: String,
    pub filter: RollFilter,
}
impl Need {
    pub fn message(&self) -> String {
        format!(
            "{} analysis missing for asset {}. Run analyze_roll_source with filter {} or disable this filter on track {}.",
            self.filter.label(),
            self.asset,
            self.filter.label().to_lowercase(),
            self.track
        )
    }
}
const DB: &str = "project-roll-analysis.sqlite";
fn hash(path: &Path) -> Result<Vec<u8>> {
    let mut dig = Sha256::new();
    std::io::copy(
        &mut std::fs::File::open(path).map_err(|e| e.to_string())?,
        &mut dig,
    )
    .map_err(|e| e.to_string())?;
    Ok(dig.finalize().to_vec())
}
fn version(filter: RollFilter) -> Result<String> {
    match filter {
        RollFilter::Character => Ok(format!("character-{}", file_analysis::VERSION)),
        RollFilter::Semantic => Ok(format!("clap-{}", pack::REVISION)),
        _ => Err("Choose character or semantic".into()),
    }
}
fn saved(prefs: &Path, path: &Path, filter: RollFilter) -> Option<Value> {
    let db = Connection::open_with_flags(prefs.join(DB), OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let s: String = db
        .query_row(
            "SELECT data FROM features WHERE hash=? AND kind=?",
            params![hash(path).ok()?, version(filter).ok()?],
            |r| r.get(0),
        )
        .ok()?;
    serde_json::from_str(&s).ok()
}
pub(super) fn embedding(prefs: &Path, path: &Path) -> Option<Vec<f32>> {
    let v: Vec<f32> = serde_json::from_value(saved(prefs, path, RollFilter::Semantic)?).ok()?;
    (v.len() == fframes_embeddings::DIM && v.iter().all(|x| x.is_finite())).then_some(v)
}
pub(super) fn character(prefs: &Path, path: &Path) -> Option<Value> {
    if let Ok(db) = Connection::open_with_flags(
        prefs.join("project-render-analysis.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    ) {
        let stamp = serde_json::to_string(&FileStamp::read(path)?).ok()?;
        if let Ok(row) = db.query_row(
            "SELECT result FROM renders WHERE path=? AND stamp=? AND version=?",
            params![
                path.as_os_str().as_encoded_bytes(),
                stamp,
                file_analysis::VERSION
            ],
            |r| r.get::<_, String>(0),
        ) && let Ok(mut data) = serde_json::from_str::<Value>(&row)
            && data["audio_file_analysis"]["families"].is_object()
        {
            return Some(data["audio_file_analysis"]["families"].take());
        }
    }
    saved(prefs, path, RollFilter::Character)
}
#[derive(Debug, Default, Clone)]
pub(super) struct Jobs(Arc<Mutex<Value>>);
pub(crate) struct Task {
    jobs: Jobs,
    prefs: PathBuf,
    path: PathBuf,
    asset: String,
    session: String,
    filter: RollFilter,
}
impl Jobs {
    pub(super) fn status(&self, session: &str) -> Value {
        let state = self.0.lock().unwrap();
        if state["session"] == session {
            state.clone()
        } else {
            json!({"status":"idle"})
        }
    }
}
impl Workspace {
    pub(crate) fn roll_analysis_status(&self) -> Value {
        self.roll_jobs.status(&self.session)
    }
    pub(super) fn analysis_task(
        &self,
        path: PathBuf,
        asset: String,
        filter: RollFilter,
    ) -> Result<Task> {
        version(filter)?;
        Ok(Task {
            jobs: self.roll_jobs.clone(),
            prefs: self.prefs.clone(),
            session: self.session.clone(),
            asset,
            path,
            filter,
        })
    }
    pub(crate) fn roll_task(&self, id: &str, filter: RollFilter) -> Result<Task> {
        let s = self.song()?;
        let a = s
            .doc
            .assets
            .iter()
            .find(|a| a.id == id)
            .ok_or("Unknown project asset")?;
        self.analysis_task(
            document::checked_file(s.path.parent().unwrap(), a)?,
            id.into(),
            filter,
        )
    }
}
impl Task {
    fn reserve(&self) -> Result<Value> {
        let mut state = self.jobs.0.lock().unwrap();
        if state["status"] == "running" {
            return Err("Roll analysis already running".into());
        }
        *state = json!({"session":self.session,"asset_id":self.asset,"filter":self.filter,"status":"running"});
        Ok(state.clone())
    }
    pub(crate) fn start(self) -> Result<Value> {
        let status = self.reserve()?;
        let jobs = self.jobs.clone();
        std::thread::Builder::new()
            .name("roll-reference".into())
            .spawn(move || {
                super::file_metadata::lower_priority();
                let _ = self.finish();
            })
            .map_err(|e| {
                jobs.0.lock().unwrap()["status"] = json!("failed");
                e.to_string()
            })?;
        Ok(status)
    }
    pub(crate) fn run(self) -> Result<Value> {
        self.reserve()?;
        self.finish()
    }
    fn finish(self) -> Result<Value> {
        let result = std::panic::catch_unwind(|| self.measure())
            .unwrap_or_else(|_| Err("Analysis worker failed".into()));
        let mut state = self.jobs.0.lock().unwrap();
        if let Err(e) = result {
            state["status"] = json!("failed");
            state["error"] = json!(e);
            return Err(e);
        }
        state["status"] = json!("ready");
        Ok(state.clone())
    }
    fn measure(&self) -> Result<()> {
        let path = &self.path;
        let stamp = FileStamp::read(path).ok_or("Missing project audio")?;
        let digest = hash(path)?;
        let kind = version(self.filter)?;
        let err = |e: rusqlite::Error| e.to_string();
        let db = Connection::open(self.prefs.join(DB)).map_err(err)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS features(hash BLOB,kind TEXT,data TEXT NOT NULL,PRIMARY KEY(hash,kind)) WITHOUT ROWID").map_err(err)?;
        if db
            .query_row(
                "SELECT 1 FROM features WHERE hash=? AND kind=?",
                params![digest, kind],
                |_| Ok(()),
            )
            .optional()
            .map_err(err)?
            .is_some()
        {
            return Ok(());
        }
        let data = match self.filter {
            RollFilter::Character => file_analysis::measure(path)?["families"].take(),
            RollFilter::Semantic => {
                let v = Encoder::open(&self.prefs)
                    .and_then(|mut e| e.embed_audio(&semantic::pcm(path)?, &mut || Ok(())))
                    .map_err(|e| e.to_string())?;
                json!(v)
            }
            _ => unreachable!(),
        };
        if FileStamp::read(path) != Some(stamp) {
            return Err("Audio changed during analysis".into());
        }
        db.execute(
            "INSERT OR REPLACE INTO features VALUES(?,?,?)",
            params![digest, kind, data.to_string()],
        )
        .map_err(err)?;
        Ok(())
    }
}
