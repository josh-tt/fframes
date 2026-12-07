//! Machine-local cache. A single worker probes files off the playback and UI threads.
use super::{
    document::Result,
    library::{Catalog, Library},
};
use fframes::media::audio_file_metadata::{
    AudioFileMetadata, AudioFileProperties, read_audio_file_metadata,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, SystemTime},
};

pub(super) const READER_VERSION: i32 = 2;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileStamp {
    bytes: u64,
    modified_ns: u64,
}
impl FileStamp {
    pub(super) fn read(path: &Path) -> Option<Self> {
        let m = fs::symlink_metadata(path).ok()?;
        if !m.is_file() {
            return None;
        }
        Some(Self {
            bytes: m.len(),
            modified_ns: m
                .modified()
                .ok()?
                .duration_since(SystemTime::UNIX_EPOCH)
                .ok()?
                .as_nanos()
                .try_into()
                .ok()?,
        })
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<Value>,
    #[serde(skip)]
    pub stale_version: Option<i32>,
    #[serde(skip)]
    pub nearest_midi_note: Option<i32>,
    #[serde(skip)]
    pub filter_facts: super::library_filters::Facts,
    pub audio_file_properties: Option<AudioFileProperties>,
    pub audio_file_metadata: Option<AudioFileMetadata>,
    pub error: Option<String>,
}
impl Record {
    fn from_result(v: Result<(AudioFileProperties, AudioFileMetadata)>) -> Self {
        match v {
            Ok((p, m)) => Self {
                analysis: None,
                stale_version: None,
                nearest_midi_note: None,
                filter_facts: Default::default(),
                audio_file_properties: Some(p),
                audio_file_metadata: Some(m),
                error: None,
            },
            Err(e) => Self {
                analysis: None,
                stale_version: None,
                nearest_midi_note: None,
                filter_facts: Default::default(),
                audio_file_properties: None,
                audio_file_metadata: None,
                error: Some(e),
            },
        }
    }
    pub fn matches(&self, q: &str) -> bool {
        self.audio_file_metadata.as_ref().is_some_and(|m| {
            m.tags
                .values()
                .chain(m.broadcast_wave.values())
                .any(|v| v.to_lowercase().contains(q))
                || m.apple.as_ref().is_some_and(|a| a.matches(q))
        })
    }
    pub fn summary(&self) -> String {
        let Some(m) = &self.audio_file_metadata else {
            return "Metadata unavailable".into();
        };
        let mut parts = vec![];
        if let Some(v) = m.tags.get("bpm") {
            parts.push(format!("{v} BPM (tag)"))
        }
        if let Some(v) = m.tags.get("musical_key") {
            parts.push(format!("{v} (key tag)"))
        }
        if let Some(v) = self
            .audio_file_properties
            .as_ref()
            .and_then(|p| p.duration_seconds)
        {
            parts.push(format!("{v:.2} s"))
        }
        if !m.broadcast_wave.is_empty() {
            parts.push("BWF".into())
        }
        parts.join(" · ")
    }
}
type Row = (String, Option<FileStamp>, Record);
type Job = (Arc<Catalog>, String, bool);
#[derive(Debug)]
enum Update {
    Rows(String, Vec<Row>),
    Failure(String, String),
    Done(String),
    RhythmQueued(String),
    RhythmDone(String),
}
#[derive(Debug)]
pub(super) struct FileCache {
    analysis_reader: Option<Connection>,
    pub(super) jobs_pending: usize,
    rhythm_pending: BTreeMap<String, usize>,
    running: Arc<std::sync::Mutex<Option<(String, String)>>>,
    active_folder: Option<(String, String)>,
    jobs: Option<mpsc::Sender<Job>>,
    pub(super) playback: std::sync::Arc<std::sync::atomic::AtomicBool>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
    updates: mpsc::Receiver<Update>,
    rows: BTreeMap<String, BTreeMap<String, (Option<FileStamp>, Record)>>,
    errors: BTreeMap<String, String>,
}
impl Drop for FileCache {
    fn drop(&mut self) {
        self.shutdown();
    }
}
impl FileCache {
    pub(super) fn shutdown(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        self.jobs.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }

