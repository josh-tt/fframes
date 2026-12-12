//! Local label evidence. Filters read postings without opening an encoder or scanning vectors.
use super::{
    file_analysis, file_metadata,
    library::{Catalog, Source},
    semantic,
};
use fframes_embeddings::{
    Result, pack,
    storage::Store,
    tags::{self, Term},
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
};
const DB: &str = "audio-file-derived-tags.sqlite";
fn read(p: &Path) -> Result<Connection> {
    Ok(Connection::open_with_flags(
        p,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}
fn open(p: &Path) -> Result<Connection> {
    let db = Connection::open(p.join(DB))?;
    db.execute_batch("PRAGMA journal_mode=WAL;
 CREATE TABLE IF NOT EXISTS no_evidence(lib TEXT,path TEXT,stamp TEXT,recipe TEXT,PRIMARY KEY(lib,path)) WITHOUT ROWID;
 CREATE TABLE IF NOT EXISTS config(lib TEXT PRIMARY KEY,data TEXT);
 CREATE TABLE IF NOT EXISTS custom(id TEXT PRIMARY KEY,data TEXT);
 CREATE TABLE IF NOT EXISTS intervals(lib TEXT,path TEXT,stamp TEXT,slice INTEGER,start INTEGER,end INTEGER,recipe TEXT,PRIMARY KEY(lib,path,slice)) WITHOUT ROWID;
 CREATE TABLE IF NOT EXISTS labels(lib TEXT,path TEXT,slice INTEGER,provider TEXT,term TEXT,score REAL,PRIMARY KEY(lib,path,slice,provider,term)) WITHOUT ROWID;
 CREATE INDEX IF NOT EXISTS lookup ON labels(provider,term,lib,path,slice);
 CREATE TABLE IF NOT EXISTS corrections(lib TEXT,path TEXT,stamp TEXT,slice INTEGER,start INTEGER,end INTEGER,term TEXT,accept INTEGER,PRIMARY KEY(lib,path,stamp,slice,start,end,term)) WITHOUT ROWID;
 CREATE INDEX IF NOT EXISTS reviewed ON corrections(term,accept);
 CREATE VIEW IF NOT EXISTS current_labels AS
 SELECT lib,path,slice,stamp,start,end,provider,term,score,0 reviewed FROM labels JOIN intervals USING(lib,path,slice)
 WHERE provider!='auto' OR NOT EXISTS(SELECT 1 FROM corrections c WHERE c.lib=labels.lib AND c.path=labels.path AND c.slice=labels.slice AND c.stamp=intervals.stamp AND c.start=intervals.start AND c.end=intervals.end AND c.term=labels.term)
 UNION ALL SELECT lib,path,slice,stamp,start,end,'auto',term,NULL,1 FROM corrections JOIN intervals USING(lib,path,slice,stamp,start,end) WHERE accept=1;")?;
    Ok(db)
}
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub files: bool,
    pub hits: bool,
    pub experimental: bool,
    pub acoustic: bool,
    pub models: Vec<String>,
}
pub(super) fn register_defaults(p: &Path, id: &str) -> Result<()> {
    let config = Config {
        acoustic: true,
        ..Config::default()
    };
    open(p)?.execute(
        "INSERT OR IGNORE INTO config VALUES(?,?)",
        params![id, serde_json::to_string(&config)?],
    )?;
    Ok(())
}
fn configs(db: &Connection) -> Result<BTreeMap<String, Config>> {
    let mut q = db.prepare("SELECT lib,data FROM config")?;
    let mut out = BTreeMap::new();
    for pair in q.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))? {
        let (k, v) = pair?;
        out.insert(k, serde_json::from_str(&v)?);
    }
    Ok(out)
}
fn vocab(db: &Connection) -> Result<Vec<Term>> {
    let mut terms = tags::pilot();
    let mut q = db.prepare("SELECT data FROM custom ORDER BY id")?;
    for raw in q.query_map([], |r| r.get::<_, String>(0))? {
        terms.push(serde_json::from_str(&raw?)?);
    }
    Ok(terms)
}
fn slug(s: &str) -> String {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}
fn resolve(ts: &[Term], s: &str) -> Result<String> {
    if ts.iter().any(|t| t.id == s) {
        return Ok(s.into());
    }
    let key = slug(s);
    let ids = ts
        .iter()
        .filter(|t| {
            t.id == s
                || slug(&t.display) == key
                || t.id.split_once('.').is_some_and(|(_, v)| v == key)
                || t.aliases.iter().any(|v| slug(v) == key)
        })
        .collect::<Vec<_>>();
    match ids.as_slice() {
        [t] => Ok(t.id.clone()),
        [] => Err(format!("Unknown auto tag {s}").into()),
        _ => Err(format!("Ambiguous auto tag {s}. Use its full ID").into()),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    Off,
    Same,
    Subtype,
    Named(&'static str),
}

pub(crate) fn menu_terms() -> &'static [Term] {
    static TERMS: std::sync::OnceLock<Vec<Term>> = std::sync::OnceLock::new();
    TERMS.get_or_init(tags::pilot)
}

pub(crate) fn menu_group(mut id: &str) -> &'static str {
    let terms = menu_terms();
    while let Some(parent) = terms
        .iter()
        .find(|t| t.id == id)
        .and_then(|t| t.parent.as_deref())
    {
        id = parent;
    }
    match id {
        "instrument.drums" | "instrument.percussion" | "part.drum_loop" => "Drums and Percussion",
        _ if id.starts_with("instrument.") => "Instruments and Voice",
        _ => "Sound Design",
    }
}

fn auto_key(token: &str) -> Option<&str> {
    token
        .split_once(':')
        .filter(|(p, _)| p.eq_ignore_ascii_case("auto"))
        .map(|(_, k)| k)
}

impl Choice {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Same => "same-type",
            Self::Subtype => "same-subtype",
            Self::Named(id) => id,
        }
    }
    pub(crate) fn parse(key: &str) -> std::result::Result<Self, String> {
        match key {
            "off" => Ok(Self::Off),
            "same-type" => Ok(Self::Same),
            "same-subtype" => Ok(Self::Subtype),
            _ => menu_terms()
                .iter()
                .find(|t| t.id == key)
                .map(|t| Self::Named(&t.id))
                .ok_or_else(|| "Unknown automatic tag choice".into()),
        }
    }

    pub(crate) fn current(s: &semantic::Settings) -> Option<Self> {
        let mut keys = s.required_tags.split_whitespace().filter_map(auto_key);
        let Some(key) = keys.next() else {
            return Some(if s.same_subtype {
                Self::Subtype
            } else if s.same_type {
                Self::Same
            } else {
                Self::Off
            });
        };
        if s.same_type || s.same_subtype || keys.next().is_some() {
            return None;
        }
        let id = resolve(menu_terms(), &key.to_lowercase()).ok()?;
        menu_terms()
            .iter()
            .find(|t| t.id == id)
            .map(|t| Self::Named(&t.id))
    }

    pub(crate) fn apply(self, s: &mut semantic::Settings) {
        s.same_type = self == Self::Same;
        s.same_subtype = self == Self::Subtype;
        let mut remaining = s
            .required_tags
            .split_whitespace()
            .filter(|v| auto_key(v).is_none())
            .collect::<Vec<_>>()
            .join(" ");
        if let Self::Named(id) = self {
            if !remaining.is_empty() {
                remaining.push(' ');
            }
            remaining.push_str("auto:");
            remaining.push_str(id);
        }
        s.required_tags = remaining;
    }
}

