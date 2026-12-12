//! Machine-local cache. Bounded audio workers feed one cache writer off the playback and UI threads.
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
enum Job {
    Scan(Arc<Catalog>, String, bool, Option<Vec<String>>),
    Derive(Arc<Catalog>, String),
}
#[derive(Debug)]
enum Update {
    Baseline(String, super::semantic::progress::Tree),
    Rows(String, Vec<Row>),
    Measured(String, Vec<String>),
    Failure(String, String),
    Done(String),
    RhythmQueued(String),
    RhythmDone(String),
    Derived(super::derived_features::Names),
}
type Shard = Arc<BTreeMap<String, (Option<FileStamp>, Arc<Record>)>>;
#[derive(Debug, Clone)]
struct Shards(Vec<Shard>);
impl Default for Shards {
    fn default() -> Self {
        Self(vec![Arc::default(); 128])
    }
}
impl Shards {
    fn index(path: &str) -> usize {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        path.hash(&mut h);
        h.finish() as usize % 128
    }
}
#[derive(Debug)]
pub(super) struct FileCache {
    in_flight: Arc<std::sync::Mutex<std::collections::BTreeSet<(String, String)>>>,
    queued: BTreeMap<String, usize>,
    baseline: BTreeMap<String, super::semantic::progress::Tree>,
    hydrated: std::collections::BTreeSet<String>,
    analysis_reader: Option<Connection>,
    pub(super) jobs_pending: usize,
    pub(super) measured: super::derived_tags::ChangedFiles,
    pub(super) names: super::derived_features::Names,
    dirty: std::collections::BTreeSet<String>,
    rhythm_pending: BTreeMap<String, usize>,
    running: Arc<std::sync::Mutex<Option<(String, String)>>>,
    active_folder: Option<(String, String)>,
    jobs: Option<mpsc::Sender<Job>>,
    pub(super) playback: std::sync::Arc<std::sync::atomic::AtomicBool>,
    // During startup hydrate cached rows even when new measurements are disabled.
    suspended: Arc<std::sync::atomic::AtomicBool>,
    held: Arc<std::sync::atomic::AtomicBool>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
    updates: mpsc::Receiver<Update>,
    rows: BTreeMap<String, Shards>,
    errors: BTreeMap<String, String>,
}
impl Drop for FileCache {
    fn drop(&mut self) {
        self.shutdown();
    }
}
/// Rename the original cache tables in place. SQLite also updates their triggers.
/// A database may predate either cache. Preserve the facts built by revision one.
fn migrate_cache_names(db: &Connection) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    let exists = |table: &str| {
        tx.prepare_cached("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?")?
            .exists([table])
    };
    if exists("library_filter_v1")? && !exists("library_filter")? {
        tx.execute_batch(
            "ALTER TABLE library_filter_v1 RENAME TO library_filter;
            ALTER TABLE library_filter ADD COLUMN revision INTEGER NOT NULL DEFAULT 1;",
        )?;
    }
    if exists("derived_features_v1")? && !exists("derived_features")? {
        tx.execute_batch("ALTER TABLE derived_features_v1 RENAME TO derived_features;")?;
    }
    tx.commit()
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
            in_flight: Default::default(),
            queued: Default::default(),
            baseline: Default::default(),
            hydrated: Default::default(),
            analysis_reader: None,
            active_folder: None,
            jobs_pending: 0,
            measured: Default::default(),
            names: Default::default(),
            dirty: Default::default(),
            rhythm_pending: Default::default(),
            running: Default::default(),
            jobs: None,
            playback: Default::default(),
            suspended: Default::default(),
            held: Default::default(),
            stop: Default::default(),
            worker: None,
            updates: mpsc::channel().1,
            rows: Default::default(),
            errors: Default::default(),
        }
    }
    pub fn new(prefs: &Path, analysis: bool) -> Result<Self> {
        Self::with_workers(prefs, analysis, if analysis { file_workers(8) } else { 1 })
    }
    fn with_workers(prefs: &Path, analysis: bool, workers: usize) -> Result<Self> {
        let path = prefs.join(if analysis {
            "audio-file-analysis.sqlite"
        } else {
            "audio-file-metadata.sqlite"
        });
        let conn = Connection::open(&path).map_err(|e| e.to_string())?;
        conn.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE IF NOT EXISTS records(library TEXT NOT NULL,path TEXT NOT NULL,stamp TEXT NOT NULL,version INTEGER NOT NULL,data TEXT NOT NULL,PRIMARY KEY(library,path));").map_err(|e|e.to_string())?;
        if analysis {
            conn.execute_batch("CREATE TABLE IF NOT EXISTS file_note_lookup(library TEXT,path TEXT,stamp TEXT,version INTEGER,midi INTEGER,PRIMARY KEY(library,path)); CREATE TRIGGER IF NOT EXISTS replace_file_note BEFORE INSERT ON records BEGIN DELETE FROM file_note_lookup WHERE library=NEW.library AND path=NEW.path; END; CREATE TRIGGER IF NOT EXISTS retire_file_note AFTER DELETE ON records BEGIN DELETE FROM file_note_lookup WHERE library=OLD.library AND path=OLD.path; END;").map_err(|e|e.to_string())?;
            migrate_cache_names(&conn).map_err(|e| e.to_string())?;
            super::rhythm::init(&conn, true).map_err(|e| e.to_string())?;
            super::library_filters::init(&conn).map_err(|e| e.to_string())?;
            super::key_estimate::init(&conn).map_err(|e| e.to_string())?;
            super::matching::index::init(&conn).map_err(|e| e.to_string())?;
            super::derived_features::init(&conn).map_err(|e| e.to_string())?;
        }
        let prefs = prefs.to_owned();
        let (jobs, rx) = mpsc::channel::<Job>();
        let (tx, updates) = mpsc::channel();
        let running = Arc::new(std::sync::Mutex::new(None));
        let current = running.clone();
        let in_flight = Arc::new(std::sync::Mutex::new(std::collections::BTreeSet::new()));
        let active_files = in_flight.clone();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let held = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let suspended = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let suspend = suspended.clone();
        let hold = held.clone();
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
                let mut restored=std::collections::BTreeSet::new();
                let mut scopes=Arc::new(std::sync::RwLock::new(super::index_control::Holds::default()));
                loop {
                    let job = if backlog.is_empty() {
                        rx.recv().ok()
                    } else {
                        rx.try_recv().ok()
                    };
                    if !super::index_control::wait(&suspend, &stopping) {
                        break;
                    }
                    if let Some(Job::Derive(c, key)) = job {
                        let names = match super::derived_features::warm(
                            &prefs, &c, &key, &stopping, &busy, &hold, &suspend,
                        ) {
                            Ok(n) => n,
                            Err(e) => {
                                if !stopping.load(std::sync::atomic::Ordering::Relaxed) {
                                    eprintln!("Derived features for {key}: {e}");
                                }
                                Default::default()
                            }
                        };
                        if tx.send(Update::Derived(names)).is_err() {
                            break;
                        }
                        continue;
                    }
                    let Some(Job::Scan(catalog, key, retry, only)) = job else {
                        if stopping.load(std::sync::atomic::Ordering::Relaxed) {
                            break;
                        }
                        pace(&busy, &stopping);
                        let Some((lib, path, rel, sig)) = backlog.pop_front() else {
                            break;
                        };
                        if scopes.read().unwrap().held(&lib,super::index_control::Group::Analysis) || hold.load(std::sync::atomic::Ordering::Acquire) {
                            let _ = tx.send(Update::RhythmDone(lib));
                            continue;
                        }
                        active_files.lock().unwrap().insert((lib.clone(),rel.clone()));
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
                        active_files.lock().unwrap().remove(&(lib.clone(),rel));
                        *current.lock().unwrap() = None;
                        let _ = tx.send(Update::RhythmDone(lib));
                        continue;
                    };
                    if stopping.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    // Restore counts for every known library before loading detailed records for the first.
                    for lib in &catalog.libraries {
                        if lib.file_stamps.is_none() || !restored.insert(lib.id.clone()) { continue; }
                        let key=&lib.id;
                        let version=if analysis {super::file_analysis::VERSION}else{READER_VERSION};
                        let saved=(||->rusqlite::Result<_>{
                            let mut tree=super::semantic::progress::Tree::new();
                            let mut stmt=conn.prepare("SELECT path,stamp,json_extract(data,'$.error') IS NOT NULL FROM records WHERE library=? AND version=?")?;
                            for r in stmt.query_map(params![key,version],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,bool>(2)?)))? {
                                if stopping.load(std::sync::atomic::Ordering::Relaxed){break;}
                                let(path,stamp,failed)=r?;
                                if lib.file_stamps.as_ref().and_then(|m|m.get(&path)).and_then(|s|serde_json::to_string(s).ok()).as_ref()==Some(&stamp) && catalog.owns(lib,&path){
                                    super::semantic::progress::ancestors(&mut tree,&path,|f|if failed{f.failed+=1}else{f.ready+=1});
                                }
                            }
                            // Count eligible files on the worker, never in the sidebar.
                            tree.entry(String::new()).or_default().total =
                                lib.files.iter().filter(|path| catalog.owns(lib,path)).count();
                            Ok(tree)
                        })();
                        if let Ok(tree)=saved {let _=tx.send(Update::Baseline(key.clone(),tree));}
                    }
                    scopes=catalog.holds.clone();
                    let mut measured = Vec::new();
                    if let Err(e) = process(
                        &conn,
                        &catalog,
                        &key,
                        retry,
                        only.as_deref(),
                        &tx,
                        analysis,
                        &current,
                        &active_files,
                        &stopping,
                        &busy,
                        &hold,
                        &suspend,
                        &mut backlog,
                        &mut measured,
                        workers,
                    ) && tx.send(Update::Failure(key.clone(), e)).is_err()
                    {
                        break;
                    }
                    *current.lock().unwrap() = None;
                    if !measured.is_empty() {
                        let _ = tx.send(Update::Measured(key.clone(), measured));
                    }
                    if tx.send(Update::Done(key)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            in_flight,
            queued: Default::default(),
            baseline: Default::default(),
            hydrated: Default::default(),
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
            measured: Default::default(),
            names: Default::default(),
            dirty: Default::default(),
            rhythm_pending: Default::default(),
            running,
            jobs: Some(jobs),
            playback,
            held,
            suspended,
            stop,
            worker: Some(worker),
            updates,
            rows: Default::default(),
            errors: Default::default(),
        })
    }
    pub(super) fn set_mode(&self, mode: super::index_control::Mode) {
        self.held.store(
            mode != super::index_control::Mode::Enabled,
            std::sync::atomic::Ordering::Release,
        );
    }
    #[cfg(test)]
    pub(super) fn suspend(&self, mode: super::index_control::Mode) -> bool {
        use super::index_control::Mode;
        use std::sync::atomic::Ordering;
        // A held worker hydrates existing records but skips misses (startup or stop).
        // A parked worker keeps its cursor and must never skip or reschedule misses.
        let was_held = self.held.load(Ordering::Acquire);
        if mode != Mode::Paused {
            self.held.store(mode == Mode::Stopped, Ordering::Release);
        }
        self.suspended.store(
            mode == super::index_control::Mode::Paused,
            std::sync::atomic::Ordering::Release,
        );
        was_held && mode == Mode::Enabled
    }
    pub(super) fn polling(&self) -> bool {
        self.jobs_pending > 0
            && (!self.suspended.load(std::sync::atomic::Ordering::Acquire)
                || self.active_folder.is_some())
    }
    pub fn schedule(&mut self, c: Arc<Catalog>, key: String, retry: bool) {
        self.enqueue(c, key, retry, None)
    }
    pub(super) fn retry_failed(&mut self, c: Arc<Catalog>, key: &str) -> Result<usize> {
        let l = c.get(key)?;
        let paths: Vec<_> = l
            .files
            .iter()
            .filter(|p| c.owns(l, p) && self.status(l, p) == "failed")
            .cloned()
            .collect();
        let n = paths.len();
        if n > 0 {
            self.enqueue(c, key.into(), true, Some(paths));
            if let Some(e) = self.errors.get(key) {
                return Err(e.clone());
            }
        }
        Ok(n)
    }
    fn enqueue(&mut self, c: Arc<Catalog>, key: String, retry: bool, only: Option<Vec<String>>) {
        self.errors.remove(&key);
        if self.analysis_reader.is_some() {
            self.dirty.insert(key.clone());
            self.names.remove(&key);
        }
        if self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(Job::Scan(c, key.clone(), retry, only)).is_ok())
        {
            *self.queued.entry(key).or_default() += 1;
            self.jobs_pending += 1
        } else {
            self.errors.insert(key, "Library worker unavailable".into());
        }
    }
    pub(super) fn derive_pending(&mut self, c: &Arc<Catalog>) {
        if self.jobs_pending != 0 {
            return;
        }
        for key in std::mem::take(&mut self.dirty) {
            if c.get(&key).is_ok()
                && self
                    .jobs
                    .as_ref()
                    .is_some_and(|j| j.send(Job::Derive(c.clone(), key)).is_ok())
            {
                self.jobs_pending += 1;
            }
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
                Update::Baseline(k, tree) => {
                    self.baseline.insert(k, tree);
                }
                Update::Measured(k, paths) => self.measured.entry(k).or_default().extend(paths),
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
                                Arc::make_mut(&mut map.0[Shards::index(&p)])
                                    .insert(p, (s, Arc::new(r)));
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
                Update::Derived(names) => {
                    self.jobs_pending -= 1;
                    for (key, map) in names {
                        if c.get(&key).is_ok() && !self.dirty.contains(&key) {
                            self.names.insert(key, map);
                        }
                    }
                }
                Update::Done(k) => {
                    if let Some(n) = self.queued.get_mut(&k) {
                        *n = n.saturating_sub(1);
                    }
                    self.hydrated.insert(k.clone());
                    self.baseline.remove(&k);
                    self.jobs_pending -= 1;
                    if let Some(map) = self.rows.get_mut(&k)
                        && let Ok(l) = c.get(&k)
                    {
                        for shard in &mut map.0 {
                            Arc::make_mut(shard)
                                .retain(|p, _| l.files.binary_search(p).is_ok() && c.owns(l, p));
                        }
                    }
                }
            }
        }
        changed
    }
    /// Immutable row shards shared with the browser worker. No worker handles or database connection.
    pub(super) fn search_snapshot(&self) -> Self {
        let mut reader = Self::idle();
        reader.rows = self.rows.clone();
        reader.errors = self.errors.clone();
        reader.running = self.running.clone();
        reader.held = self.held.clone();
        reader.suspended = self.suspended.clone();
        reader.active_folder = self.active_folder.clone();
        reader
    }
    pub fn get(&self, l: &Library, p: &str) -> Option<&Record> {
        let (stamp, r) = self.rows.get(&l.id)?.0[Shards::index(p)].get(p)?;
        (l.file_stamps.as_ref()?.get(p).copied() == *stamp).then_some(r)
    }
    pub(super) fn display_counts(
        &self,
        id: &str,
        path: &str,
        ready: usize,
        failed: usize,
        total: usize,
    ) -> Option<(usize, usize)> {
        if self.hydrated.contains(id) {
            Some((ready, failed))
        } else {
            self.baseline.get(id).map(|t| {
                let f = t.get(path);
                let r = ready.max(f.map_or(0, |f| f.ready)).min(total);
                (r, failed.max(f.map_or(0, |f| f.failed)).min(total - r))
            })
        }
    }
    pub(super) fn active_file(&self, key: &str, dir: &str) -> Option<String> {
        self.in_flight
            .lock()
            .unwrap()
            .iter()
            .find(|(id, path)| id == key && super::library::under(path, dir))
            .map(|(_, p)| p.clone())
    }
    /// Startup also queues cache reads. Only count a scan when it has work
    /// beyond reading saved results, or when it has dispatched measurements.
    pub(super) fn pausable_for(&self, id: &str) -> bool {
        self.rhythm_pending.get(id).is_some_and(|n| *n > 0)
            || self.in_flight.lock().unwrap().iter().any(|(key, _)| key == id)
            || (self.queued_for(id)
                && self.baseline.get(id).and_then(|tree| tree.get(""))
                    .is_some_and(|f| f.ready + f.failed < f.total))
    }
    pub(super) fn queued_for(&self, id: &str) -> bool {
        self.queued.get(id).copied().unwrap_or_default() > 0
    }
    pub fn working_under(&self, key: &str, dir: &str) -> bool {
        !self.held.load(std::sync::atomic::Ordering::Acquire)
            && !self.suspended.load(std::sync::atomic::Ordering::Acquire)
            && self.active_folder.as_ref().is_some_and(|(k, p)| {
                k == key && (dir.is_empty() || p == dir || super::library::under(p, dir))
            })
    }
    pub fn worker_error(&self, key: &str) -> Option<&str> {
        self.errors.get(key).map(String::as_str)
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
enum Outcome {
    Cached(Record),
    Measured(Result<(Record, Option<super::rhythm::Profile>)>),
}
type Completed = (String, Option<FileStamp>, String, Outcome);

pub(super) fn file_workers(cap: usize) -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).clamp(1, cap))
}

