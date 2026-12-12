//! Machine-local semantic model and library jobs. All file and model work runs off the UI thread.
mod indexing;
pub(crate) mod progress;
use super::{
    FileStamp, file_analysis,
    library::{Catalog, Source},
};
use fframes_embeddings::{
    Encoder, Result, SAMPLE_RATE, pack,
    storage::{Row, Store},
};
use progress::{Progress, Tree, ancestors};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub enabled: bool,
    pub strength: Option<u8>,
    pub description: String,
    pub required_tags: String,
    pub same_type: bool,
    pub same_subtype: bool,
}
impl Settings {
    pub fn amount(&self) -> u8 {
        if self.enabled {
            self.strength.unwrap_or(50)
        } else {
            0
        }
    }
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.same_type && self.same_subtype {
            return Err("Choose either Same type or Same subtype".into());
        }
        if self.required_tags.len() > 4096
            || !self
                .required_tags
                .split_whitespace()
                .all(|v| super::derived_tags::token(&v.to_lowercase()))
        {
            return Err("Use auto:, acoustic: or trained: filters".into());
        }
        if self.strength.unwrap_or(50) > 100 || self.description.len() > 4096 {
            return Err(
                "Semantic strength must be 0–100 and description at most 4096 bytes".into(),
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Install,
    Remove,
    Index {
        library: String,
        files: bool,
        hits: bool,
    },
    Retry,
    #[serde(skip)]
    RetryLibrary {
        library: String,
    },
    Clear {
        library: String,
    },
    Cancel,
    #[serde(skip)]
    Remaining,
    Refresh,
}

#[derive(Debug, Default)]
pub struct Jobs {
    pub(crate) playback: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
    state: Arc<Mutex<Value>>,
    catalog: Weak<Catalog>,
    refresh_pending: bool,
    measured_libraries: std::collections::BTreeSet<String>,
    paused: bool,
    mode: super::index_control::Mode,
    hold: Arc<AtomicBool>,
    pub(super) changed_files: Arc<Mutex<super::derived_tags::ChangedFiles>>,
    pub(crate) folders: Arc<Mutex<Progress>>,
    pub(super) rescan: Arc<Mutex<Vec<String>>>,
}
impl Drop for Jobs {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
pub(super) static INTERACTIVE: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);
pub(super) struct Interactive;
impl Interactive {
    pub fn begin() -> Self {
        INTERACTIVE.fetch_add(1, Ordering::AcqRel);
        Self
    }
}
impl Drop for Interactive {
    fn drop(&mut self) {
        INTERACTIVE.fetch_sub(1, Ordering::AcqRel);
    }
}

pub fn pcm(path: &Path) -> Result<Vec<f32>> {
    let sound = fframes::media::PreloadedAudioData::decode_raw_file_stereo(
        Some(SAMPLE_RATE as u32),
        &path.to_owned(),
    )
    .map_err(|e| format!("{e:?}"))?;
    let mut samples = sound.samples.into_owned();
    if let Some(right) = sound.right {
        for (l, r) in samples.iter_mut().zip(right.iter()) {
            *l = f32::midpoint(*l, *r);
        }
    }
    Ok(samples)
}

pub fn catalog_stamp(c: &Catalog, s: &Source) -> Option<String> {
    serde_json::to_string(c.get(&s.library).ok()?.file_stamps.as_ref()?.get(&s.path)?).ok()
}
pub fn check_current(c: &Catalog, s: &Source, path: &Path) -> bool {
    c.get(&s.library)
        .ok()
        .and_then(|l| l.file_stamps.as_ref()?.get(&s.path))
        .is_some_and(|x| Some(*x) == FileStamp::read(path))
}
pub(super) fn hit_bounds(
    db: Option<&rusqlite::Connection>,
    src: &Source,
    stamp: &str,
) -> Result<Vec<(usize, usize)>> {
    use rusqlite::OptionalExtension;
    let Some(db) = db else { return Ok(vec![]) };
    let data: Option<String> = db
        .query_row(
            "SELECT data FROM records WHERE library=? AND path=? AND stamp=? AND version=?",
            rusqlite::params![src.library, src.path, stamp, file_analysis::VERSION],
            |r| r.get(0),
        )
        .optional()?;
    let Some(data) = data else { return Ok(vec![]) };
    let data: Value = serde_json::from_str(&data)?;
    Ok(data["analysis"]["slices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            Some((
                (s["start_seconds"].as_f64()? * 48000.).round() as usize,
                (s["end_seconds"].as_f64()? * 48000.).round() as usize,
            ))
        })
        .collect())
}