#[test]
fn roll_auto_choices_replace_only_auto_rules() {
    let mut s = semantic::Settings {
        enabled: true,
        strength: Some(71),
        description: "airy".into(),
        same_type: true,
        same_subtype: false,
        required_tags: "auto:BD acoustic:bright trained:metal AUTO:snare".into(),
    };
    assert_eq!(Choice::current(&s), None);
    for choice in menu_terms().iter().map(|t| Choice::Named(&t.id)).chain([
        Choice::Same,
        Choice::Subtype,
        Choice::Off,
    ]) {
        choice.apply(&mut s);
        assert_eq!(Choice::current(&s), Some(choice));
        assert!(s.required_tags.starts_with("acoustic:bright trained:metal"));
        assert_eq!((s.amount(), s.description.as_str()), (71, "airy"));
        s.validate().unwrap();
    }
    assert_eq!(s.required_tags, "acoustic:bright trained:metal");
    s.required_tags = "auto:closed_hat".into();
    assert_eq!(
        Choice::current(&s),
        Some(Choice::Named("articulation.closed_hat"))
    );
}

fn descendants(ts: &[Term], id: String) -> BTreeSet<String> {
    let mut set = BTreeSet::from([id]);
    loop {
        let n = set.len();
        for t in ts {
            if t.parent.as_ref().is_some_and(|p| set.contains(p)) {
                set.insert(t.id.clone());
            }
        }
        if set.len() == n {
            return set;
        }
    }
}
#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    #[serde(skip)]
    ResumeLibraries {
        ids: BTreeSet<String>,
    },
    #[serde(skip)]
    InputsChanged {
        paths: ChangedFiles,
        reconcile_catalog: bool,
    },
    Configure {
        library: String,
        config: Config,
    },
    Refresh,
    Cancel,
    Clear {
        library: String,
    },
    Import {
        terms: Vec<Term>,
    },
    RemoveTerm {
        id: String,
    },
    Correct {
        source: Source,
        #[serde(default)]
        slice: Option<usize>,
        term: String,
        accept: Option<bool>,
    },
    Inspect {
        source: Source,
    },
    Vocabulary,
}
fn retire(db: &Connection, lib: &str, path: Option<&str>) -> Result<()> {
    for table in ["labels", "intervals", "no_evidence"] {
        if let Some(path) = path {
            db.prepare_cached(&format!("DELETE FROM {table} WHERE lib=? AND path=?"))?
                .execute(params![lib, path])?;
        } else {
            db.execute(&format!("DELETE FROM {table} WHERE lib=?"), [lib])?;
        }
    }
    Ok(())
}
/// One read-only connection per page. A busy or missing cache never stalls the draft.
pub(super) struct AutoTags(Connection);
impl AutoTags {
    pub(super) fn open(prefs: &Path) -> Option<Self> {
        let db = read(&prefs.join(DB)).ok()?;
        db.busy_timeout(std::time::Duration::ZERO).ok()?;
        Some(Self(db))
    }