    pub fn idle() -> Self {
        Self {
            analysis_reader: None,
            active_folder: None,
            jobs_pending: 0,
            rhythm_pending: Default::default(),
            running: Default::default(),
            jobs: None,
            playback: Default::default(),
            stop: Default::default(),
            worker: None,
            updates: mpsc::channel().1,
            rows: Default::default(),
            errors: Default::default(),
        }
    }
    pub fn new(prefs: &Path, analysis: bool) -> Result<Self> {
        let path = prefs.join(if analysis {
            "audio-file-analysis.sqlite"
        } else {
            "audio-file-metadata.sqlite"
        });
        let conn = Connection::open(&path).map_err(|e| e.to_string())?;
        conn.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE IF NOT EXISTS records(library TEXT NOT NULL,path TEXT NOT NULL,stamp TEXT NOT NULL,version INTEGER NOT NULL,data TEXT NOT NULL,PRIMARY KEY(library,path));").map_err(|e|e.to_string())?;
        if analysis {
            conn.execute_batch("CREATE TABLE IF NOT EXISTS file_note_lookup(library TEXT,path TEXT,stamp TEXT,version INTEGER,midi INTEGER,PRIMARY KEY(library,path)); CREATE TRIGGER IF NOT EXISTS replace_file_note BEFORE INSERT ON records BEGIN DELETE FROM file_note_lookup WHERE library=NEW.library AND path=NEW.path; END; CREATE TRIGGER IF NOT EXISTS retire_file_note AFTER DELETE ON records BEGIN DELETE FROM file_note_lookup WHERE library=OLD.library AND path=OLD.path; END;").map_err(|e|e.to_string())?;
            super::rhythm::init(&conn, true).map_err(|e| e.to_string())?;
            super::library_filters::init(&conn).map_err(|e| e.to_string())?;
            super::key_estimate::init(&conn).map_err(|e| e.to_string())?;
            super::matching::index::init(&conn).map_err(|e| e.to_string())?;
        }
        let (jobs, rx) = mpsc::channel::<Job>();
        let (tx, updates) = mpsc::channel();
        let running = Arc::new(std::sync::Mutex::new(None));
        let current = running.clone();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopping = stop.clone();
        let playback = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let busy = playback.clone();
        let worker = std::thread::Builder::new()
            .name(
                if analysis {
                    "library-signal-analysis"
                } else {
                    "library-file-metadata"
                }
                .into(),
            )
            .spawn(move || {
                lower_priority();
                // Hydrate ordinary catalog rows first. Missing profiles only run in idle
                // slots between scan jobs, one file at a time, and resume by stamp.
                let mut backlog =
                    std::collections::VecDeque::<(String, PathBuf, String, String)>::new();
                loop {
                    let job = if backlog.is_empty() {
                        rx.recv().ok()
                    } else {
                        rx.try_recv().ok()
                    };
                    let Some((catalog, key, retry)) = job else {
                        if stopping.load(std::sync::atomic::Ordering::Relaxed) {
                            break;
                        }
                        pace(&busy, &stopping);
                        let Some((lib, path, rel, sig)) = backlog.pop_front() else {
                            break;
                        };
                        *current.lock().unwrap() = Some((lib.clone(), rel.clone()));
                        if let Err(e) = super::rhythm::ensure(
                            &conn,
                            &lib,
                            rel.as_bytes(),
                            &sig,
                            &path,
                            &stopping,
                        ) && !stopping.load(std::sync::atomic::Ordering::Relaxed)
                        {
                            eprintln!("Rhythm analysis {rel}: {e}")
                        }
                        *current.lock().unwrap() = None;
                        let _ = tx.send(Update::RhythmDone(lib));
                        continue;
                    };
                    if stopping.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    if let Err(e) = process(
                        &conn,
                        &catalog,
                        &key,
                        retry,
                        &tx,
                        analysis,
                        &current,
                        &stopping,
                        &busy,
                        &mut backlog,
                    ) && tx.send(Update::Failure(key.clone(), e)).is_err()
                    {
                        break;
                    }
                    *current.lock().unwrap() = None;
                    if tx.send(Update::Done(key)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            analysis_reader: if analysis {
                Some(
                    Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                        .map_err(|e| e.to_string())?,
                )
            } else {
                None
            },
            active_folder: None,
            jobs_pending: 0,
            rhythm_pending: Default::default(),
            running,
            jobs: Some(jobs),
            playback,
            stop,
            worker: Some(worker),
            updates,
            rows: Default::default(),
            errors: Default::default(),
        })
    }
    pub fn schedule(&mut self, c: Arc<Catalog>, key: String, retry: bool) {
        self.errors.remove(&key);
        if self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send((c, key.clone(), retry)).is_ok())
        {
            self.jobs_pending += 1
        } else {
            self.errors.insert(key, "Library worker unavailable".into());
        }
    }
    pub fn poll(&mut self, c: &Catalog, deadline: std::time::Instant) -> bool {
        let active = self
            .running
            .lock()
            .unwrap()
            .as_ref()
            .map(|(k, p)| (k.clone(), p.rsplit_once('/').map_or("", |v| v.0).to_owned()));
        let mut changed = self.active_folder != active;
        self.active_folder = active;
        for _ in 0..256 {
            if std::time::Instant::now() >= deadline {
                break;
            }
            let Ok(update) = self.updates.try_recv() else {
                break;
            };
            changed = true;
            match update {
                Update::Rows(k, rows) => {
                    if let Ok(l) = c.get(&k) {
                        let map = self.rows.entry(k).or_default();
                        for (p, s, r) in rows {
                            if l.file_stamps
                                .as_ref()
                                .is_some_and(|v| v.get(&p).copied() == s)
                                && l.files.binary_search(&p).is_ok()
                                && c.owns(l, &p)
                            {
                                map.insert(p, (s, r));
                            }
                        }
                    }
                }
                Update::Failure(k, e) => {
                    self.errors.insert(k, e);
                }
                Update::RhythmQueued(k) => {
                    self.jobs_pending += 1;
                    *self.rhythm_pending.entry(k).or_default() += 1;
                }
                Update::RhythmDone(k) => {
                    self.jobs_pending -= 1;
                    *self.rhythm_pending.entry(k).or_default() -= 1;
                }
                Update::Done(k) => {
                    self.jobs_pending -= 1;
                    if let Some(map) = self.rows.get_mut(&k)
                        && let Ok(l) = c.get(&k)
                    {
                        map.retain(|p, _| l.files.binary_search(p).is_ok() && c.owns(l, p));
                    }
                }
            }
        }
        changed
    }
    pub fn get(&self, l: &Library, p: &str) -> Option<&Record> {
        let (stamp, r) = self.rows.get(&l.id)?.get(p)?;
        (l.file_stamps.as_ref()?.get(p).copied() == *stamp).then_some(r)
    }
    pub fn working_under(&self, key: &str, dir: &str) -> bool {
        self.active_folder.as_ref().is_some_and(|(k, p)| {
            k == key && (dir.is_empty() || p == dir || super::library::under(p, dir))
        })
    }
    pub fn worker_failed(&self, key: &str) -> bool {
        self.errors.contains_key(key)
    }
    pub fn progress(&self, c: &Catalog, l: &Library) -> Value {
        let (mut total, mut ready, mut failed, mut stale) = (0, 0, 0, 0);
        for p in &l.files {
            if c.owns(l, p) {
                total += 1;
                if let Some(r) = self.get(l, p) {
                    if r.stale_version.is_some() {
                        stale += 1
                    } else if r.error.is_some() {
                        failed += 1
                    } else {
                        ready += 1
                    }
                }
            }
        }
        json!({"rhythm_backfill_pending":self.rhythm_pending.get(&l.id).copied().unwrap_or(0),"total":total,"ready":ready,"failed":failed,"pending":total-ready-failed,"stale":stale,"worker_error":self.errors.get(&l.id)})
    }
    pub fn status(&self, l: &Library, p: &str) -> &'static str {
        if let Some(r) = self.get(l, p) {
            if r.stale_version.is_some() {
                "stale"
            } else if r.error.is_some() {
                "failed"
            } else {
                "ready"
            }
        } else if self
            .running
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|(k, f)| k == &l.id && f == p)
        {
            "running"
        } else {
            "pending"
        }
    }
    pub fn analysis_detail(&self, l: &Library, p: &str) -> Result<Value> {
        let stamp = l.file_stamps.as_ref().and_then(|s| s.get(p));
        let reader = self
            .analysis_reader
            .as_ref()
            .ok_or("Analysis cache unavailable")?;
        let saved: Option<(i32, String)> = reader
            .query_row(
                "SELECT version,data FROM records WHERE library=? AND path=? AND stamp=?",
                params![&l.id, p, serde_json::to_string(&stamp).unwrap()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let current = super::file_analysis::VERSION;
        let (version, data, error, status) = if let Some((v, s)) = saved {
            let record: Record = serde_json::from_str(&s).map_err(|e| e.to_string())?;
            let status = if v != current {
                "stale"
            } else if record.error.is_some() {
                "failed"
            } else {
                "ready"
            };
            (v, record.analysis, record.error, status)
        } else {
            (current, None, None, self.status(l, p))
        };
        Ok(
            json!({"library":l.id,"path":p,"musical_estimate":super::key_estimate::read(reader,&l.id,p,&serde_json::to_string(&stamp).unwrap()).map_err(|e|e.to_string())?,"analysis_version":version,"current_analysis_version":current,"audio_file_analysis_status":status,"audio_file_analysis":data,"error":error}),
        )
    }
    pub fn detail(&self, l: &Library, p: &str) -> Value {
        let r = self.get(l, p);
        json!({"library":l.id,"path":p,"metadata_reader_version":READER_VERSION,"audio_file_metadata_status":match r{None=>"pending",Some(r) if r.error.is_some()=>"failed",_=>"ready"},"audio_file_metadata":r.and_then(|v|v.audio_file_metadata.as_ref()),"audio_file_properties":r.and_then(|v|v.audio_file_properties.as_ref()),"error":r.and_then(|v|v.error.as_ref())})
    }
}
fn process(
    conn: &Connection,
    c: &Catalog,
    key: &str,
    retry: bool,
    tx: &mpsc::Sender<Update>,
    analysis: bool,
    running: &std::sync::Mutex<Option<(String, String)>>,
    stopping: &std::sync::atomic::AtomicBool,
    busy: &std::sync::atomic::AtomicBool,
    backlog: &mut std::collections::VecDeque<(String, PathBuf, String, String)>,
) -> Result<()> {
    let version = if analysis {
        super::file_analysis::VERSION
    } else {
        READER_VERSION
    };
    let l = c.get(key)?;
    let Some(stamps) = &l.file_stamps else {
        return Ok(());
    };
    let err = |e: rusqlite::Error| e.to_string();
    // Retire entries only against a previously published, successful directory scan.
    let obsolete = conn
        .prepare("SELECT path FROM records WHERE library=?")
        .map_err(err)?
        .query_map([key], |r| r.get::<_, String>(0))
        .map_err(err)?
        .filter_map(|r| r.ok())
        .filter(|p| l.files.binary_search(p).is_err() || !c.owns(l, p))
        .collect::<Vec<_>>();
    for p in obsolete {
        if stopping.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(());
        }
        conn.execute(
            "DELETE FROM records WHERE library=? AND path=?",
            params![key, p],
        )
        .map_err(err)?;
    }
    let mut rows = vec![];
    let mut last = std::time::Instant::now();
    for p in l.files.iter().filter(|p| c.owns(l, p)) {
        if stopping.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(());
        }
        *running.lock().unwrap() = Some((key.into(), p.clone()));
        let stamp = stamps.get(p).copied();
        let sig = serde_json::to_string(&stamp).unwrap();
        let saved: Option<(i32, String)> = conn
            .query_row(
                if analysis { "SELECT r.version,CASE WHEN m.path IS NULL THEN r.data ELSE '{}' END FROM records r LEFT JOIN match_files m USING(library,path,stamp,version) WHERE r.library=? AND r.path=? AND r.stamp=?" } else { "SELECT version,data FROM records WHERE library=? AND path=? AND stamp=?" },
                params![key, p, sig],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?;
        if analysis && let Some((v, raw)) = &saved {
            conn.prepare_cached(
                "INSERT OR IGNORE INTO match_status VALUES(?,?,?,?,json_extract(?, '$.error'))",
            )
            .map_err(err)?
            .execute(params![key, p, sig, v, raw])
            .map_err(err)?;
        }
        let cached = saved
            .and_then(|(v, s)| {
                serde_json::from_str::<Record>(&s).ok().map(|mut r| {
                    r.stale_version = (v != version).then_some(v);
                    r
                })
            })
            .filter(|r| !retry || r.error.is_none());
        if let Some(old) = cached.as_ref().filter(|r| r.stale_version.is_some()) {
            tx.send(Update::Rows(
                key.into(),
                vec![(p.clone(), stamp, old.clone())],
            ))
            .map_err(|e| e.to_string())?;
            if !l.root.is_dir() {
                continue;
            }
        }
        let mut fresh = None;
        let mut record = if let Some(r) = cached.filter(|r| r.stale_version.is_none()) {
            r
        } else {
            if !l.root.is_dir() {
                continue;
            }
            let path: PathBuf = l.root.join(p);
            let record = if stamp.is_none()
                || path.canonicalize().ok().as_ref() != Some(&path)
                || FileStamp::read(&path) != stamp
            {
                Err("File changed or is unavailable. Refresh the library.".into())
            } else {
                pace(busy, stopping);
                let v = if analysis {
                    super::file_analysis::measure_profile(&path).map(|(data, profile)| {
                        fresh = Some(profile);
                        Record {
                            analysis: Some(data),
                            stale_version: None,
                            nearest_midi_note: None,
                            filter_facts: Default::default(),
                            audio_file_metadata: None,
                            audio_file_properties: None,
                            error: None,
                        }
                    })
                } else {
                    Ok(Record::from_result(read_audio_file_metadata(&path)))
                };
                if FileStamp::read(&path) != stamp {
                    Err("File changed during library read. Refresh the library.".into())
                } else {
                    v
                }
            };
            if !l.root.is_dir() {
                continue;
            }
            let r = record.unwrap_or_else(|e| Record::from_result(Err(e)));
            conn.execute(
                "INSERT OR REPLACE INTO records VALUES(?,?,?,?,?)",
                params![
                    key,
                    p,
                    sig,
                    version,
                    serde_json::to_string(&r).map_err(|e| e.to_string())?
                ],
            )
            .map_err(err)?;
            r
        };
        // Keep progress in memory. Slice vectors stay in SQLite until explicitly requested.
        if analysis && let Some(data) = record.analysis.take() {
            super::matching::index::store(conn, key, p, &sig, version, &data).map_err(err)?;
        }
        if analysis {
            if record.error.is_none() && l.root.is_dir() {
                if let Some(profile) = fresh {
                    super::rhythm::store(conn, key, p.as_bytes(), &sig, &profile).map_err(err)?
                } else if !super::rhythm::present(conn, key, p.as_bytes(), &sig)?
                    || !super::matching::rhythm::indexed(conn, key, p.as_bytes(), &sig)?
                {
                    backlog.push_back((key.to_owned(), l.root.join(p), p.clone(), sig.clone()));
                    tx.send(Update::RhythmQueued(key.to_owned()))
                        .map_err(|e| e.to_string())?;
                }
            }
            // Hydrate the lightweight browser rows on the existing background worker. Read
            // the exact f64 measurement once per revision, even for a pre-feature cache.
            let cached:Option<Option<i32>>=conn.prepare_cached("SELECT midi FROM file_note_lookup WHERE library=? AND path=? AND stamp=? AND version=?").map_err(err)?.query_row(params![key,p,sig,version],|r|r.get(0)).optional().map_err(err)?;
            record.nearest_midi_note = if let Some(m) = cached {
                m
            } else {
                let hz:Option<f64>=conn.prepare_cached("SELECT json_extract(data,'$.analysis.families.pitch.median_voiced_pitch_hz') FROM records WHERE library=? AND path=? AND stamp=? AND version=?").map_err(err)?.query_row(params![key,p,sig,version],|r|r.get(0)).optional().map_err(err)?.flatten();
                let m = hz.and_then(super::note::midi);
                conn.prepare_cached("INSERT OR REPLACE INTO file_note_lookup VALUES(?,?,?,?,?)")
                    .map_err(err)?
                    .execute(params![key, p, sig, version, m])
                    .map_err(err)?;
                m
            };
            super::key_estimate::ensure(conn, key, p, &sig, &l.root.join(p)).map_err(err)?;
            record.filter_facts =
                super::library_filters::load(conn, key, p, &sig, version).map_err(err)?;
        }
        rows.push((p.clone(), stamp, record));
        if rows.len() >= 64 || last.elapsed() > Duration::from_millis(150) {
            tx.send(Update::Rows(key.into(), std::mem::take(&mut rows)))
                .map_err(|e| e.to_string())?;
            last = std::time::Instant::now();
        }
    }
    if !rows.is_empty() {
        tx.send(Update::Rows(key.into(), rows))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

impl super::Workspace {
    pub(crate) fn set_analysis_playback(&self, playing: bool) {
        for cache in [&self.analysis, &self.metadata] {
            cache
                .playback
                .store(playing, std::sync::atomic::Ordering::Relaxed)
        }
    }
}
fn pace(playing: &std::sync::atomic::AtomicBool, stop: &std::sync::atomic::AtomicBool) {
    use std::sync::atomic::Ordering::Relaxed;
    if playing.load(Relaxed) && !stop.load(Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(3))
    }
}
pub(super) fn lower_priority() {
    // These APIs only affect the calling worker. Failure leaves its normal scheduling intact.
    #[cfg(target_os = "macos")]
    unsafe {
        unsafe extern "C" {
            fn pthread_set_qos_class_self_np(class: u32, relative_priority: i32) -> i32;
        }
        let _ = pthread_set_qos_class_self_np(0x11, 0); // QOS_CLASS_UTILITY
    }
    #[cfg(windows)]
    unsafe {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
        }
        let _ = SetThreadPriority(GetCurrentThread(), -1);
    }
}
