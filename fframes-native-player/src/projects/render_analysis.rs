//! Project renders share the library measurement code, never its catalog or search indexes.
use super::{FileStamp, document::Result, file_analysis, key_estimate};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
};

#[derive(Debug)]
pub(super) struct Cache {
    reader: Connection,
    jobs: Option<mpsc::Sender<PathBuf>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

fn stamp(path: &Path) -> Result<String> {
    if path.canonicalize().ok().as_deref() != Some(path) {
        return Err("Rendered WAV is unavailable at its project path".into());
    }
    serde_json::to_string(&FileStamp::read(path).ok_or("Rendered WAV is unavailable")?)
        .map_err(|e| e.to_string())
}

impl Drop for Cache {
    fn drop(&mut self) {
        self.shutdown();
    }
}
impl Cache {
    pub(super) fn shutdown(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        self.jobs.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }

    pub fn new(prefs: &Path) -> Result<Self> {
        let path = prefs.join("project-render-analysis.sqlite");
        let db = Connection::open(&path).map_err(|e| e.to_string())?;
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE IF NOT EXISTS renders(path BLOB PRIMARY KEY, stamp TEXT NOT NULL, version INTEGER NOT NULL, result TEXT NOT NULL);").map_err(|e| e.to_string())?;
        super::rhythm::init(&db, false).map_err(|e| e.to_string())?;
        let reader = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| e.to_string())?;
        let (jobs, rx) = mpsc::channel::<PathBuf>();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopping = stop.clone();
        let worker = std::thread::Builder::new()
            .name("project-render-analysis".into())
            .spawn(move || {
                super::file_metadata::lower_priority();
                for path in rx {
                    if stopping.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    if let Err(e) = measure_if_needed(&db, &path, &stopping) {
                        eprintln!("Project render analysis: {e}");
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            reader,
            jobs: Some(jobs),
            stop,
            worker: Some(worker),
        })
    }
    pub fn schedule(&self, path: PathBuf) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(path);
        }
    }
    pub fn detail(&self, path: &Path) -> Result<Value> {
        self.read_detail(path, true)
    }
    pub(super) fn read_detail(&self, path: &Path, schedule: bool) -> Result<Value> {
        let mut v = json!({"analysis_source":"project_render","analysis_version":file_analysis::VERSION,
            "current_analysis_version":file_analysis::VERSION,"audio_file_analysis_status":"pending",
            "audio_file_analysis":null,"musical_estimate":null,"error":null});
        match stamp(path) {
            Err(e) => {
                v["audio_file_analysis_status"] = json!("failed");
                v["error"] = json!(e);
            }
            Ok(s) => {
                let saved: Option<String> = self
                    .reader
                    .query_row(
                        "SELECT result FROM renders WHERE path=? AND stamp=? AND version=?",
                        params![
                            path.as_os_str().as_encoded_bytes(),
                            s,
                            file_analysis::VERSION
                        ],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?;
                if let Some(saved) = saved {
                    let mut fields: Value =
                        serde_json::from_str(&saved).map_err(|e| e.to_string())?;
                    if fields["audio_file_analysis"].is_object() {
                        v["musical_estimate"] =
                            key_estimate::estimate(&fields["audio_file_analysis"]["families"]);
                    }
                    for (k, val) in std::mem::take(
                        fields
                            .as_object_mut()
                            .ok_or("Invalid cached render analysis")?,
                    ) {
                        v[k] = val;
                    }
                } else if schedule {
                    self.schedule(path.to_owned());
                }
            }
        }
        Ok(v)
    }
}
fn measure_if_needed(
    db: &Connection,
    path: &Path,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<()> {
    let s = stamp(path)?;
    let key = path.as_os_str().as_encoded_bytes();
    let cached: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM renders WHERE path=? AND stamp=? AND version=?)",
            params![key, s, file_analysis::VERSION],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if cached {
        return super::rhythm::ensure(db, "", key, &s, path, stop);
    }
    let result = match file_analysis::measure_profile(path) {
        Ok((data, profile)) => {
            super::rhythm::store(db, "", key, &s, &profile).map_err(|e| e.to_string())?;
            json!({"audio_file_analysis_status":"ready","audio_file_analysis":data})
        }
        Err(e) => json!({"audio_file_analysis_status":"failed","error":e}),
    };
    if stamp(path)? == s {
        db.execute(
            "INSERT OR REPLACE INTO renders(path,stamp,version,result) VALUES(?,?,?,?)",
            params![key, s, file_analysis::VERSION, result.to_string()],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