    // Classification already applied each term's threshold. current_labels also
    // removes rejections and restores explicitly confirmed terms without a score.
    fn ranked(
        &self,
        source: &Source,
        stamp: &str,
        slice: i64,
        limit: i64,
    ) -> rusqlite::Result<Vec<(String, Option<f64>, bool)>> {
        self.0
            .prepare_cached(
                "SELECT term,score,reviewed FROM current_labels
            WHERE lib=? AND path=? AND stamp=? AND slice=? AND provider='auto'
            ORDER BY reviewed DESC, score DESC, term LIMIT ?",
            )?
            .query_map(
                params![source.library, source.path, stamp, slice, limit],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?
            .collect()
    }
    pub(super) fn summary(&self, c: &Catalog, source: &Source) -> Option<Value> {
        let tags = self
            .ranked(source, &semantic::catalog_stamp(c, source)?, -1, 3)
            .ok()?;
        (!tags.is_empty())
            .then(|| Value::Array(tags.into_iter().map(|t| Value::String(t.0)).collect()))
    }
    pub(super) fn details(
        &self,
        c: &Catalog,
        source: &Source,
        slice: Option<usize>,
    ) -> Option<Value> {
        let index = match slice {
            Some(i) => i64::try_from(i).ok()?,
            None => -1,
        };
        let tags = self
            .ranked(source, &semantic::catalog_stamp(c, source)?, index, -1)
            .ok()?;
        (!tags.is_empty()).then(||Value::Array(tags.into_iter().map(|(term,score,confirmed)|json!({"term":term,"cosine":score,"confirmed":confirmed})).collect()))
    }
}

#[test]
fn cached_auto_tags_rank_only_current_reviewed_or_classified_terms() {
    let dir = tempfile::tempdir().unwrap();
    open(dir.path()).unwrap().execute_batch("
    INSERT INTO intervals VALUES ('l','a','v',-1,0,10,''),('l','a','v',0,0,5,'');
    INSERT INTO labels VALUES ('l','a',-1,'auto','low',0.31),('l','a',-1,'auto','high',0.7),
    ('l','a',-1,'auto','b',0.5),('l','a',-1,'auto','a',0.5),('l','a',-1,'auto','rejected',0.9),
    ('l','a',0,'auto','hit',0.99),('l','a',-1,'acoustic','bright',100);
    INSERT INTO corrections VALUES ('l','a','v',-1,0,10,'rejected',0),('l','a','v',-1,0,10,'confirmed',1);
    ").unwrap();
    let db = AutoTags::open(dir.path()).unwrap();
    let src = Source {
        library: "l".into(),
        path: "a".into(),
    };
    let rows = db.ranked(&src, "v", -1, 3).unwrap();
    assert_eq!(
        rows.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(),
        ["confirmed", "high", "a"]
    );
    assert_eq!(db.ranked(&src, "v", -1, -1).unwrap().len(), 5);
    assert!(db.ranked(&src, "stale", -1, 3).unwrap().is_empty());
    assert_eq!(db.ranked(&src, "v", 0, -1).unwrap()[0].0, "hit");
}

pub(super) fn inspect(p: &Path, c: &Catalog, src: &Source) -> Option<Value> {
    info(&read(&p.join(DB)).ok()?, src, c).ok()
}
fn info(db: &Connection, source: &Source, c: &Catalog) -> Result<Value> {
    let stamp = semantic::catalog_stamp(c, source).ok_or("Unknown source")?;
    let mut q=db.prepare("SELECT slice,start,end,provider,term,score,reviewed FROM current_labels WHERE lib=? AND path=? AND stamp=? ORDER BY slice,provider,term")?;
    let rows=q.query_map(params![source.library,source.path,stamp],|r|Ok(json!({"slice":r.get::<_,i64>(0)?,"start_48k":r.get::<_,i64>(1)?,"end_48k":r.get::<_,i64>(2)?,"provider":r.get::<_,String>(3)?,"term":r.get::<_,String>(4)?,"value":r.get::<_,Option<f64>>(5)?,"confirmed":r.get::<_,bool>(6)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(
        json!({"source":source,"labels":rows,"experimental":true,"units":"auto cosine, acoustic native units"}),
    )
}
pub type ChangedFiles = BTreeMap<String, BTreeSet<String>>;

#[derive(Debug, Default)]
pub struct Jobs {
    pub state: Arc<Mutex<Value>>,
    pub busy: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    catalog: Weak<Catalog>,
    paused: bool,
    mode: super::index_control::Mode,
    hold: Arc<AtomicBool>,
    waiting: bool,
    pending_paths: ChangedFiles,
    resumes: BTreeSet<String>,
    pub progress: Arc<Mutex<semantic::progress::Progress>>,
    pub dirty: Arc<AtomicBool>,
}
impl Drop for Jobs {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
impl Jobs {
    pub(super) fn set_mode(&mut self, mode: super::index_control::Mode) {
        use super::index_control::Mode;
        if self.mode == Mode::Stopped && mode == Mode::Enabled {
            self.waiting = true;
        }
        self.mode = mode;
        self.paused = mode != Mode::Enabled;
        mode.apply(&self.hold, &self.stop);
    }

    pub(super) fn restore_mode(&mut self, mode: super::index_control::Mode, p: &Path, c: &Catalog) {
        self.set_mode(mode);
        if !self.paused {
            self.waiting = false;
            return;
        }
        let Ok(db) = read(&p.join(DB)) else { return };
        if let Ok(cfg) = configs(&db) {
            let mut s = json!({"libraries":cfg,"bytes":p.join(DB).metadata().map_or(0,|m|m.len())});
            for id in cfg.keys() {
                let Ok(l) = c.get(id) else { continue };
                let Ok(mut stmt) =
                    db.prepare("SELECT DISTINCT path,stamp FROM intervals WHERE lib=?")
                else {
                    continue;
                };
                let Ok(rows) = stmt.query_map([id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                }) else {
                    continue;
                };
                let Ok(records) = rows.collect::<rusqlite::Result<Vec<_>>>() else {
                    continue;
                };
                let ready: BTreeSet<_> = records
                    .into_iter()
                    .filter_map(|(path, stamp)| {
                        (l.file_stamps
                            .as_ref()
                            .and_then(|m| m.get(&path))
                            .and_then(|s| serde_json::to_string(s).ok())
                            .as_ref()
                            == Some(&stamp))
                        .then_some(path)
                    })
                    .collect();
                let mut tree = semantic::progress::Tree::new();
                for path in &l.files {
                    if c.owns(l, path) {
                        let done = ready.contains(path);
                        semantic::progress::ancestors(&mut tree, path, |f| {
                            f.total += 1;
                            f.ready += usize::from(done)
                        });
                    }
                }
                let (total, n) = tree.get("").map(|f| (f.total, f.ready)).unwrap_or_default();
                {
                    let mut g = self.progress.lock().unwrap();
                    g.libraries.insert(id.clone(), tree);
                    g.generation += 1;
                }
                let v = &mut s["libraries"][id];
                v["total"] = json!(total);
                v["indexed"] = json!(n);
                v["pending"] = json!(total.saturating_sub(n));
                v["labels"] = json!(
                    db.query_row(
                        "SELECT count(*) FROM current_labels WHERE lib=?",
                        [id],
                        |r| r.get::<_, usize>(0)
                    )
                    .unwrap_or_default()
                );
            }
            *self.state.lock().unwrap() = s;
        }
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
    pub(super) fn request_remaining(&mut self, id: &str) {
        self.resumes.insert(id.into());
    }
    pub fn update(
        &mut self,
        p: &Path,
        c: &Arc<Catalog>,
        sem: &semantic::Jobs,
        changed: bool,
        measured: ChangedFiles,
    ) {
        let embedded = std::mem::take(&mut *sem.changed_files.lock().unwrap());
        if !measured.is_empty() || !embedded.is_empty() {
            let state = self.state.lock().unwrap();
            for (inputs, audio) in [(measured, true), (embedded, false)] {
                for (id, paths) in inputs {
                    let cfg = &state["libraries"][&id];
                    // Before the first snapshot a full pass will establish coverage.
                    let uses = if audio {
                        cfg["acoustic"] == true
                            || cfg["hits"] == true
                            || cfg["models"].as_array().is_some_and(|m| !m.is_empty())
                    } else {
                        cfg["experimental"] == true && (cfg["hits"] == true || cfg["files"] == true)
                    };
                    if uses && !paths.is_empty() {
                        self.pending_paths.entry(id).or_default().extend(paths);
                    }
                }
            }
        }
        self.waiting |= changed;
        if self.paused || self.busy.load(Ordering::Acquire) || sem.indexing() {
            return;
        }
        let full = self.waiting || !Weak::ptr_eq(&self.catalog, &Arc::downgrade(c));
        if full || !self.pending_paths.is_empty() || !self.resumes.is_empty() {
            self.waiting = false;
            self.catalog = Arc::downgrade(c);
            let action = if !full && self.pending_paths.is_empty() && !self.resumes.is_empty() {
                Action::ResumeLibraries {
                    ids: std::mem::take(&mut self.resumes),
                }
            } else if self.pending_paths.is_empty() {
                self.resumes.clear();
                Action::Refresh
            } else {
                Action::InputsChanged {
                    paths: std::mem::take(&mut self.pending_paths),
                    reconcile_catalog: full,
                }
            };
            if p.join(DB).exists() {
                let _ = self.start(p.into(), c.clone(), sem.playback.clone(), action);
            }
        }
    }
    pub fn start(
        &mut self,
        p: PathBuf,
        c: Arc<Catalog>,
        play: Arc<AtomicBool>,
        a: Action,
    ) -> std::result::Result<Value, String> {
        if matches!(a, Action::Cancel) {
            self.paused = true;
            self.stop.store(true, Ordering::Release);
            return Ok(self.status());
        }
        if matches!(a, Action::Inspect { .. } | Action::Vocabulary) {
            return (|| -> Result<Value> {
                if !p.join(DB).exists() && matches!(a, Action::Vocabulary) {
                    return Ok(json!(tags::pilot()));
                }
                let db = read(&p.join(DB))?;
                if let Action::Inspect { source } = a {
                    info(&db, &source, &c)
                } else {
                    Ok(json!(vocab(&db)?))
                }
            })()
            .map_err(|e| e.to_string());
        }
        if self.mode != super::index_control::Mode::Enabled {
            return Err(
                "Indexing is paused or stopped. Use Resume or Start in Libraries first.".into(),
            );
        }
        if self.busy.swap(true, Ordering::AcqRel) {
            return Err("Tag job already running".into());
        }
        self.catalog = Arc::downgrade(&c);
        self.paused = false;
        self.stop = Arc::default();
        let (stop, busy, state, progress, dirty) = (
            self.stop.clone(),
            self.busy.clone(),
            self.state.clone(),
            self.progress.clone(),
            self.dirty.clone(),
        );
        let hold = self.hold.clone();
        let mut s = self.status();
        s["status"] = json!("running");
        s["error"] = Value::Null;
        *state.lock().unwrap() = s.clone();
        std::thread::Builder::new()
            .name("derived-tags".into())
            .spawn(move || {
                file_metadata::lower_priority();
                let check = || -> Result<()> {
                    super::index_control::wait(&hold, &stop);
                    while semantic::INTERACTIVE.load(Ordering::Acquire) > 0
                        && !stop.load(Ordering::Acquire)
                    {
                        std::thread::sleep(std::time::Duration::from_millis(12));
                    }
                    if stop.load(Ordering::Acquire) {
                        return Err("Cancelled".into());
                    }
                    file_metadata::pace(&play, &stop);
                    Ok(())
                };
                let result = run(&p, &c, a, &state, &progress, check);
                progress.lock().unwrap().finish(result.is_err());
                let mut v = state.lock().unwrap();
                v["status"] = json!(if stop.load(Ordering::Acquire) {
                    "paused"
                } else if result.is_err() {
                    "error"
                } else {
                    "idle"
                });
                v["error"] = json!(result.err().map(|e| e.to_string()));
                v["bytes"] = json!(std::fs::metadata(p.join(DB)).map_or(0, |m| m.len()));
                dirty.store(true, Ordering::Release);
                busy.store(false, Ordering::Release);
            })
            .map_err(|e| {
                self.busy.store(false, Ordering::Release);
                e.to_string()
            })?;
        Ok(s)
    }
}
fn run(
    p: &Path,
    c: &Catalog,
    a: Action,
    state: &Mutex<Value>,
    progress: &Mutex<semantic::progress::Progress>,
    check: impl Fn() -> Result<()>,
) -> Result<()> {
    let mut db = open(p)?;
    let tx = db.transaction()?;
    let mut resumed = None;
    let mut subset = None;
    let mut changed_during_refresh = None;
    match a {
        Action::ResumeLibraries { ids } => resumed = Some(ids),
        Action::InputsChanged {
            paths,
            reconcile_catalog,
        } => {
            if reconcile_catalog {
                changed_during_refresh = Some(paths)
            } else {
                subset = Some(paths)
            }
        }
        Action::Configure { library, config } => {
            c.get(&library)?;
            for id in &config.models {
                super::corpus::publication(p, c, id, &library)?;
            }
            tx.execute(
                "INSERT OR REPLACE INTO config VALUES(?,?)",
                params![library, serde_json::to_string(&config)?],
            )?;
            retire(&tx, &library, None)?;
        }
        Action::Clear { library } => {
            tx.execute("DELETE FROM config WHERE lib=?", [&library])?;
            retire(&tx, &library, None)?;
        }
        Action::Import { terms } => {
            if terms.is_empty() || terms.len() > 256 {
                return Err("Import 1–256 custom terms".into());
            }
            for t in terms {
                if !t
                    .id
                    .strip_prefix("custom.")
                    .is_some_and(|s| !s.is_empty() && slug(s) == s)
                    || t.display.trim().is_empty()
                    || t.prompts.is_empty()
                    || t.prompts.len() > 16
                    || t.prompts
                        .iter()
                        .any(|s| s.trim().is_empty() || s.len() > 1024)
                    || !(-1.0..=1.0).contains(&t.threshold)
                    || t.parent
                        .as_ref()
                        .is_some_and(|id| !tags::pilot().iter().any(|v| v.id == *id))
                {
                    return Err("Invalid custom ID, parent, prompts or cosine threshold".into());
                }
                tx.execute(
                    "INSERT OR REPLACE INTO custom VALUES(?,?)",
                    params![t.id, serde_json::to_string(&t)?],
                )?;
            }
            // Recipe hashes invalidate affected predictions. Display-only edits reuse scores.
        }
        Action::RemoveTerm { id } => {
            if tx.execute("DELETE FROM custom WHERE id=?", [&id])? == 0 {
                return Err("Unknown custom term".into());
            }
            tx.execute("DELETE FROM labels WHERE term=?", [&id])?;
        }
        Action::Correct {
            source,
            slice,
            term,
            accept,
        } => {
            let id = resolve(&vocab(&tx)?, &term)?;
            let stamp = semantic::catalog_stamp(c, &source).ok_or("Unknown source")?;
            let ix = slice.map_or(-1, |i| i as i64);
            let (start, end): (i64, i64) = tx.query_row(
                "SELECT start,end FROM intervals WHERE lib=? AND path=? AND stamp=? AND slice=?",
                params![source.library, source.path, stamp, ix],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            tx.execute("DELETE FROM corrections WHERE lib=? AND path=? AND stamp=? AND slice=? AND start=? AND end=? AND term=?",params![source.library,source.path,stamp,ix,start,end,id])?;
            if let Some(v) = accept {
                tx.execute(
                    "INSERT INTO corrections VALUES(?,?,?,?,?,?,?,?)",
                    params![source.library, source.path, stamp, ix, start, end, id, v],
                )?;
            }
            tx.commit()?;
            return Ok(());
        }
        _ => {}
    }
    let cfg = configs(&tx)?;
    let terms = vocab(&tx)?;
    tx.commit()?;
    if subset.is_none() && resumed.is_none() {
        // Keep published coverage visible until each new snapshot is ready.
        let mut guard = progress.lock().unwrap();
        guard
            .libraries
            .retain(|id, _| cfg.contains_key(id) && c.get(id).is_ok());
        guard.generation += 1;
        drop(guard);
        *state.lock().unwrap() = json!({"status":"running","libraries":cfg,"validated":0,"experimental_terms":terms.iter().filter(|t|!t.prompts.is_empty()).count()});
    }
    let analysis = read(&p.join("audio-file-analysis.sqlite")).ok();
    let store = Store::reader(p).ok();
    let mut recipes = None;
    'libraries: for (id, opt) in cfg {
        if resumed.as_ref().is_some_and(|ids| !ids.contains(&id)) {
            continue;
        }
        if subset.as_ref().is_some_and(|m| !m.contains_key(&id)) {
            continue;
        }
        let Ok(lib) = c.get(&id) else {
            retire(&db, &id, None)?;
            continue;
        };
        if !lib.root.is_dir() {
            continue;
        }
        let auto = opt.experimental && (opt.files || opt.hits) && store.is_some();
        if opt.files || opt.hits {
            state.lock().unwrap()["libraries"][&id]["auto_status"] = json!(if !opt.experimental {
                "No validated terms yet. Experimental predictions are off."
            } else if !auto {
                "Waiting for embeddings"
            } else {
                "Experimental · cosine scores"
            });
        }
        let recipe = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(
                "v1",
                pack::REVISION,
                file_analysis::VERSION,
                &opt,
                auto,
                terms
                    .iter()
                    .map(|t| (&t.id, &t.prompts, t.threshold))
                    .collect::<Vec<_>>()
            ))?)
        );
        let partial = subset.as_ref().and_then(|m| m.get(&id));
        let mut old = BTreeSet::new();
        let mut previous_ready = BTreeSet::new();
        let mut empty = BTreeSet::new();
        for row in db
            .prepare("SELECT path,stamp FROM no_evidence WHERE lib=? AND recipe=?")?
            .query_map(params![id, recipe], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
        {
            let (path, stamp) = row?;
            if lib
                .file_stamps
                .as_ref()
                .and_then(|m| m.get(&path))
                .and_then(|s| serde_json::to_string(s).ok())
                .as_ref()
                == Some(&stamp)
            {
                empty.insert(path);
            }
        }
        let work;
        let files = if let Some(paths) = partial {
            work = paths
                .iter()
                .filter(|p| lib.files.binary_search(p).is_ok())
                .cloned()
                .collect::<Vec<_>>();
            work.as_slice()
        } else {
            for row in db
                .prepare("SELECT DISTINCT path,stamp FROM intervals WHERE lib=?")?
                .query_map([&id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?
            {
                let (path, stamp) = row?;
                if lib
                    .file_stamps
                    .as_ref()
                    .and_then(|m| m.get(&path))
                    .is_some_and(|s| serde_json::to_string(s).ok().as_deref() == Some(&stamp))
                {
                    previous_ready.insert(path.clone());
                }
                old.insert(path);
            }
            let mut tree = semantic::progress::Tree::new();
            for path in &lib.files {
                if c.owns(lib, path) {
                    semantic::progress::ancestors(&mut tree, path, |f| {
                        f.total += 1;
                        f.ready += usize::from(previous_ready.contains(path));
                        f.without_evidence +=
                            usize::from(empty.contains(path) && !previous_ready.contains(path));
                    });
                }
            }
            let mut g = progress.lock().unwrap();
            g.libraries.insert(id.clone(), tree);
            g.generation += 1;
            lib.files.as_slice()
        };
        let (total, mut count) = progress
            .lock()
            .unwrap()
            .libraries
            .get(&id)
            .and_then(|t| t.get(""))
            .map_or((0, 0), |f| (f.total, f.ready));
        state.lock().unwrap()["libraries"][&id]["total"] = json!(total);
        if c.held(&id, super::index_control::Group::Tags) {
            continue;
        }
        if auto && recipes.is_none() {
            recipes = Some(tags::prepare(&db, p, terms.clone(), &check)?);
        }
        let mut trained = BTreeMap::new();
        for model in &opt.models {
            if let Ok(rows) = super::corpus::publication(p, c, model, &id) {
                for (path, ix, label) in rows {
                    trained
                        .entry((path, ix))
                        .or_insert_with(Vec::new)
                        .push((model.clone(), slug(&label)));
                }
            }
        }
        for chunk in files.chunks(if opt.hits { 4 } else { 64 }) {
            check()?;
            if c.held(&id, super::index_control::Group::Tags) {
                continue 'libraries;
            }
            let tx = db.transaction()?;
            for path in chunk {
                if !c.owns(lib, path) {
                    continue;
                }
                let src = Source {
                    library: id.clone(),
                    path: path.clone(),
                };
                let Some(stamp) = semantic::catalog_stamp(c, &src) else {
                    continue;
                };
                let had_previous = if partial.is_some() {
                    tx.prepare_cached(
                        "SELECT EXISTS(SELECT 1 FROM intervals WHERE lib=? AND path=?)",
                    )?
                    .query_row(params![id, path], |r| r.get::<_, bool>(0))?
                } else {
                    old.remove(path)
                };
                let was_ready = if partial.is_some() {
                    had_previous
                } else {
                    previous_ready.contains(path)
                };
                let mut guard = progress.lock().unwrap();
                guard.active(&id, path, 0, 0);
                drop(guard);
                let mut intervals = vec![];
                if opt.files || opt.acoustic || !opt.models.is_empty() {
                    intervals.push((-1, 0, 0));
                }
                if opt.hits || !opt.models.is_empty() {
                    for (i, (s, e)) in semantic::hit_bounds(analysis.as_ref(), &src, &stamp)?
                        .into_iter()
                        .enumerate()
                    {
                        intervals.push((i as i64, s, e));
                    }
                }
                let forced = changed_during_refresh
                    .as_ref()
                    .and_then(|m| m.get(&id))
                    .is_some_and(|s| s.contains(path));
                let current=!forced && partial.is_none() && had_previous && opt.models.is_empty() && (!opt.acoustic || !auto) && !opt.hits &&
                    tx.prepare_cached("SELECT EXISTS(SELECT 1 FROM intervals WHERE lib=? AND path=? AND stamp=? AND recipe=? AND slice=-1)")?
                        .query_row(params![id,path,stamp,recipe],|r|r.get::<_,bool>(0))?;
                let was_empty = empty.contains(path);
                let mut finished_empty = false;
                let mut ready = current;
                if !current {
                    if had_previous {
                        retire(&tx, &id, Some(path))?;
                    }
                    let mut vectors = BTreeMap::new();
                    if auto {
                        for hits in [false, true] {
                            if if hits { opt.hits } else { opt.files } {
                                for row in store.as_ref().unwrap().rows(&id, path, &stamp, hits)? {
                                    vectors.insert(row.slice, row);
                                }
                            }
                        }
                    }
                    let measured: Option<String> = if opt.acoustic
                        && let Some(a) = &analysis
                    {
                        a.prepare_cached("SELECT json_extract(data,'$.analysis') FROM records WHERE library=? AND path=? AND stamp=? AND version=?")?.query_row(params![id,path,stamp,file_analysis::VERSION],|r|r.get(0)).optional()?.flatten()
                    } else {
                        None
                    };
                    // A missing upstream measurement may still arrive. Only record a terminal
                    // empty outcome when all configured inputs for this file are accounted for.
                    let audio_done = if opt.acoustic
                        && measured.is_none()
                        && let Some(a) = &analysis
                    {
                        a.prepare_cached("SELECT EXISTS(SELECT 1 FROM records WHERE library=? AND path=? AND stamp=? AND version=?)")?.query_row(params![id,path,stamp,file_analysis::VERSION],|r|r.get::<_,bool>(0))?
                    } else {
                        !opt.acoustic || measured.is_some()
                    };
                    let inputs_done = audio_done
                        && (!auto || !vectors.is_empty())
                        && (!opt.hits || intervals.iter().any(|(slice, _, _)| *slice >= 0));
                    let data: Value = serde_json::from_str(measured.as_deref().unwrap_or("null"))?;
                    for (ix, start, end) in intervals {
                        let v = vectors
                            .get(&ix)
                            .filter(|r| ix < 0 || (r.start == start && r.end == end));
                        let labels = trained.get(&(path.clone(), ix));
                        let facts = if ix < 0 {
                            &data["families"]
                        } else {
                            &data["slices"][ix as usize]["families"]
                        };
                        if v.is_none() && labels.is_none() && facts.is_null() {
                            continue;
                        }
                        let end = v.map_or(end, |r| r.end);
                        tx.prepare_cached("INSERT INTO intervals VALUES(?,?,?,?,?,?,?)")?
                            .execute(params![id, path, stamp, ix, start, end, recipe])?;
                        let insert = |provider: &str,
                                      term: &str,
                                      score: Option<f32>|
                         -> Result<()> {
                            tx.prepare_cached("INSERT OR REPLACE INTO labels VALUES(?,?,?,?,?,?)")?
                                .execute(params![id, path, ix, provider, term, score])?;
                            Ok(())
                        };
                        if let Some(row) = v {
                            for (term, score) in
                                tags::classify(recipes.as_ref().unwrap(), &row.vector, false)
                            {
                                insert("auto", term, Some(score))?;
                            }
                        }
                        if let Some(rows) = labels {
                            for (model, label) in rows {
                                insert(&format!("trained/{model}"), label, None)?;
                            }
                        }
                        if opt.acoustic {
                            for (key, low, hi, a, b) in [
                                ("/timbre/mean_centroid_hz", 1200., 3500., "dark", "bright"),
                                ("/pitch/median_voiced_pitch_hz", 150., 600., "low", "high"),
                                (
                                    "/level/time_to_peak_seconds",
                                    0.01,
                                    0.1,
                                    "fast_attack",
                                    "slow_attack",
                                ),
                                (
                                    "/level/peak_to_last_minus20db_seconds",
                                    0.15,
                                    1.,
                                    "short_release",
                                    "long_release",
                                ),
                            ] {
                                if let Some(x) = facts.pointer(key).and_then(Value::as_f64)
                                    && (x <= low || x >= hi)
                                {
                                    insert(
                                        "acoustic",
                                        if x <= low { a } else { b },
                                        Some(x as f32),
                                    )?;
                                }
                            }
                        }
                        ready = true;
                    }
                    finished_empty = !ready && inputs_done;
                    if finished_empty {
                        tx.prepare_cached("INSERT OR REPLACE INTO no_evidence VALUES(?,?,?,?)")?
                            .execute(params![id, path, stamp, recipe])?;
                    }
                }
                if was_empty && !finished_empty {
                    tx.prepare_cached("DELETE FROM no_evidence WHERE lib=? AND path=?")?
                        .execute(params![id, path])?;
                }
                count = count.saturating_sub(usize::from(was_ready)) + usize::from(ready);
                let mut g = progress.lock().unwrap();
                if let Some(tree) = g.libraries.get_mut(&id) {
                    semantic::progress::ancestors(tree, path, |f| {
                        f.completed(path);
                        f.without_evidence =
                            f.without_evidence.saturating_sub(usize::from(was_empty))
                                + usize::from(finished_empty);
                        f.ready =
                            f.ready.saturating_sub(usize::from(was_ready)) + usize::from(ready);
                    });
                }
                g.generation += 1;
            }
            tx.commit()?;
            state.lock().unwrap()["libraries"][&id]["indexed"] = json!(count);
        }
        let tx = db.transaction()?;
        for path in old {
            retire(&tx, &id, Some(&path))?;
        }
        tx.commit()?;
        let mut v = state.lock().unwrap();
        v["libraries"][&id]["indexed"] = json!(count);
        v["libraries"][&id]["pending"] = json!(total.saturating_sub(count));
        v["libraries"][&id]["pass_complete"] = json!(true);
        v["libraries"][&id]["labels"] = json!(db.query_row(
            "SELECT count(*) FROM current_labels WHERE lib=?",
            [&id],
            |r| r.get::<_, usize>(0)
        )?);
    }
    Ok(())
}

type Hits = BTreeMap<String, BTreeMap<String, BTreeSet<i64>>>;
#[derive(Default)]
pub(super) struct Filter {
    hits: Option<Hits>,
    harmony: Option<BTreeMap<String, BTreeSet<String>>>,
}
pub(super) fn token(s: &str) -> bool {
    matches!(
        s.split_once(':').map(|v| v.0),
        Some("auto" | "acoustic" | "trained")
    )
}
impl Filter {
    pub fn load(p: &Path, c: &Catalog, input: &str) -> std::result::Result<Self, String> {
        let mut f = Self::build(p, c, input).map_err(|e| e.to_string())?;
        f.harmony =
            super::harmonic::matches(p, c, &input.to_lowercase()).map_err(|e| e.to_string())?;
        Ok(f)
    }
    // Optional whole-file evidence for Track Name. No index or encoder is created.
    pub(super) fn for_role(p: &Path, c: &Catalog, id: &str) -> Option<Self> {
        Self::build(p, c, &format!("auto:{id}")).ok()
    }
    fn build(p: &Path, c: &Catalog, input: &str) -> Result<Self> {
        let terms = input
            .split_whitespace()
            .map(str::to_lowercase)
            .filter(|v| token(v))
            .collect::<Vec<_>>();
        if terms.is_empty() {
            return Ok(Self::default());
        }
        if !p.join(DB).exists() {
            return Err("No derived tag index. Enable tags for a library first.".into());
        }
        let db = read(&p.join(DB))?;
        db.execute_batch("BEGIN")?;
        let ts = vocab(&db)?;
        let mut result: Option<Hits> = None;
        let mut published = BTreeSet::new();
        if terms.iter().any(|v| v.starts_with("trained:")) {
            for (lib, cfg) in configs(&db)? {
                for m in cfg.models {
                    if super::corpus::publication(p, c, &m, &lib).is_ok() {
                        published.insert((lib.clone(), format!("trained/{m}")));
                    }
                }
            }
        }
        for spec in terms {
            let (provider, key) = spec.split_once(':').unwrap();
            if slug(key).is_empty() {
                return Err("Enter a derived tag after the prefix".into());
            }
            let ids = if provider == "auto" {
                descendants(&ts, resolve(&ts, key)?)
            } else {
                BTreeSet::from([slug(key)])
            };
            let mut matches = Hits::new();
            let mut q=db.prepare(if provider=="trained"{"SELECT lib,path,slice,stamp,provider FROM current_labels WHERE provider GLOB 'trained/*' AND term=?1"}else{"SELECT lib,path,slice,stamp,provider FROM current_labels WHERE term=?1 AND provider=?2"})?;
            for id in ids {
                let mut rows = if provider == "trained" {
                    q.query([&id])?
                } else {
                    q.query(params![id, provider])?
                };
                while let Some(row) = rows.next()? {
                    let lib: String = row.get(0)?;
                    let path: String = row.get(1)?;
                    let stamp: String = row.get(3)?;
                    if provider == "trained" && !published.contains(&(lib.clone(), row.get(4)?)) {
                        continue;
                    }
                    let Ok(l) = c.get(&lib) else { continue };
                    if !c.owns(l, &path)
                        || l.file_stamps
                            .as_ref()
                            .and_then(|s| s.get(&path))
                            .and_then(|s| serde_json::to_string(s).ok())
                            .as_ref()
                            != Some(&stamp)
                    {
                        continue;
                    }
                    matches
                        .entry(lib)
                        .or_default()
                        .entry(path)
                        .or_default()
                        .insert(row.get(2)?);
                }
            }
            if let Some(prev) = &mut result {
                prev.retain(|l, files| {
                    files.retain(|path, hits| {
                        hits.retain(|h| {
                            matches
                                .get(l)
                                .and_then(|m| m.get(path))
                                .is_some_and(|s| s.contains(h))
                        });
                        !hits.is_empty()
                    });
                    !files.is_empty()
                });
            } else {
                result = Some(matches);
            }
        }
        Ok(Self {
            hits: result,
            harmony: None,
        })
    }
    fn hits(&self, l: &str, p: &str) -> Option<&BTreeSet<i64>> {
        self.hits.as_ref()?.get(l)?.get(p)
    }
    // Harmony is a whole-file constraint. Preserve hit-level tag matching independently.
    fn matches_harmony(&self, l: &str, p: &str) -> bool {
        self.harmony
            .as_ref()
            .is_none_or(|h| h.get(l).is_some_and(|s| s.contains(p)))
    }
    pub fn allows(&self, l: &str, p: &str, i: i64) -> bool {
        self.matches_harmony(l, p)
            && (self.hits.is_none() || self.hits(l, p).is_some_and(|v| v.contains(&i)))
    }
    pub fn file(&self, l: &str, p: &str, hits: bool) -> bool {
        if !self.matches_harmony(l, p) {
            return false;
        }
        self.hits.is_none()
            || self.hits(l, p).is_some_and(|v| {
                if hits {
                    v.range(0..).next().is_some()
                } else {
                    v.contains(&-1)
                }
            })
    }
    // The outer option represents a match. The inner one selects a hit or the whole file.
    #[allow(clippy::option_option)]
    pub fn first(&self, l: &str, p: &str, hit: Option<usize>) -> Option<Option<usize>> {
        if !self.matches_harmony(l, p) {
            return None;
        }
        if self.hits.is_none() {
            return Some(hit);
        }
        let set = self.hits(l, p)?;
        if let Some(i) = hit {
            return set.contains(&(i as i64)).then_some(hit);
        }
        Some(usize::try_from(*set.first()?).ok())
    }
}
fn sound_type(id: &str) -> bool {
    matches!(
        id.split('.').next(),
        Some(
            "instrument"
                | "source"
                | "function"
                | "part"
                | "motion"
                | "action"
                | "custom"
                | "articulation"
                | "technique"
        )
    )
}
fn original_terms(v: &Value, terms: &[Term], subtype: bool) -> BTreeSet<String> {
    let rows = v["labels"].as_array().into_iter().flatten().filter(|r| {
        r["slice"] == -1 && r["provider"] == "auto" && r["term"].as_str().is_some_and(sound_type)
    });
    let confirmed = rows.clone().any(|r| r["confirmed"] == true);
    rows.filter(|r| !confirmed || r["confirmed"] == true)
        .filter_map(|r| {
            let id = r["term"].as_str()?;
            let specific = id.starts_with("articulation.") || id.starts_with("technique.");
            if subtype {
                return specific.then(|| id.to_owned());
            }
            if specific
                && let Some(parent) = terms
                    .iter()
                    .find(|t| t.id == id)
                    .and_then(|t| t.parent.as_ref())
            {
                return Some(parent.clone());
            }
            Some(id.to_owned())
        })
        .collect()
}

/// Bound menu work independently of song length. Roll itself resolves every original.
pub(crate) fn track_types(w: &super::Workspace, track: &str) -> [String; 2] {
    let both = |label: &str| [label.to_owned(), label.to_owned()];
    let Ok(song) = w.song() else {
        return both("Unavailable");
    };
    let Some(t) = song.doc.arrangement.tracks.iter().find(|t| t.id == track) else {
        return both("Unavailable");
    };
    let mut ids = BTreeSet::new();
    for r in &t.regions {
        ids.insert(&r.sample);
        if ids.len() > 64 {
            return both("Per sample");
        }
    }
    if ids.is_empty() {
        return both("No samples");
    }
    let Ok(db) = read(&w.prefs.join(DB)) else {
        return both("Unclassified");
    };
    let _ = db.busy_timeout(std::time::Duration::ZERO);
    let Ok(terms) = vocab(&db) else {
        return both("Unavailable");
    };
    let mut labels: [BTreeSet<String>; 2] = Default::default();
    for a in &song.doc.assets {
        if !ids.remove(&a.id) {
            continue;
        }
        let evidence = a
            .origin
            .as_ref()
            .and_then(|src| info(&db, src, &w.catalog).ok())
            .unwrap_or_default();
        for (i, set) in labels.iter_mut().enumerate() {
            let matches = original_terms(&evidence, &terms, i == 1);
            if matches.is_empty() {
                set.insert("Unclassified".into());
            }
            for id in matches {
                set.insert(
                    terms
                        .iter()
                        .find(|t| t.id == id)
                        .map_or(id, |t| t.display.clone()),
                );
            }
        }
        if ids.is_empty() {
            break;
        }
    }
    labels.map(|mut set| {
        if !ids.is_empty() {
            set.insert("Unclassified".into());
        }
        if set.len() == 1 {
            set.pop_first().unwrap()
        } else if set.contains("Unclassified") {
            "Partial coverage".into()
        } else {
            "Multiple".into()
        }
    })
}

#[test]
fn subtype_requires_specific_whole_file_evidence() {
    let v = json!({"labels":[{"provider":"auto","slice":-1,"term":"articulation.closed_hat"},{"provider":"auto","slice":0,"term":"articulation.open_hat"}]});
    assert_eq!(
        original_terms(&v, menu_terms(), false),
        BTreeSet::from(["instrument.hat".into()])
    );
    assert_eq!(
        original_terms(&v, menu_terms(), true),
        BTreeSet::from(["articulation.closed_hat".into()])
    );
    let broad = json!({"labels":[{"provider":"auto","slice":-1,"term":"instrument.hat","confirmed":true},{"provider":"auto","slice":-1,"term":"articulation.open_hat"}]});
    assert!(original_terms(&broad, menu_terms(), true).is_empty());
    assert!(
        semantic::Settings {
            same_type: true,
            same_subtype: true,
            ..Default::default()
        }
        .validate()
        .is_err()
    );
}

pub(super) fn roll(
    p: &Path,
    c: &Catalog,
    s: &semantic::Settings,
    origin: Option<&Source>,
) -> std::result::Result<Filter, String> {
    let mut query = s.required_tags.clone();
    if s.same_type || s.same_subtype {
        let src = origin.ok_or("Automatic type matching requires a library original")?;
        let db = read(&p.join(DB)).map_err(|_| "No tag coverage for this original")?;
        let v = info(&db, src, c).map_err(|e| e.to_string())?;
        let ts = vocab(&db).map_err(|e| e.to_string())?;
        let ids = original_terms(&v, &ts, s.same_subtype);
        if ids.is_empty() {
            return Err(if s.same_subtype {
                "No whole-file subtype for this original. Choose Same type or a specific tag."
            } else {
                "No whole-file sound type for the original. Check experimental tag coverage."
            }
            .into());
        }
        for id in ids {
            query.push_str(" auto:");
            query.push_str(&id);
        }
    }
    Filter::load(p, c, &query)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unchanged_refresh_and_single_file_updates_preserve_other_tags() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let p = dir.path();
        let c: Catalog = serde_json::from_value(
            json!({"libraries":[{"id":"L","name":"L","root":p,"files":["a","b"],"file_stamps":{"a":{"bytes":1,"modified_ns":1},"b":{"bytes":1,"modified_ns":1}}}],"grants":{}}),
        )?;
        let analysis = Connection::open(p.join("audio-file-analysis.sqlite"))?;
        analysis.execute_batch("CREATE TABLE records(library,path,stamp,version,data);")?;
        for path in ["a", "b"] {
            let stamp = semantic::catalog_stamp(
                &c,
                &Source {
                    library: "L".into(),
                    path: path.into(),
                },
            )
            .unwrap();
            analysis.execute(
                "INSERT INTO records VALUES('L',?,?,?,?)",
                params![
                    path,
                    stamp,
                    file_analysis::VERSION,
                    r#"{"analysis":{"families":{"timbre":{"mean_centroid_hz":500}}}}"#
                ],
            )?;
        }
        let state = Mutex::new(Value::Null);
        let progress = Mutex::default();
        let pass = |op| run(p, &c, op, &state, &progress, || Ok(()));
        pass(Action::Configure {
            library: "L".into(),
            config: Config {
                acoustic: true,
                ..Default::default()
            },
        })?;
        let db = open(p)?;
        assert_eq!(state.lock().unwrap()["libraries"]["L"]["indexed"], 2);
        db.execute_batch("CREATE TABLE audit(path);CREATE TRIGGER audit_insert AFTER INSERT ON intervals BEGIN INSERT INTO audit VALUES(NEW.path); END; CREATE TRIGGER audit_delete AFTER DELETE ON intervals BEGIN INSERT INTO audit VALUES(OLD.path); END;")?;
        pass(Action::Refresh)?;
        assert_eq!(
            db.query_row("SELECT count(*) FROM audit", [], |r| r.get::<_, usize>(0))?,
            0
        );
        analysis.execute("UPDATE records SET data='{}' WHERE path='a'", [])?;
        pass(Action::InputsChanged {
            reconcile_catalog: false,
            paths: BTreeMap::from([("L".into(), BTreeSet::from(["a".into()]))]),
        })?;
        assert_eq!(state.lock().unwrap()["libraries"]["L"]["indexed"], 1);
        assert_eq!(
            db.query_row("SELECT group_concat(path) FROM audit", [], |r| r
                .get::<_, String>(0))?,
            "a"
        );
        assert_eq!(progress.lock().unwrap().libraries["L"][""].ready, 1);
        Ok(())
    }
    #[test]
    fn subtype_roll_excludes_siblings_and_missing_coverage() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let p = dir.path();
        let db = open(p)?;
        let c: Catalog = serde_json::from_value(
            json!({"libraries":[{"id":"L","name":"A","root":p,"files":["a","b","c"],"file_stamps":{"a":{"bytes":1,"modified_ns":1},"b":{"bytes":1,"modified_ns":1},"c":{"bytes":1,"modified_ns":1}}}],"grants":{}}),
        )?;
        let src = |path: &str| Source {
            library: "L".into(),
            path: path.into(),
        };
        for (path, id) in [
            ("a", "articulation.closed_hat"),
            ("b", "articulation.open_hat"),
            ("c", "instrument.hat"),
        ] {
            let stamp = semantic::catalog_stamp(&c, &src(path)).unwrap();
            db.execute(
                "INSERT INTO intervals VALUES('L',?,?,-1,0,1200,'v1')",
                params![path, stamp],
            )?;
            db.execute(
                "INSERT INTO labels VALUES('L',?,-1,'auto',?,0.44)",
                params![path, id],
            )?;
        }
        let broad = semantic::Settings {
            same_type: true,
            ..Default::default()
        };
        let strict = semantic::Settings {
            same_subtype: true,
            ..Default::default()
        };
        assert!(roll(p, &c, &broad, Some(&src("a")))?.allows("L", "b", -1));
        let by_name = super::super::roll_filters::TrackName::new("Closed Hats", p, &c)?;
        assert!(by_name.matches(&c, &src("a")));
        assert!(!by_name.matches(&c, &src("b")));
        assert!(!by_name.matches(&c, &src("c")));
        let closed = roll(p, &c, &strict, Some(&src("a")))?;
        assert!(closed.allows("L", "a", -1));
        assert!(!closed.allows("L", "b", -1));
        assert!(!closed.allows("L", "c", -1));
        assert!(roll(p, &c, &strict, Some(&src("c"))).is_err());
        assert!(roll(p, &c, &strict, None).is_err());
        Ok(())
    }

    #[test]
    fn exact_interval_alias_provider_and_stamp() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let p = dir.path();
        let db = open(p)?;
        let mut c: Catalog = serde_json::from_value(
            json!({"libraries":[{"id":"L","name":"A","root":p,"files":["a"],"file_stamps":{"a":{"bytes":1,"modified_ns":1}}}],"grants":{}}),
        )?;
        let src = Source {
            library: "L".into(),
            path: "a".into(),
        };
        let st = semantic::catalog_stamp(&c, &src).unwrap();
        for ix in [-1, 0, 1] {
            db.execute(
                "INSERT INTO intervals VALUES('L','a',?,?,0,1200,'v1')",
                params![st, ix],
            )?;
        }
        db.execute_batch("INSERT INTO labels VALUES('L','a',0,'auto','articulation.closed_hat',0.42),('L','a',1,'auto','instrument.kick',0.31),('L','a',-1,'acoustic','bright',4100),('L','a',-1,'auto','instrument.kick',0.32)")?;
        let query = |q: &str| Filter::build(p, &c, q);
        assert_eq!(query("auto:HH")?.first("L", "a", None), Some(Some(0)));
        assert_eq!(query("auto:hat auto:bd")?.first("L", "a", None), None);
        assert_eq!(
            query("auto:drums acoustic:bright")?.first("L", "a", None),
            Some(None)
        );
        assert!(!query("auto:BD")?.allows("L", "a", 0));
        assert!(query("auto:no_such_term").is_err());
        assert!(query("tag:hat")?.allows("L", "a", -1));
        db.execute(
            "INSERT INTO corrections VALUES('L','a',?,1,0,1200,'instrument.kick',0)",
            [st],
        )?;
        assert!(!query("auto:kick")?.allows("L", "a", 1));
        assert!(query("auto:kick")?.allows("L", "a", -1));
        c.libraries[0].file_stamps = None;
        assert!(!Filter::build(p, &c, "auto:kick")?.allows("L", "a", -1));
        Ok(())
    }
}

#[cfg(all(test, unix))]
#[test]
#[ignore = "Requires FFRAMES_SEMANTIC_TEST_HOME and FFRAMES_TAG_LIBRARY with cached audio vectors"]
fn benchmark_cached_tags() -> Result<()> {
    use std::time::Instant;
    let root = PathBuf::from(std::env::var("FFRAMES_SEMANTIC_TEST_HOME")?);
    let id = std::env::var("FFRAMES_TAG_LIBRARY")?;
    let tmp = tempfile::tempdir()?;
    let p = tmp.path();
    std::os::unix::fs::symlink(root.join("semantic-models"), p.join("semantic-models"))?;
    let db = read(&root.join("audio-file-embeddings.sqlite"))?;
    db.execute(
        "VACUUM INTO ?",
        [p.join("audio-file-embeddings.sqlite").to_string_lossy()],
    )?;
    let c: Catalog = serde_json::from_slice(&std::fs::read(root.join("library-catalog.json"))?)?;
    let state = Mutex::new(Value::Null);
    let t = Instant::now();
    let op = Action::Configure {
        library: id.clone(),
        config: Config {
            files: true,
            experimental: true,
            ..Default::default()
        },
    };
    run(p, &c, op, &state, &Mutex::default(), || Ok(()))?;
    println!(
        "Backfill {:?}, {} files, {} bytes",
        t.elapsed(),
        state.lock().unwrap()["libraries"][&id]["indexed"],
        p.join(DB).metadata()?.len()
    );
    for q in ["auto:kick", "auto:kick auto:distorted", "auto:metallic"] {
        let mut times = vec![];
        let mut count = 0;
        for _ in 0..11 {
            let t = Instant::now();
            let f = Filter::build(p, &c, q)?;
            count = f.hits.unwrap().get(&id).map_or(0, BTreeMap::len);
            times.push(t.elapsed());
        }
        let cold = times.remove(0);
        times.sort();
        println!("{q} {count} matches, first {cold:?}, warm {:?}", times[5]);
    }
    Ok(())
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
        assert!(!jobs.waiting);
        jobs.set_mode(Mode::Stopped);
        jobs.set_mode(Mode::Enabled);
        assert!(jobs.waiting);
    }
}
