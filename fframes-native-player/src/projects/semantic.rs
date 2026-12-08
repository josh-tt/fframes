//! Machine-local semantic model and library jobs. All file and model work runs off the UI thread.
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
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub enabled: bool,
    pub strength: Option<u8>,
    pub description: String,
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
    Clear {
        library: String,
    },
    Cancel,
    Refresh,
}

#[derive(Debug, Default)]
pub struct Jobs {
    stop: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
    state: Arc<Mutex<Value>>,
    catalog: Weak<Catalog>,
    next: Option<Instant>,
    paused: bool,
    watch: Arc<AtomicBool>,
    pub(crate) folders: Arc<Mutex<Progress>>,
    pub(super) rescan: Arc<Mutex<Vec<String>>>,
}
impl Drop for Jobs {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
static INTERACTIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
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
fn hit_bounds(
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
    pub fn new(prefs: &Path) -> Self {
        let jobs = Self::default();
        *jobs.state.lock().unwrap() =
            json!({"status":"idle","installed":pack::installed(prefs),"revision":pack::REVISION});
        jobs
    }
    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }
    pub fn next_wake(&self) -> Option<Instant> {
        if self.paused || !self.watch.load(Ordering::Acquire) || self.busy() {
            None
        } else {
            self.next
        }
    }
    pub fn refresh_status(&self, previous: &mut Value) -> bool {
        let current = self.state.lock().unwrap();
        if *previous == *current {
            return false;
        }
        previous.clone_from(&current);
        true
    }
    pub fn status(&self) -> Value {
        self.state.lock().unwrap().clone()
    }
    pub fn update(&mut self, prefs: &Path, c: &Arc<Catalog>) {
        if self.paused || self.busy.load(Ordering::Acquire) {
            return;
        }
        let changed = !Weak::ptr_eq(&self.catalog, &Arc::downgrade(c));
        if changed || self.next.is_none_or(|t| Instant::now() >= t) {
            if prefs.join("audio-file-embeddings.sqlite").exists() {
                let _ = self.start(prefs.to_owned(), c.clone(), Action::Refresh);
            } else {
                self.next = Some(Instant::now() + Duration::from_secs(120));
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
        if self.busy.swap(true, Ordering::AcqRel) {
            return Err("A semantic job is already running".into());
        }
        self.paused = matches!(action, Action::Remove);
        self.catalog = Arc::downgrade(&c);
        self.next = Some(Instant::now() + Duration::from_secs(120));
        self.stop = Arc::new(AtomicBool::new(false));
        let stop = self.stop.clone();
        let busy = self.busy.clone();
        let state = self.state.clone();
        let rescan = self.rescan.clone();
        let watch = self.watch.clone();
        let folders = self.folders.clone();
        let mut queued = self.status();
        queued["status"] = json!("running");
        queued["error"] = Value::Null;
        *state.lock().unwrap() = queued.clone();
        let result=std::thread::Builder::new().name("library-semantic-index".into()).spawn(move||{
            let check=|| -> Result<()> {
                while INTERACTIVE.load(Ordering::Acquire)>0 && !stop.load(Ordering::Relaxed){std::thread::sleep(Duration::from_millis(12));}
                if stop.load(Ordering::Relaxed){Err("Cancelled".into())}else{Ok(())}
            };
            let outcome=run_job(&prefs,&c,&action,&state,&rescan,&folders,&check);
            folders.lock().unwrap().finish(stop.load(Ordering::Relaxed)||matches!(action,Action::Remove)||outcome.is_err());
            let mut report=json!({});
            if let Ok(db)=Store::reader(&prefs){
                for (lib,files,hits) in db.libraries().unwrap_or_default(){
                    if let Ok(l)=c.get(&lib) && let Ok((done,vectors,errors))=db.counts(&lib){
                        let total=l.files.iter().filter(|p|c.owns(l,p)).count();
                        let (bytes,without_hits)=db.details(&lib).unwrap_or_default();
                        report[lib]=json!({"files":files,"hits":hits,"indexed":done.saturating_sub(errors+if files{0}else{without_hits}),"vectors":vectors,"errors":errors,"pending":total.saturating_sub(done)+if hits&&!files{without_hits}else{0},"hit_files_without_bounds":if hits{without_hits}else{0},"vector_bytes":bytes});
                    }
                }
            }
            *state.lock().unwrap()=json!({"status":if stop.load(Ordering::Relaxed){"cancelled"}else if outcome.is_err(){"failed"}else{"complete"},"error":outcome.err().map(|e|e.to_string()),"installed":pack::installed(&prefs),"revision":pack::REVISION,"libraries":report,"storage_bytes":prefs.join("audio-file-embeddings.sqlite").metadata().map_or(0,|m|m.len())});
            let observing=state.lock().unwrap()["libraries"].as_object().is_some_and(|libs|libs.values().any(|s|s["files"]==true||s["hits"]==true));
            watch.store(observing&&pack::installed(&prefs),Ordering::Release);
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
    check: &impl Fn() -> Result<()>,
) -> Result<()> {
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
            db.retire(library, None)?;
            db.forget(library)?;
            folders.lock().unwrap().libraries.remove(library);
            return db.compact();
        }
        _ => {}
    }
    let mut encoder = None;
    let bounds_db = rusqlite::Connection::open_with_flags(
        prefs.join("audio-file-analysis.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok();
    let mut pending = std::collections::BTreeMap::<String, Vec<_>>::new();
    let mut snapshot = std::collections::BTreeMap::new();
    for (library, files, hits) in db.libraries()? {
        if !(files || hits) {
            continue;
        }
        let Ok(l) = c.get(&library) else {
            continue;
        };
        let mut tree = Tree::new();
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
            let waiting = hits && bounds.is_empty();
            ancestors(&mut tree, path, |f| {
                f.total += 1;
                f.failed += usize::from(cached == Some(true));
                f.ready += usize::from(cached == Some(false) && !waiting);
                f.awaiting_hits += usize::from(waiting && cached != Some(true));
            });
            if cached.is_none()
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
    for (library, files, hits) in db.libraries()? {
        if let Action::Index {
            library: target, ..
        } = action
            && target != &library
        {
            continue;
        }
        let Ok(l) = c.get(&library) else {
            db.retire(&library, None)?;
            db.forget(&library)?;
            continue;
        };
        for path in db.paths(&library)? {
            if l.files.binary_search(&path).is_err() || !c.owns(l, &path) {
                db.retire(&library, Some(&path))?;
            }
        }
        if !(files || hits) || !pack::installed(prefs) {
            continue;
        }
        if matches!(action, Action::Refresh)
            && let Ok((_, _, _, stamps)) = super::library::scan(&l.root)
            && l.file_stamps.as_ref() != Some(&stamps)
        {
            rescan.lock().unwrap().push(library);
            continue;
        }
        let paths = pending.remove(&library).unwrap_or_default();
        let pending_count = paths.len();
        for (i, (src, stamp, was_waiting)) in paths.into_iter().enumerate() {
            check()?;
            let path = &src.path;
            let bounds = if hits {
                hit_bounds(bounds_db.as_ref(), &src, &stamp)?
            } else {
                vec![]
            };
            let waiting = hits && bounds.is_empty();
            if was_waiting != waiting {
                let mut f = folders.lock().unwrap();
                if let Some(tree) = f.libraries.get_mut(&library) {
                    ancestors(tree, path, |v| {
                        if waiting {
                            v.awaiting_hits += 1
                        } else {
                            v.awaiting_hits -= 1
                        }
                    });
                }
                f.generation += 1;
            }
            let signature = serde_json::to_string(&(files, hits, &bounds))?;
            {
                let mut s = state.lock().unwrap();
                s["status"] = json!("indexing");
                s["library"] = json!(library);
                s["processed"] = json!(i);
                s["total"] = json!(pending_count);
                s["libraries"][&library]["files"] = json!(files);
                s["libraries"][&library]["hits"] = json!(hits);
            }
            if !files && bounds.is_empty() {
                db.replace(&library, path, &stamp, &signature, &[], None)?;
                continue;
            }
            let work = (|| -> Result<Vec<Row>> {
                let real = c.indexed_path(&src)?;
                if !check_current(c, &src, &real) {
                    return Err("Source changed. Refresh its library.".into());
                }
                let mut rows = if files {
                    db.rows(&library, path, &stamp, false)?
                } else {
                    vec![]
                };
                let need_file = files && rows.is_empty();
                if need_file || !bounds.is_empty() {
                    folders
                        .lock()
                        .unwrap()
                        .active(&library, path, 0, bounds.len());
                    let audio = pcm(&real)?;
                    if encoder.is_none() {
                        encoder = Some(Encoder::open(prefs)?);
                    }
                    let e = encoder.as_mut().unwrap();
                    let mut encode = |slice, start, end: usize| -> Result<()> {
                        let end = end.min(audio.len());
                        let clip = audio.get(start..end).ok_or("Invalid source bounds")?;
                        rows.push(Row {
                            slice,
                            start,
                            end,
                            vector: e.audio(clip, check)?,
                        });
                        Ok(())
                    };
                    if need_file {
                        encode(-1, 0, audio.len())?;
                    }
                    for (ix, &(s, end)) in bounds.iter().enumerate() {
                        encode(ix as i64, s, end)?;
                        folders
                            .lock()
                            .unwrap()
                            .active(&library, path, ix + 1, bounds.len());
                    }
                }
                if !check_current(c, &src, &real) {
                    return Err("Source changed during indexing".into());
                }
                Ok(rows)
            })();
            check()?;
            let failed = work.is_err();
            match work {
                Ok(rows) => db.replace(&library, path, &stamp, &signature, &rows, None)?,
                Err(e) => db.replace(
                    &library,
                    path,
                    &stamp,
                    &signature,
                    &[],
                    Some(&e.to_string()),
                )?,
            }
            let mut f = folders.lock().unwrap();
            if let Some(tree) = f.libraries.get_mut(&library) {
                ancestors(tree, path, |v| {
                    v.active_source = None;
                    v.hits_done = 0;
                    v.hits_total = 0;
                    if failed {
                        v.failed += 1;
                        if hits && bounds.is_empty() {
                            v.awaiting_hits -= 1;
                        }
                    } else if !hits || !bounds.is_empty() {
                        v.ready += 1;
                    }
                });
                f.generation += 1;
            }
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

pub(super) fn rank_replacements<'a>(
    prefs: &Path,
    catalog: &Catalog,
    path: &Path,
    origin: Option<&Source>,
    choices: Vec<(&'a Source, f64)>,
    settings: &Settings,
    has_acoustic: bool,
    required_seconds: f64,
    encoder: &mut dyn fframes_embeddings::SemanticModel,
    text: Option<&[f32]>,
) -> Result<Vec<&'a Source>> {
    let _priority = Interactive::begin();
    let db = Store::reader(prefs)?;
    // A project-owned copy can differ from its current library original.
    let cached = if let Some(src) = origin
        && let Some(st) = catalog_stamp(catalog, src)
        && let Ok(library_path) = catalog.indexed_path(src)
        && check_current(catalog, src, &library_path)
        && same_audio_file(&library_path, path)?
    {
        db.rows(&src.library, &src.path, &st, false)?
            .pop()
            .map(|r| r.vector)
    } else {
        None
    };
    let audio = match cached {
        Some(v) => v,
        None => encoder.embed_audio(&pcm(path)?, &mut || Ok(()))?,
    };
    let query = if let Some(t) = text {
        fframes_embeddings::combined(&audio, t)?
    } else {
        audio
    };
    let count = choices.len();
    let mut eligible = Vec::new();
    let mut scores = Vec::new();
    let mut indexed = 0;
    for (source, score) in choices {
        let Some(st) = catalog_stamp(catalog, source) else {
            continue;
        };
        if let Ok(real) = catalog.indexed_path(source)
            && check_current(catalog, source, &real)
            && let Some(row) = db.rows(&source.library, &source.path, &st, false)?.pop()
        {
            indexed += 1;
            if (row.end as f64 + 1.) / 48000. >= required_seconds {
                scores.push((
                    score,
                    f64::from(fframes_embeddings::cosine(&query, &row.vector)),
                ));
                eligible.push(source);
            }
        }
    }
    if eligible.is_empty() {
        return Err(format!("No semantic alternatives cover the selected regions ({indexed}/{count} candidates indexed, {required_seconds:.3}s required)").into());
    }
    let scores = blend(&scores, if has_acoustic { settings.amount() } else { 100 });
    let mut ranked: Vec<_> = eligible.into_iter().zip(scores).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    Ok(ranked.into_iter().map(|r| r.0).collect())
}

/// Compare the project-owned copy without holding two full recordings in memory.
fn same_audio_file(a: &Path, b: &Path) -> Result<bool> {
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
    fn signed_scores_ties_and_endpoints() {
        let v = [(0.2, -1.), (0.2, 0.), (0.8, 1.)];
        assert_eq!(blend(&v, 0), vec![0.2, 0.2, 0.8]);
        assert_eq!(blend(&v, 100), vec![0., 0.5, 1.]);
        assert_eq!(blend(&v, 50), vec![0.125, 0.375, 1.]);
        assert!(blend(&[], 50).is_empty());
    }
}