impl Jobs {
    pub(super) fn set_mode(&mut self, mode: super::index_control::Mode) {
        use super::index_control::Mode;
        if self.mode == Mode::Stopped && mode == Mode::Enabled {
            self.refresh_pending = true;
        }
        self.mode = mode;
        self.paused = mode != Mode::Enabled;
        mode.apply(&self.hold, &self.stop);
    }

    pub(super) fn restore_mode(&mut self, mode: super::index_control::Mode, p: &Path, c: &Catalog) {
        self.set_mode(mode);
        if self.paused {
            let mut state = self.state.lock().unwrap();
            state["libraries"] = coverage(p, c);
            state["storage_bytes"] = json!(
                p.join("audio-file-embeddings.sqlite")
                    .metadata()
                    .map_or(0, |m| m.len())
            );
        }
    }
    pub fn new(prefs: &Path) -> Self {
        let jobs = Self::default();
        *jobs.state.lock().unwrap() = json!({"status":"idle","installed":pack::installed(prefs),"revision":pack::REVISION,"libraries":if prefs.join("audio-file-embeddings.sqlite").exists(){Value::Null}else{json!({})}});
        jobs
    }
    pub(super) fn request_remaining(&mut self) {
        self.refresh_pending = true;
    }
    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }
    pub(super) fn indexing(&self) -> bool {
        self.busy() && self.mode == super::index_control::Mode::Enabled
    }
    pub fn refresh_status(&self, previous: &mut Value) -> bool {
        if self.mode == super::index_control::Mode::Enabled {
            let current = self.state.lock().unwrap();
            if *previous == *current {
                return false;
            }
            previous.clone_from(&current);
            return true;
        }
        let current = self.status();
        if *previous == current {
            return false;
        }
        *previous = current;
        true
    }
    pub fn status(&self) -> Value {
        let mut state = self.state.lock().unwrap().clone();
        if self.mode != super::index_control::Mode::Enabled {
            state["status"] = json!(self.mode);
            if state["error"] == "Cancelled" {
                state["error"] = Value::Null;
            }
        }
        state
    }
    pub fn update(
        &mut self,
        prefs: &Path,
        c: &Arc<Catalog>,
        measured: &super::derived_tags::ChangedFiles,
    ) {
        self.measured_libraries.extend(measured.keys().cloned());
        if self.paused || self.busy.load(Ordering::Acquire) {
            return;
        }
        if !self.measured_libraries.is_empty() {
            let state = self.state.lock().unwrap();
            self.refresh_pending |= std::mem::take(&mut self.measured_libraries)
                .iter()
                .any(|id| state["libraries"][id]["hits"] == true);
        }
        let changed = !Weak::ptr_eq(&self.catalog, &Arc::downgrade(c));
        if changed || self.refresh_pending {
            self.refresh_pending = false;
            if prefs.join("audio-file-embeddings.sqlite").exists() {
                let _ = self.start(prefs.to_owned(), c.clone(), Action::Remaining);
            } else {
                self.catalog = Arc::downgrade(c);
            }
        }
    }
    pub fn start(
        &mut self,
        prefs: PathBuf,
        c: Arc<Catalog>,
        action: Action,
    ) -> std::result::Result<Value, String> {
        if matches!(action, Action::Cancel) {
            self.stop.store(true, Ordering::Relaxed);
            self.paused = true;
            return Ok(self.status());
        }
        if self.mode != super::index_control::Mode::Enabled {
            return Err(
                "Indexing is paused or stopped. Use Resume or Start in Libraries first.".into(),
            );
        }
        if self.busy.swap(true, Ordering::AcqRel) {
            return Err("A semantic job is already running".into());
        }
        self.paused = matches!(action, Action::Remove);
        self.catalog = Arc::downgrade(&c);
        self.stop = Arc::new(AtomicBool::new(false));
        let stop = self.stop.clone();
        let busy = self.busy.clone();
        let state = self.state.clone();
        let rescan = self.rescan.clone();
        let changes = self.changed_files.clone();
        let folders = self.folders.clone();
        let playback = self.playback.clone();
        let hold = self.hold.clone();
        let mut queued = self.status();
        queued["status"] = json!("running");
        queued["error"] = Value::Null;
        *state.lock().unwrap() = queued.clone();
        let result=std::thread::Builder::new().name("library-semantic-index".into()).spawn(move||{
            let check=|| -> Result<()> {
                super::index_control::wait(&hold,&stop);
                while INTERACTIVE.load(Ordering::Acquire)>0 && !stop.load(Ordering::Relaxed){std::thread::sleep(Duration::from_millis(12));}
                if stop.load(Ordering::Relaxed){Err("Cancelled".into())}else{Ok(())}
            };
            super::file_metadata::lower_priority();
            let budget = indexing::Budget {playback: &playback, stop: &stop, check: &check};
            let mut written = Default::default();
            if state.lock().unwrap()["libraries"].as_object().is_none_or(|v|v.is_empty()){let report=coverage(&prefs,&c);state.lock().unwrap()["libraries"]=report;}
            let outcome=run_job(&prefs,&c,&action,&state,&rescan,&folders,&budget,&mut written);
            for (lib,paths) in written { changes.lock().unwrap().entry(lib).or_default().extend(paths); }
            folders.lock().unwrap().finish(stop.load(Ordering::Relaxed)||matches!(action,Action::Remove)||outcome.is_err());
            let report=coverage(&prefs,&c);
            *state.lock().unwrap()=json!({"status":if stop.load(Ordering::Relaxed){"cancelled"}else if outcome.is_err(){"failed"}else{"complete"},"error":outcome.err().map(|e|e.to_string()),"installed":pack::installed(&prefs),"revision":pack::REVISION,"libraries":report,"storage_bytes":prefs.join("audio-file-embeddings.sqlite").metadata().map_or(0,|m|m.len())});
            busy.store(false,Ordering::Release);
        });
        if let Err(e) = result {
            self.busy.store(false, Ordering::Release);
            return Err(e.to_string());
        }
        Ok(queued)
    }
}

