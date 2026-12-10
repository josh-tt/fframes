//! Offline harmonic evidence, separate from authored key, CLAP and FluCoMa.
mod cache;
pub(crate) mod music;
use super::{
    Workspace, document,
    document::Result,
    file_metadata::FileStamp,
    index_control::Mode,
    library::{Catalog, Source},
    semantic::progress::{self, Progress},
};
use fframes_embeddings::harmonic as backend;
use music::Report;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
};
type Any<T> = fframes_embeddings::Result<T>;
pub(super) use cache::{SummaryReader, matches};
fn file_stamp(p: &Path) -> Any<String> {
    Ok(serde_json::to_string(
        &FileStamp::read(p).ok_or("Audio file unavailable")?,
    )?)
}
pub(super) fn is_term(s: &str) -> bool {
    s.starts_with("chord:") || s.starts_with("contains-note:")
}
fn enabled(p: &Path) -> BTreeSet<String> {
    std::fs::read(p.join("harmonic-libraries.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
// Build coverage from stored results across all libraries before processing any one library.
fn saved_progress(
    db: &rusqlite::Connection,
    c: &Catalog,
    ids: &BTreeSet<String>,
    stop: &AtomicBool,
) -> Any<(
    Progress,
    BTreeMap<String, BTreeSet<String>>,
    BTreeSet<(String, String)>,
)> {
    let mut tree = Progress::default();
    let mut failed = BTreeSet::new();
    let mut indexed = BTreeMap::new();
    let mut query = db.prepare("SELECT path,stamp FROM members JOIN evidence USING(id) WHERE lib=? AND version=? AND id LIKE ?")?;
    for l in c.libraries.iter().filter(|l| ids.contains(&l.id)) {
        let mut ready = BTreeSet::new();
        for result in query.query_map(
            rusqlite::params![l.id, cache::LABELS, format!("{}:%", backend::REV)],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )? {
            if stop.load(Relaxed) {
                return Err("Cancelled".into());
            }
            let (path, stamp) = result?;
            if l.file_stamps
                .as_ref()
                .and_then(|m| m.get(&path))
                .and_then(|s| serde_json::to_string(s).ok())
                .as_ref()
                == Some(&stamp)
            {
                ready.insert(path);
            }
        }
        if db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='failed_files' AND type='table')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            let mut q = db
                .prepare_cached("SELECT path,stamp FROM failed_files WHERE lib=? AND revision=?")?;
            for row in q.query_map(rusqlite::params![l.id, backend::REV], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })? {
                let (path, stamp) = row?;
                if !ready.contains(&path)
                    && c.owns(l, &path)
                    && l.file_stamps
                        .as_ref()
                        .and_then(|m| m.get(&path))
                        .and_then(|s| serde_json::to_string(s).ok())
                        .as_ref()
                        == Some(&stamp)
                {
                    failed.insert((l.id.clone(), path));
                }
            }
        }
        let t = tree.libraries.entry(l.id.clone()).or_default();
        for path in &l.files {
            if stop.load(Relaxed) {
                return Err("Cancelled".into());
            }
            if c.owns(l, path) {
                let done = ready.contains(path);
                let bad = !done && failed.contains(&(l.id.clone(), path.clone()));
                progress::ancestors(t, path, |v| {
                    v.failed += usize::from(bad);
                    v.total += 1;
                    v.ready += usize::from(done)
                });
            }
        }
        indexed.insert(l.id.clone(), ready);
    }
    Ok((tree, indexed, failed))
}
#[derive(Default, Debug)]
pub(crate) struct Jobs {
    pub progress: Arc<Mutex<Progress>>,
    pub enabled: BTreeSet<String>,
    pub installed: bool,
    failures: Arc<Mutex<BTreeSet<(String, String)>>>,
    seen: Weak<Catalog>,
    hold: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
    error: Arc<Mutex<Option<String>>>,
    pub dirty: Arc<AtomicBool>,
}
impl Drop for Jobs {
    fn drop(&mut self) {
        self.shutdown()
    }
}
impl Jobs {
    pub fn shutdown(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.worker.take() {
            let _ = t.join();
        }
        self.seen = Weak::new()
    }
    pub fn new(p: &Path) -> Self {
        let mut jobs = Self::default();
        jobs.enabled = enabled(p);
        jobs.installed = backend::path(p).is_file();
        jobs
    }
    pub(super) fn enable_registered(&mut self, p: &Path, id: &str) -> Result<()> {
        let mut ids = self.enabled.clone();
        ids.insert(id.to_owned());
        document::atomic(
            &p.join("harmonic-libraries.json"),
            &serde_json::to_vec(&ids).unwrap(),
        )?;
        self.enabled = ids;
        Ok(())
    }
    pub fn busy(&self) -> bool {
        self.worker.as_ref().is_some_and(|h| !h.is_finished())
    }
    pub fn running(&self) -> bool {
        !self.hold.load(Relaxed) && self.busy()
    }
    #[cfg(test)]
    pub fn set_mode(&mut self, mode: Mode) {
        mode.apply(&self.hold, &self.stop);
        if mode == Mode::Stopped {
            self.shutdown();
        }
    }
    pub fn status(&self) -> Value {
        let pg = self.progress.lock().unwrap();
        let mut libs = json!({});
        for l in &self.enabled {
            libs[l] = json!({"enabled":true,"coverage":pg.libraries.get(l).and_then(|t|t.get(""))})
        }
        json!({"installed":self.installed,"revision":backend::REV,"running":self.running(),"libraries":libs,"error":self.error.lock().unwrap().clone()})
    }
    pub(super) fn restore_paused(&mut self, p: &Path, c: &Catalog) {
        if let Some(db) = cache::SummaryReader::open(p)
            && let Ok((mut tree, _, failed)) =
                saved_progress(db.connection(), c, &self.enabled, &self.stop)
        {
            *self.failures.lock().unwrap() = failed;
            tree.generation = 1;
            *self.progress.lock().unwrap() = tree;
        }
    }
    pub(super) fn request_remaining(&mut self) {
        self.seen = Weak::new();
    }
    pub fn schedule(&mut self, p: &Path, c: &Arc<Catalog>, play: Arc<AtomicBool>, mode: Mode) {
        if !self.busy() {
            self.run(p, c, play, mode, None)
        }
    }
    pub(super) fn retry_failed(
        &mut self,
        p: &Path,
        c: &Arc<Catalog>,
        play: Arc<AtomicBool>,
        lib: &str,
    ) -> Result<usize> {
        if self.busy()
            || !self.installed
            || !self.enabled.contains(lib)
            || !self.seen.ptr_eq(&Arc::downgrade(c))
        {
            return Err("Wait for harmonic indexing to complete on this library".into());
        }
        let n = self
            .failures
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, _)| id == lib)
            .count();
        if n > 0 {
            self.run(p, c, play, Mode::Enabled, Some(lib.to_owned()));
        }
        Ok(n)
    }
    fn run(
        &mut self,
        p: &Path,
        c: &Arc<Catalog>,
        play: Arc<AtomicBool>,
        mode: Mode,
        retry: Option<String>,
    ) {
        if !self.installed
            || self.enabled.is_empty()
            || mode != Mode::Enabled
            || (retry.is_none() && self.seen.ptr_eq(&Arc::downgrade(c)))
        {
            return;
        }
        self.shutdown();
        self.stop = Default::default();
        self.seen = Arc::downgrade(c);
        let (stop, pg, error, dirty, ids, c, p) = (
            self.stop.clone(),
            self.progress.clone(),
            self.error.clone(),
            self.dirty.clone(),
            self.enabled.clone(),
            c.clone(),
            p.to_owned(),
        );
        let hold = self.hold.clone();
        let failures = self.failures.clone();
        if retry.is_none() {
            failures.lock().unwrap().clear();
        }
        *self.error.lock().unwrap() = None;
        self.worker = Some(thread::spawn(move || {
            let result = (|| -> Any<()> {
                backend::verify(&p)?;
                let mut db = cache::open(&p)?;
                let mut net = None;
                let mut indexed = BTreeMap::new();
                if retry.is_none() {
                    let (mut tree, saved, bad) = saved_progress(&db, &c, &ids, &stop)?;
                    *failures.lock().unwrap() = bad;
                    indexed = saved;
                    let mut g = pg.lock().unwrap();
                    tree.generation = g.generation + 1;
                    *g = tree;
                    dirty.store(true, Relaxed);
                }
                for l in &c.libraries {
                    if retry.as_ref().is_some_and(|id| id != &l.id) || !ids.contains(&l.id) {
                        continue;
                    }
                    for f in &l.files {
                        if indexed.get(&l.id).is_some_and(|paths| paths.contains(f)) {
                            continue;
                        }
                        if c.held(&l.id, super::index_control::Group::Harmonic) {
                            break;
                        }
                        while super::semantic::INTERACTIVE.load(Relaxed) > 0 && !stop.load(Relaxed)
                        {
                            thread::sleep(std::time::Duration::from_millis(15))
                        }
                        if !super::index_control::wait(&hold, &stop) {
                            return Ok(());
                        }
                        if !c.owns(l, f) {
                            continue;
                        }
                        if retry.is_some()
                            != failures
                                .lock()
                                .unwrap()
                                .contains(&(l.id.clone(), f.clone()))
                        {
                            continue;
                        }
                        let source = Source {
                            library: l.id.clone(),
                            path: f.clone(),
                        };
                        let one = (|| -> Any<()> {
                            let file = c.indexed_path(&source)?;
                            let stamp = file_stamp(&file)?;
                            let cached:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM members JOIN evidence USING(id) WHERE lib=? AND path=? AND stamp=? AND id LIKE ? AND version=?)",rusqlite::params![l.id,f,stamp,format!("{}:%",backend::REV),cache::LABELS],|r|r.get(0))?;
                            if !cached {
                                pg.lock().unwrap().active(&l.id, f, 0, 0);
                                let mut tick = 0;
                                let (id, _) = cache::analyze(&mut db, &p, &mut net, &file, || {
                                    if !super::index_control::wait(&hold, &stop) {
                                        return Err("Cancelled".into());
                                    }
                                    tick += 1;
                                    if tick % 32 == 0 && play.load(Relaxed) {
                                        thread::sleep(std::time::Duration::from_millis(4))
                                    }
                                    Ok(())
                                })?;
                                if file_stamp(&file)? != stamp {
                                    return Err("Source changed".into());
                                }
                                db.execute(
                                    "INSERT OR REPLACE INTO members VALUES(?,?,?,?)",
                                    rusqlite::params![l.id, f, stamp, id],
                                )?;
                            }
                            Ok(())
                        })();
                        if stop.load(Relaxed) {
                            return Ok(());
                        }
                        if let Err(e) = &one {
                            if let Some(stamp) = l.file_stamps.as_ref().and_then(|m| m.get(f)) {
                                db.execute(
                                    "INSERT OR REPLACE INTO failed_files VALUES(?,?,?,?,?)",
                                    rusqlite::params![
                                        l.id,
                                        f,
                                        serde_json::to_string(stamp)?,
                                        backend::REV,
                                        e.to_string()
                                    ],
                                )?;
                            }
                            failures.lock().unwrap().insert((l.id.clone(), f.clone()));
                            *error.lock().unwrap() = Some(format!("{f} · {e}"))
                        } else if retry.is_some() {
                            db.execute(
                                "DELETE FROM failed_files WHERE lib=? AND path=?",
                                rusqlite::params![l.id, f],
                            )?;
                            failures.lock().unwrap().remove(&(l.id.clone(), f.clone()));
                        }
                        let mut g = pg.lock().unwrap();
                        if let Some(t) = g.libraries.get_mut(&l.id) {
                            progress::ancestors(t, f, |v| {
                                if retry.is_some() {
                                    v.failed = v.failed.saturating_sub(1);
                                }
                                if indexed.get(&l.id).is_some_and(|paths| paths.contains(f)) {
                                    v.ready -= 1;
                                }
                                v.completed(f);
                                if one.is_ok() {
                                    v.ready += 1
                                } else {
                                    v.failed += 1
                                }
                            })
                        }
                        g.generation += 1;
                    }
                }
                Ok(())
            })();
            pg.lock().unwrap().finish(false);
            if let Err(e) = result {
                *error.lock().unwrap() = Some(e.to_string())
            }
            dirty.store(true, Relaxed);
        }));
    }
}
impl Workspace {
    pub fn harmonic_action(&mut self, a: &Value) -> Result<Value> {
        let op = a["op"].as_str().unwrap_or("status");
        let p = &self.prefs;
        if op != "status" {
            let mut ids = self.harmonic.enabled.clone();
            match op {
                "verify" => backend::verify(p).map_err(|e| e.to_string())?,
                "install" => {
                    self.harmonic.shutdown();
                    backend::install(p).map_err(|e| e.to_string())?;
                    self.harmonic.installed = true
                }
                "remove" => {
                    self.harmonic.shutdown();
                    if backend::path(p).exists() {
                        std::fs::remove_file(backend::path(p)).map_err(|e| e.to_string())?
                    }
                    self.harmonic.installed = false;
                    self.harmonic.progress = Default::default()
                }
                "enable" | "disable" => {
                    let l = a["library"].as_str().ok_or("Choose a library")?;
                    self.catalog.get(l)?;
                    if op == "enable" {
                        if !self.harmonic.installed {
                            return Err("Install the harmonic model first".into());
                        }
                        ids.insert(l.into());
                    } else {
                        ids.remove(l);
                    }
                    document::atomic(
                        &p.join("harmonic-libraries.json"),
                        &serde_json::to_vec(&ids).unwrap(),
                    )?;
                    self.harmonic.shutdown();
                    self.harmonic.enabled = ids;
                    self.harmonic.progress = Default::default()
                }
                "refresh" => self.harmonic.shutdown(),
                _ => return Err("Unknown harmonic operation".into()),
            }
            *self.harmonic.error.lock().unwrap() = None;
            self.harmonic.schedule(
                p,
                &self.catalog,
                self.semantic.playback.clone(),
                self.indexing.harmonic,
            );
        }
        Ok(self.harmonic.status())
    }
}
#[derive(Clone, Default)]
pub(crate) struct Target {
    pub file: PathBuf,
    pub name: String,
    pub region: Option<fframes::SampleRegion>,
}
pub(crate) fn analyze(p: &Path, targets: &[Target], stop: &AtomicBool) -> Result<Report> {
    let _priority = super::semantic::Interactive::begin();
    (|| -> Any<Report> {
        if !backend::path(p).exists() {
            return Err("Install the harmonic model in Libraries".into());
        }
        backend::verify(p)?;
        let mut db = cache::open(p)?;
        let mut net = None;
        let mut seen = BTreeMap::new();
        let mut combined = Report::default();
        for t in targets {
            if stop.load(Relaxed) {
                return Err("Cancelled".into());
            }
            if !seen.contains_key(&t.file) {
                let (_, r) = cache::analyze(&mut db, p, &mut net, &t.file, || {
                    if stop.load(Relaxed) {
                        Err("Cancelled".into())
                    } else {
                        Ok(())
                    }
                })?;
                seen.insert(t.file.clone(), r);
            }
            let r = &seen[&t.file];
            if let Some(region) = &t.region {
                combined.project(&r.notes, region)
            } else {
                let mut report = r.clone();
                report.sources.push(t.name.clone());
                return Ok(report);
            }
        }
        combined.finish();
        Ok(combined)
    })()
    .map_err(|e| e.to_string())
}
impl Report {
    pub fn page(&self, a: &Value) -> Result<Value> {
        let from = a["start_seconds"].as_f64().unwrap_or(0.);
        let to = a["end_seconds"].as_f64().unwrap_or(f64::MAX);
        if from < 0. || from >= to {
            return Err("Invalid time range".into());
        }
        let offset = a["offset"].as_u64().unwrap_or(0) as usize;
        let limit = a["limit"].as_u64().unwrap_or(32).clamp(1, 128) as usize;
        let notes: Vec<_> = self
            .notes
            .iter()
            .filter(|n| n.start < to && n.end > from)
            .collect();
        let chords: Vec<_> = self
            .chords
            .iter()
            .filter(|n| n.start < to && n.end > from)
            .collect();
        let detail = a["notes"] == true;
        let total = if detail { notes.len() } else { chords.len() };
        let values = if detail {
            json!(
                notes
                    .iter()
                    .skip(offset)
                    .take(limit)
                    .map(|n| {
                        let mut v = json!(n);
                        v["name"] = json!(music::name(n.midi));
                        v["hz"] = json!(n.hz());
                        v["sample"] = json!(self.sources.get(n.source));
                        v["region_id"] = json!(self.region_ids.get(n.source));
                        v
                    })
                    .collect::<Vec<_>>()
            )
        } else {
            json!(chords.iter().skip(offset).take(limit).collect::<Vec<_>>())
        };
        Ok(
            json!({"status":"ready","model":backend::REV,"time":if self.spans.is_empty(){"source"}else{"arrangement before effects"},"source_count":self.sources.len(),"sources":self.sources.iter().take(16).collect::<Vec<_>>(),"note_count":notes.len(),"span_count":chords.len(),"kind":if detail{"notes"}else{"harmony"},"items":values,"next_offset":(offset.saturating_add(limit)<total).then(||offset+limit)}),
        )
    }
}
pub(crate) fn targets(
    doc: &document::Document,
    root: &Path,
    c: &Catalog,
    song: &fframes::SampleArrangement,
    selected: &BTreeSet<String>,
    a: &Value,
) -> Result<Vec<Target>> {
    if ["asset_id", "source", "regions"]
        .iter()
        .filter(|k| a.get(**k).is_some())
        .count()
        > 1
    {
        return Err("Choose one harmonic source".into());
    }
    if let Some(v) = a.get("source") {
        let s: Source = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
        return Ok(vec![Target {
            file: c.indexed_path(&s)?,
            name: s.path,
            region: None,
        }]);
    }
    if let Some(id) = a.get("asset_id") {
        let asset = doc
            .assets
            .iter()
            .find(|x| x.id == id.as_str().unwrap_or(""))
            .ok_or("Unknown project asset")?;
        return Ok(vec![Target {
            file: root.join(&asset.path),
            name: asset.name.clone(),
            region: None,
        }]);
    }
    let ids = if let Some(v) = a.get("regions") {
        serde_json::from_value(v.clone()).map_err(|e| e.to_string())?
    } else {
        selected.clone()
    };
    if ids.is_empty() {
        return Err("Select one or more regions".into());
    }
    let mut out = vec![];
    let assets: BTreeMap<_, _> = doc.assets.iter().map(|x| (&x.name, &x.path)).collect();
    for r in song
        .tracks
        .iter()
        .flat_map(|t| &t.regions)
        .filter(|r| ids.contains(&r.id))
    {
        out.push(Target {
            file: root.join(assets.get(&r.sample).ok_or("Unknown region sample")?),
            name: r.sample.clone(),
            region: Some(r.clone()),
        });
    }
    if out.len() != ids.len() {
        return Err("Unknown region".into());
    }
    Ok(out)
}

#[cfg(test)]
mod pause_tests {
    use super::*;
    #[test]
    fn parked_job_survives_scheduling_and_resumes_its_cursor() {
        let catalog = Arc::new(Catalog::default());
        let mut jobs = Jobs::default();
        jobs.installed = true;
        jobs.seen = Arc::downgrade(&catalog);
        jobs.enabled.insert("lib".into());
        let hold = jobs.hold.clone();
        let stop = jobs.stop.clone();
        jobs.set_mode(Mode::Paused);
        let (tx, rx) = std::sync::mpsc::channel();
        jobs.worker = Some(thread::spawn(move || {
            tx.send(97_000).unwrap();
            if super::super::index_control::wait(&hold, &stop) {
                tx.send(97_001).unwrap();
            }
        }));
        assert_eq!(rx.recv().unwrap(), 97_000);
        assert!(!jobs.running());
        let id = jobs.worker.as_ref().unwrap().thread().id();
        jobs.set_mode(Mode::Enabled);
        jobs.schedule(Path::new("."), &catalog, Default::default(), Mode::Enabled);
        assert_eq!(jobs.worker.as_ref().unwrap().thread().id(), id);
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            97_001
        );
    }
}