pub(super) fn concurrency(workers: usize, playing: bool, stamp: Option<FileStamp>) -> usize {
    // Decode uses whole-file buffers. Avoid multiplying memory for large sources.
    if stamp.is_none_or(|s| s.bytes > 16 * 1024 * 1024) {
        1
    } else if playing {
        workers.min(2)
    } else {
        workers
    }
}

fn measure(path: &Path, stamp: Option<FileStamp>, analysis: bool) -> Outcome {
    if stamp.is_none()
        || path.canonicalize().ok().as_deref() != Some(path)
        || FileStamp::read(path) != stamp
    {
        return Outcome::Measured(Err(
            "File changed or is unavailable. Refresh the library.".into()
        ));
    }
    Outcome::Measured(if analysis {
        super::file_analysis::measure_profile(path).map(|(data, profile)| {
            (
                Record {
                    analysis: Some(data),
                    stale_version: None,
                    nearest_midi_note: None,
                    filter_facts: Default::default(),
                    audio_file_metadata: None,
                    audio_file_properties: None,
                    error: None,
                },
                Some(profile),
            )
        })
    } else {
        Ok((Record::from_result(read_audio_file_metadata(path)), None))
    })
}

fn process(
    conn: &Connection,
    c: &Catalog,
    key: &str,
    retry: bool,
    only: Option<&[String]>,
    tx: &mpsc::Sender<Update>,
    analysis: bool,
    running: &std::sync::Mutex<Option<(String, String)>>,
    active_files: &std::sync::Mutex<std::collections::BTreeSet<(String, String)>>,
    stopping: &std::sync::atomic::AtomicBool,
    busy: &std::sync::atomic::AtomicBool,
    held: &std::sync::atomic::AtomicBool,
    suspended: &std::sync::atomic::AtomicBool,
    backlog: &mut std::collections::VecDeque<(String, PathBuf, String, String)>,
    measured: &mut Vec<String>,
    workers: usize,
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
    let local_hold = || {
        c.held(
            key,
            if analysis {
                super::index_control::Group::Analysis
            } else {
                super::index_control::Group::Catalog
            },
        )
    };
    let mut rows = vec![];
    let mut last = std::time::Instant::now();
    let mut publish = |rows: &mut Vec<Row>,
                       p: &str,
                       stamp: Option<FileStamp>,
                       sig: String,
                       outcome: Outcome|
     -> Result<()> {
        let (mut record, fresh) = match outcome {
            Outcome::Cached(r) => (r, None),
            Outcome::Measured(result) => {
                if !l.root.is_dir() {
                    return Ok(());
                }
                // The source can change while another file is being written.
                let result = if FileStamp::read(&l.root.join(p)) != stamp {
                    Err("File changed during library read. Refresh the library.".into())
                } else {
                    result
                };
                let (r, profile) = result.unwrap_or_else(|e| (Record::from_result(Err(e)), None));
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
                if analysis {
                    measured.push(p.to_owned());
                }
                (r, profile)
            }
        };
        // Keep progress in memory. Slice vectors stay in SQLite until explicitly requested.
        if analysis && let Some(data) = record.analysis.take() {
            super::matching::index::store(conn, key, p, &sig, version, &data).map_err(err)?;
        }
        if analysis {
            if !local_hold() && record.error.is_none() && l.root.is_dir() {
                if let Some(profile) = fresh {
                    super::rhythm::store(conn, key, p.as_bytes(), &sig, &profile).map_err(err)?
                } else if !held.load(std::sync::atomic::Ordering::Acquire)
                    && (!super::rhythm::present(conn, key, p.as_bytes(), &sig)?
                        || !super::matching::rhythm::indexed(conn, key, p.as_bytes(), &sig)?)
                {
                    backlog.push_back((key.to_owned(), l.root.join(p), p.to_owned(), sig.clone()));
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
            if !local_hold() && !held.load(std::sync::atomic::Ordering::Acquire) {
                super::key_estimate::ensure(conn, key, p, &sig, &l.root.join(p)).map_err(err)?;
            }
            record.filter_facts =
                super::library_filters::load(conn, key, p, &sig, version).map_err(err)?;
        }
        rows.push((p.to_owned(), stamp, record));
        if rows.len() >= 64 || last.elapsed() > Duration::from_millis(150) {
            tx.send(Update::Rows(key.into(), std::mem::take(rows)))
                .map_err(|e| e.to_string())?;
            last = std::time::Instant::now();
        }
        Ok(())
    };
    std::thread::scope(|scope| -> Result<()> {
        // Only cache misses enter the queue. Limit submitted work as well as threads
        // so playback changes take effect as soon as outstanding files finish.
        let (done, results) = mpsc::channel();
        let mut senders = Vec::new();
        let mut idle = Vec::new();
        let mut active = 0;
        let receive = |idle: &mut Vec<usize>| -> Result<Completed> {
            let (index, result) = results.recv().map_err(|e| e.to_string())?;
            idle.push(index);
            Ok(result)
        };
        for p in only.unwrap_or(&l.files).iter().filter(|p| c.owns(l, p)) {
            // Publish files already in flight before parking. Otherwise Stop after
            // Pause can appear to advance the counter when the queue drains.
            if suspended.load(std::sync::atomic::Ordering::Acquire) {
                while active > 0 {
                    let (name, stamp, sig, outcome) = receive(&mut idle)?;
                    active -= 1;
                    if stopping.load(std::sync::atomic::Ordering::Relaxed) {
                        return Ok(());
                    }
                    publish(&mut rows, &name, stamp, sig, outcome)?;
                }
                if !rows.is_empty() {
                    tx.send(Update::Rows(key.into(), std::mem::take(&mut rows)))
                        .map_err(|e| e.to_string())?;
                }
                *running.lock().unwrap() = None;
            }
            if !super::index_control::wait(suspended, stopping) {
                return Ok(());
            }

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
            let cached = saved.and_then(|(v, s)| {
                serde_json::from_str::<Record>(&s).ok().map(|mut r| {
                    r.stale_version = (v != version).then_some(v);
                    r
                })
            });
            if only.is_some()
                && !cached
                    .as_ref()
                    .is_some_and(|r| r.error.is_some() && r.stale_version.is_none())
            {
                continue;
            }
            let cached = cached.filter(|r| !retry || r.error.is_none());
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
            if let Some(r) = cached.filter(|r| r.stale_version.is_none()) {
                publish(&mut rows, p, stamp, sig, Outcome::Cached(r))?;
                continue;
            }
            if !l.root.is_dir() {
                continue;
            }
            if held.load(std::sync::atomic::Ordering::Acquire) {
                continue;
            }
            if local_hold() {
                continue;
            }
            *running.lock().unwrap() = Some((key.into(), p.clone()));
            let limit = concurrency(
                workers,
                busy.load(std::sync::atomic::Ordering::Relaxed),
                stamp,
            );
            while active >= limit {
                let (name, old_stamp, old_sig, outcome) = receive(&mut idle)?;
                active -= 1;
                if stopping.load(std::sync::atomic::Ordering::Relaxed) {
                    return Ok(());
                }
                publish(&mut rows, &name, old_stamp, old_sig, outcome)?;
            }
            if held.load(std::sync::atomic::Ordering::Acquire) {
                continue;
            }
            let path = l.root.join(p);
            if limit == 1 {
                pace(busy, stopping);
                let pair = (key.to_owned(), p.clone());
                active_files.lock().unwrap().insert(pair.clone());
                let result = measure(&path, stamp, analysis);
                active_files.lock().unwrap().remove(&pair);
                publish(&mut rows, p, stamp, sig, result)?;
                continue;
            }
            let index = if let Some(i) = idle.pop() {
                i
            } else {
                let i = senders.len();
                let (sender, work) =
                    mpsc::channel::<(String, PathBuf, Option<FileStamp>, String)>();
                let reply = done.clone();
                std::thread::Builder::new()
                    .name(format!("library-audio-{i}"))
                    .spawn_scoped(scope, move || {
                        lower_priority();
                        while let Ok((name, path, stamp, sig)) = work.recv() {
                            // Always answer a submitted request, even during shutdown.
                            if stopping.load(std::sync::atomic::Ordering::Relaxed) {
                                let _ = reply.send((
                                    i,
                                    (name, stamp, sig, Outcome::Measured(Err("Stopped".into()))),
                                ));
                                break;
                            }
                            pace(busy, stopping);
                            let pair = (key.to_owned(), name.clone());
                            active_files.lock().unwrap().insert(pair.clone());
                            let outcome = std::panic::catch_unwind(|| measure(&path, stamp, true))
                                .unwrap_or_else(|_| {
                                    Outcome::Measured(Err("Audio analysis panicked".into()))
                                });
                            active_files.lock().unwrap().remove(&pair);
                            if reply.send((i, (name, stamp, sig, outcome))).is_err() {
                                break;
                            }
                        }
                    })
                    .map_err(|e| e.to_string())?;
                senders.push(sender);
                i
            };
            senders[index]
                .send((p.clone(), path, stamp, sig))
                .map_err(|e| e.to_string())?;
            active += 1;
        }
        drop(senders);
        drop(done);
        for _ in 0..active {
            let (p, stamp, sig, outcome) = receive(&mut idle)?;
            if stopping.load(std::sync::atomic::Ordering::Relaxed) {
                return Ok(());
            }
            publish(&mut rows, &p, stamp, sig, outcome)?;
        }
        Ok(())
    })?;
    if !rows.is_empty() {
        tx.send(Update::Rows(key.into(), rows))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

impl super::Workspace {
    pub(crate) fn set_analysis_playback(&self, playing: bool) {
        for signal in [
            &self.analysis.playback,
            &self.metadata.playback,
            &self.semantic.playback,
        ] {
            signal.store(playing, std::sync::atomic::Ordering::Relaxed)
        }
    }
}
pub(super) fn pace(playing: &std::sync::atomic::AtomicBool, stop: &std::sync::atomic::AtomicBool) {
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

#[cfg(test)]
mod worker_tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn stable_cache_names_keep_old_rows_and_retirement_triggers() -> rusqlite::Result<()> {
        let db = Connection::open_in_memory()?;
        migrate_cache_names(&db)?;
        db.execute_batch("CREATE TABLE records(library TEXT,path TEXT);
            INSERT INTO records VALUES('kit','loop');
            CREATE TABLE library_filter_v1(library TEXT,path TEXT,stamp TEXT,version INTEGER,facts TEXT,PRIMARY KEY(library,path));
            INSERT INTO library_filter_v1 VALUES('kit','loop','s',4,'{}');
            CREATE TRIGGER filter_retire AFTER DELETE ON records BEGIN
              DELETE FROM library_filter_v1 WHERE library=OLD.library AND path=OLD.path; END;")?;
        migrate_cache_names(&db)?;
        db.execute_batch(
            "CREATE TABLE derived_features_v1(data TEXT);
            INSERT INTO derived_features_v1 VALUES('retained');",
        )?;
        migrate_cache_names(&db)?;
        migrate_cache_names(&db)?;
        assert_eq!(
            db.query_row("SELECT version,revision FROM library_filter", [], |r| Ok((
                r.get::<_, i32>(0)?,
                r.get::<_, i32>(1)?
            )))?,
            (4, 1)
        );
        assert_eq!(
            db.query_row("SELECT data FROM derived_features", [], |r| r
                .get::<_, String>(0))?,
            "retained"
        );
        db.execute("DELETE FROM records", [])?;
        assert!(!db.prepare("SELECT 1 FROM library_filter")?.exists([])?);
        Ok(())
    }

    fn scan(
        dir: &Path,
        workers: usize,
        playing: bool,
    ) -> (Duration, Vec<(String, String, Vec<u8>)>) {
        let mut files: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        let stamps = files
            .iter()
            .map(|name| (name.clone(), FileStamp::read(&dir.join(name)).unwrap()))
            .collect();
        let mut catalog = Catalog::default();
        catalog.libraries.push(Library {
            id: "bench".into(),
            name: "Bench".into(),
            root: dir.into(),
            files,
            file_stamps: Some(stamps),
            folders: vec![],
            midi_folders: vec![],
        });
        let catalog = Arc::new(catalog);
        let prefs = tempfile::tempdir().unwrap();
        let mut cache = FileCache::with_workers(prefs.path(), true, workers).unwrap();
        cache
            .playback
            .store(playing, std::sync::atomic::Ordering::Relaxed);
        let start = Instant::now();
        cache.schedule(catalog.clone(), "bench".into(), false);
        while cache.jobs_pending > 0 {
            assert!(start.elapsed() < Duration::from_secs(120));
            cache.poll(&catalog, Instant::now() + Duration::from_millis(2));
            std::thread::sleep(Duration::from_millis(1));
        }
        let elapsed = start.elapsed();
        let lib = &catalog.libraries[0];
        assert_eq!(cache.progress(&catalog, lib)["ready"], lib.files.len());
        let conn = cache.analysis_reader.as_ref().unwrap();
        let data=conn.prepare("SELECT r.path,r.data,p.frames FROM records r JOIN rhythm_profiles p ON r.library=p.library AND r.path=CAST(p.path AS TEXT) AND r.stamp=p.stamp ORDER BY r.path").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        assert_eq!(data.len(), lib.files.len());
        (elapsed, data)
    }

    #[test]
    fn parallel_analysis_matches_serial_and_limits_playback() {
        let stamp = Some(FileStamp {
            bytes: 4096,
            modified_ns: 1,
        });
        assert_eq!(concurrency(8, true, stamp), 2);
        assert_eq!(concurrency(8, false, stamp), 8);
        assert_eq!(concurrency(1, true, stamp), 1);
        assert_eq!(
            concurrency(
                8,
                false,
                Some(FileStamp {
                    bytes: 32 << 20,
                    modified_ns: 1
                })
            ),
            1
        );
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for i in 1..=12u32 {
            let size = 4096 * i;
            let mut wav = b"RIFF".to_vec();
            wav.extend((36 + size).to_le_bytes());
            wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
            wav.extend(44100u32.to_le_bytes());
            wav.extend(88200u32.to_le_bytes());
            wav.extend(b"\x02\0\x10\0data");
            wav.extend(size.to_le_bytes());
            for j in 0..size / 2 {
                wav.extend(((j * i * 37) as i16).to_le_bytes());
            }
            fs::write(root.join(format!("{i}.wav")), wav).unwrap();
        }
        let expected = scan(&root, 1, false).1;
        assert!(scan(&root, 8, false).1 == expected);
        assert!(scan(&root, 8, true).1 == expected);
    }

    #[test]
    #[ignore = "Set FFRAMES_RHYTHM_BENCH to a newline-separated fixture list"]
    fn library_worker_benchmark() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let files = fs::read_to_string(std::env::var("FFRAMES_RHYTHM_BENCH").unwrap()).unwrap();
        for (i, path) in files.lines().enumerate() {
            let ext = Path::new(path).extension().unwrap().to_str().unwrap();
            fs::copy(path, root.join(format!("{i:04}.{ext}"))).unwrap();
        }
        let mut reference = None;
        for round in 0..3 {
            for i in 0..3 {
                let (workers, playing) = [(1, false), (4, false), (4, true)][(round + i) % 3];
                let (elapsed, data) = scan(&root, workers, playing);
                println!(
                    "{} files, {workers} workers, playing={playing}, {elapsed:?}",
                    data.len()
                );
                assert!(&data == reference.get_or_insert_with(|| data.clone()));
            }
        }
    }
}