fn run_job(
    prefs: &Path,
    c: &Catalog,
    action: &Action,
    state: &Mutex<Value>,
    rescan: &Mutex<Vec<String>>,
    folders: &Mutex<Progress>,
    budget: &indexing::Budget,
    written: &mut super::derived_tags::ChangedFiles,
) -> Result<()> {
    let check = budget.check;
    let mut db = Store::open(prefs)?;
    match action {
        Action::Install => pack::install(prefs, |bytes| {
            check()?;
            let mut s = state.lock().unwrap();
            s["status"] = json!("installing");
            s["bytes"] = json!(bytes);
            s["total"] = json!(pack::TOTAL_BYTES);
            Ok(())
        })?,
        Action::Remove => return pack::remove(prefs),
        Action::Index {
            library,
            files,
            hits,
        } => {
            c.get(library)?;
            db.configure(library, *files, *hits)?;
        }
        Action::Retry => db.retry_errors()?,
        Action::Clear { library } => {
            c.get(library)?;
            written
                .entry(library.clone())
                .or_default()
                .extend(db.paths(library)?);
            db.retire(library, None)?;
            db.forget(library)?;
            folders.lock().unwrap().libraries.remove(library);
            return db.compact();
        }
        _ => {}
    }
    let bounds_db = rusqlite::Connection::open_with_flags(
        prefs.join("audio-file-analysis.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok();
    let retry = match action {
        Action::RetryLibrary { library } => Some(library),
        _ => None,
    };
    let mut pending = std::collections::BTreeMap::<String, Vec<_>>::new();
    let mut snapshot = std::collections::BTreeMap::new();
    let libraries = db.libraries()?;
    for (library, files, hits) in libraries.iter().cloned() {
        let Ok(l) = c.get(&library) else {
            continue;
        };
        let mut tree = Tree::new();
        if !(files || hits) {
            tree.entry(String::new()).or_default().cached_only = true;
            for (path, stamp) in db.cached_paths(&library)? {
                check()?;
                let src = Source {
                    library: library.clone(),
                    path: path.clone(),
                };
                if l.files.binary_search(&path).is_ok()
                    && c.owns(l, &path)
                    && catalog_stamp(c, &src).as_ref() == Some(&stamp)
                {
                    ancestors(&mut tree, &path, |f| {
                        f.ready += 1;
                        f.cached_only = true;
                    });
                }
            }
            snapshot.insert(library, tree);
            continue;
        }
        for path in &l.files {
            check()?;
            if !c.owns(l, path) {
                continue;
            }
            let src = Source {
                library: library.clone(),
                path: path.clone(),
            };
            let stamp = catalog_stamp(c, &src);
            let bounds = if let Some(st) = &stamp
                && hits
            {
                hit_bounds(bounds_db.as_ref(), &src, st)?
            } else {
                vec![]
            };
            let signature = serde_json::to_string(&(files, hits, &bounds))?;
            let cached = match &stamp {
                Some(st) => db.cached_failure(&library, path, st, &signature)?,
                None => None,
            };
            let retry_failed = retry == Some(&library) && cached == Some(true);
            let waiting = hits && bounds.is_empty();
            ancestors(&mut tree, path, |f| {
                f.total += 1;
                f.failed += usize::from(cached == Some(true) && !retry_failed);
                f.ready += usize::from(cached == Some(false) && !waiting);
                f.awaiting_hits += usize::from(waiting && (cached != Some(true) || retry_failed));
            });
            if (retry_failed || (retry.is_none() && cached.is_none()))
                && let Some(stamp) = stamp
            {
                pending
                    .entry(library.clone())
                    .or_default()
                    .push((src, stamp, waiting));
            }
        }
        snapshot.insert(library, tree);
    }
    {
        let mut f = folders.lock().unwrap();
        f.libraries = snapshot;
        f.generation += 1;
    }
    for (library, files, hits) in libraries {
        if retry.is_some_and(|target| target != &library) {
            continue;
        }
        if let Action::Index {
            library: target, ..
        } = action
            && target != &library
        {
            continue;
        }
        let Ok(l) = c.get(&library) else {
            // Library removal is reconciled against the published catalog. A
            // worker can hold an older snapshot while registration is in flight.
            if Catalog::load(prefs)?.get(&library).is_err() {
                db.retire(&library, None)?;
                db.forget(&library)?;
            }
            continue;
        };
        for path in db.paths(&library)? {
            check()?;
            if l.files.binary_search(&path).is_err() || !c.owns(l, &path) {
                db.retire(&library, Some(&path))?;
                written.entry(library.clone()).or_default().insert(path);
            }
        }
        if c.held(&library, super::index_control::Group::Semantic)
            || !(files || hits)
            || !pack::installed(prefs)
        {
            continue;
        }
        if matches!(action, Action::Refresh)
            && let Ok((_, _, _, stamps)) =
                super::library::scan_checked(&l.root, || check().map_err(|e| e.to_string()))
            && l.file_stamps.as_ref() != Some(&stamps)
        {
            rescan.lock().unwrap().push(library);
            continue;
        }
        let paths = pending.remove(&library).unwrap_or_default();
        if !paths.is_empty() {
            indexing::Batch {
                prefs,
                catalog: c,
                budget,
                folders,
                state,
                bounds_db: bounds_db.as_ref(),
                files,
                hits,
            }
            .process(
                &mut db,
                &library,
                paths,
                written.entry(library.clone()).or_default(),
            )?;
        }
    }
    Ok(())
}

fn ranks(input: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut sorted = input.enumerate().collect::<Vec<_>>();
    sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
    let n = sorted.len();
    let mut result = vec![0.; n];
    let mut first = 0;
    while first < n {
        let last = first + sorted[first..].partition_point(|x| x.1 == sorted[first].1);
        let rank = if n < 2 {
            1.
        } else {
            (first as f64).midpoint((last - 1) as f64) / (n - 1) as f64
        };
        for (ix, _) in &sorted[first..last] {
            result[*ix] = rank;
        }
        first = last;
    }
    result
}

/// Blend equally ranked values identically. Endpoints retain the native score order.
pub fn blend(scores: &[(f64, f64)], amount: u8) -> Vec<f64> {
    if amount == 100 {
        return scores.iter().map(|s| (1. + s.1) * 0.5).collect();
    }
    if amount == 0 {
        return scores.iter().map(|s| s.0).collect();
    }
    let a = ranks(scores.iter().map(|s| s.0));
    let b = ranks(scores.iter().map(|s| s.1));
    let t = f64::from(amount) * 0.01;
    a.iter().zip(b).map(|(a, b)| a * (1. - t) + b * t).collect()
}

use super::roll_cache::{Measurement, Snapshot};
/// One read transaction per Roll. Only immutable vectors survive between Rolls.
pub(super) struct RollCandidates {
    db: Store,
    cache: Arc<Snapshot>,
}
impl RollCandidates {
    pub(super) fn open(prefs: &Path, cache: Arc<Snapshot>) -> Result<Self> {
        Ok(Self {
            db: Store::reader(prefs)?,
            cache,
        })
    }
    #[cfg(test)]
    fn visit<'a>(
        &mut self,
        catalog: &Catalog,
        choices: &[(&'a Source, f64)],
        visit: impl FnMut(&'a Source, f64, &Row),
    ) -> Result<()> {
        self.visit_until(catalog, choices, &|| false, visit)
    }
    fn visit_until<'a>(
        &mut self,
        catalog: &Catalog,
        choices: &[(&'a Source, f64)],
        cancelled: &dyn Fn() -> bool,
        mut visit: impl FnMut(&'a Source, f64, &Row),
    ) -> Result<()> {
        // Read hits before admitting misses. A sequential scan larger than the
        // LRU would otherwise evict the entire previous pass before reaching it.
        let mut missing = Vec::new();
        for &(source, score) in choices {
            if cancelled() {
                return Err("Roll cancelled".into());
            }
            let Some(key) = self.cache.key(catalog, source, "clap") else {
                continue;
            };
            if let Some(Measurement::Clap(row)) = self.cache.get(key) {
                visit(source, score, &row);
            } else {
                missing.push((source, score, key));
            }
        }
        for batch in missing.chunks(fframes_embeddings::storage::FILE_BATCH) {
            if cancelled() {
                return Err("Roll cancelled".into());
            }
            let stamps = batch
                .iter()
                .map(|(s, _, _)| catalog_stamp(catalog, s).ok_or("Missing catalog stamp"))
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let keys = batch
                .iter()
                .zip(&stamps)
                .map(|((src, _, _), stamp)| {
                    (src.library.as_str(), src.path.as_str(), stamp.as_str())
                })
                .collect::<Vec<_>>();
            for (&(source, score, key), candidate) in batch.iter().zip(self.db.whole_files(&keys)?)
            {
                if let Some(row) = candidate {
                    visit(source, score, &row);
                    self.cache.put(key, Measurement::Clap(Arc::new(row)));
                }
            }
        }
        Ok(())
    }
}

pub(super) fn rank_replacements<'a>(
    candidates: &mut RollCandidates,
    catalog: &Catalog,
    path: &Path,
    origin: Option<&Source>,
    choices: Vec<(&'a Source, f64)>,
    settings: &Settings,
    has_acoustic: bool,
    required_seconds: f64,
    prefs: &Path,
    text: Option<&[f32]>,
    need: &dyn Fn(super::library::RollFilter) -> String,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<&'a Source>> {
    let db = &candidates.db;
    let cached = if let Some(src) = origin
        && let Some(st) = catalog_stamp(catalog, src)
    {
        db.rows(&src.library, &src.path, &st, false)?
            .pop()
            .map(|r| r.vector)
    } else {
        None
    };
    let audio = cached
        .or_else(|| super::roll_analysis::embedding(prefs, path))
        .ok_or_else(|| need(super::library::RollFilter::Semantic))?;
    let query = if let Some(t) = text {
        fframes_embeddings::combined(&audio, t)?
    } else {
        audio
    };
    let count = choices.len();
    let mut eligible = Vec::new();
    let mut scores = Vec::new();
    let mut indexed = 0;
    candidates.visit_until(catalog, &choices, cancelled, |source, score, row| {
        indexed += 1;
        if (row.end as f64 + 1.) / 48000. >= required_seconds {
            scores.push((
                score,
                f64::from(fframes_embeddings::cosine(&query, &row.vector)),
            ));
            eligible.push(source);
        }
    })?;
    if eligible.is_empty() {
        return Err(format!("No semantic alternatives cover the selected regions ({indexed}/{count} candidates indexed, {required_seconds:.3}s required)").into());
    }
    let scores = blend(&scores, if has_acoustic { settings.amount() } else { 100 });
    let mut ranked: Vec<_> = eligible.into_iter().zip(scores).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    validate_shortlist(catalog, &mut ranked, cancelled)?;
    Ok(ranked.into_iter().map(|r| r.0).collect())
}

// The draw uses at most eight of the highest ranked matches. Resolve those
// paths here. Every replacement, including any fallback after a rejection,
// must also pass indexed_path and check_current immediately before use.
fn validate_shortlist(
    catalog: &Catalog,
    ranked: &mut Vec<(&Source, f64)>,
    cancelled: &dyn Fn() -> bool,
) -> Result<()> {
    let mut valid = 0;
    ranked.retain(|(src, _)| {
        if valid >= 8 || cancelled() {
            return true;
        }
        if catalog
            .indexed_path(src)
            .is_ok_and(|p| check_current(catalog, src, &p))
        {
            valid += 1;
            true
        } else {
            false
        }
    });
    if cancelled() {
        return Err("Roll cancelled".into());
    }
    Ok(())
}

/// Compare the project-owned copy without holding two full recordings in memory.
pub(super) fn same_audio_file(a: &Path, b: &Path) -> Result<bool> {
    use std::io::Read;
    let mut a = std::fs::File::open(a)?;
    let mut b = std::fs::File::open(b)?;
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let mut left = [0; 8192];
    let mut right = [0; 8192];
    loop {
        let n = a.read(&mut left)?;
        if n == 0 {
            return Ok(true);
        }
        b.read_exact(&mut right[..n])?;
        if left[..n] != right[..n] {
            return Ok(false);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roll_reuses_vectors_but_not_filters_or_scores_and_streams_overflow() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let mut catalog = Catalog::default();
        let sources = ["a", "b", "stale"].map(|path| Source {
            library: "lib".into(),
            path: path.into(),
        });
        let mut stamps = std::collections::BTreeMap::new();
        for source in &sources {
            let path = root.join(&source.path);
            std::fs::write(&path, b"fixture")?;
            stamps.insert(source.path.clone(), FileStamp::read(&path).unwrap());
        }
        catalog.libraries.push(super::super::library::Library {
            id: "lib".into(),
            name: "pack".into(),
            root: root.clone(),
            files: sources.iter().map(|s| s.path.clone()).collect(),
            folders: vec![],
            midi_folders: vec![],
            file_stamps: Some(stamps),
        });
        let mut db = Store::open(&root)?;
        for src in &sources {
            db.replace(
                "lib",
                &src.path,
                &catalog_stamp(&catalog, src).unwrap(),
                "sig",
                &[Row {
                    slice: -1,
                    start: 0,
                    end: 48000,
                    vector: vec![0.25; fframes_embeddings::DIM],
                }],
                None,
            )?;
        }
        std::fs::write(root.join("stale"), b"changed length")?;
        let [a, b, stale] = &sources;
        let cache = super::super::roll_cache::Cache::default();
        let mut pool = RollCandidates::open(&root, Arc::new(cache.snapshot(&root)))?;
        let mut found = Vec::new();
        pool.visit(
            &catalog,
            &[(a, 0.1), (b, 0.2), (stale, 0.3)],
            |src, score, _| found.push((src, score)),
        )?;
        validate_shortlist(&catalog, &mut found, &|| false)?;
        assert_eq!(found, vec![(a, 0.1), (b, 0.2)]);
        assert_eq!(pool.cache.stats()["hits"], 0);
        found.clear();
        pool.visit(&catalog, &[(b, 0.7)], |src, score, _| {
            found.push((src, score))
        })?;
        assert_eq!(found, vec![(b, 0.7)]);
        found.clear();
        pool.visit(&catalog, &[(a, 0.8)], |src, score, _| {
            found.push((src, score))
        })?;
        assert_eq!(found, vec![(a, 0.8)]);
        std::fs::remove_file(root.join("a"))?;
        let mut next = RollCandidates::open(&root, Arc::new(cache.snapshot(&root)))?;
        found.clear();
        next.visit(&catalog, &[(a, 0.9)], |src, score, _| {
            found.push((src, score))
        })?;
        validate_shortlist(&catalog, &mut found, &|| false)?;
        assert!(found.is_empty(), "stale source survived the Roll");
        assert_eq!(next.cache.stats()["hits"], 1);
        Ok(())
    }

    #[test]
    fn signed_scores_ties_and_endpoints() {
        let v = [(0.2, -1.), (0.2, 0.), (0.8, 1.)];
        assert_eq!(blend(&v, 0), vec![0.2, 0.2, 0.8]);
        assert_eq!(blend(&v, 100), vec![0., 0.5, 1.]);
        assert_eq!(blend(&v, 50), vec![0.125, 0.375, 1.]);
        assert!(blend(&[], 50).is_empty());
    }
}

fn coverage(prefs: &Path, c: &Catalog) -> Value {
    let mut report = json!({});
    if !prefs.join("audio-file-embeddings.sqlite").exists() {
        return report;
    }
    let Ok(db) = Store::reader(prefs) else {
        return Value::Null;
    };
    let Ok(libraries) = db.libraries() else {
        return Value::Null;
    };
    {
        for (lib, files, hits) in libraries {
            if let Ok(l) = c.get(&lib)
                && let Ok((done, vectors, errors)) = db.counts(&lib)
            {
                let total = l.files.iter().filter(|p| c.owns(l, p)).count();
                let (bytes, without_hits) = db.details(&lib).unwrap_or_default();
                report[lib] = json!({"files":files,"hits":hits,"indexed":done.saturating_sub(errors+if files{0}else{without_hits}),"vectors":vectors,"errors":errors,"pending":total.saturating_sub(done)+if hits&&!files{without_hits}else{0},"hit_files_without_bounds":if hits{without_hits}else{0},"vector_bytes":bytes});
            } else if c.get(&lib).is_ok() {
                return Value::Null;
            }
        }
    }
    report
}

#[cfg(test)]
mod pause_scheduling_tests {
    use super::Jobs;
    use crate::projects::index_control::Mode;

    #[test]
    fn pause_and_resume_idle_work_does_not_request_another_pass() {
        let mut jobs = Jobs::default();
        jobs.set_mode(Mode::Paused);
        jobs.set_mode(Mode::Enabled);
        assert!(!jobs.refresh_pending);
        jobs.set_mode(Mode::Stopped);
        jobs.set_mode(Mode::Enabled);
        assert!(jobs.refresh_pending);
    }
}
