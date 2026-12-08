//! Optional, explicitly fitted corpus models. Ordinary search, matching and Roll do not use them.
mod native;
use super::{
    document::id,
    library::{Catalog, Source, under},
    matching::index,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Instant,
};
type R<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
const VERSION: i32 = super::file_analysis::VERSION;
fn row_map<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<BTreeMap<usize, T>, D::Error> {
    let m = BTreeMap::<String, T>::deserialize(d)?;
    m.into_iter()
        .map(|(key, v)| {
            let i = key.parse::<usize>().map_err(serde::de::Error::custom)?;
            if i.to_string() != key {
                return Err(serde::de::Error::custom(
                    "Use a canonical zero-based row number",
                ));
            }
            Ok((i, v))
        })
        .collect()
}
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Fit {
    pub name: String,
    pub scopes: Vec<String>,
    pub features: Vec<String>,
    #[serde(default)]
    pub hits: bool,
}
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Model {
    Kmeans {
        clusters: usize,
    },
    Pca {
        dimensions: usize,
    },
    Classify {
        #[serde(deserialize_with = "row_map")]
        labels: BTreeMap<usize, String>,
    },
    Regress {
        #[serde(deserialize_with = "row_map")]
        values: BTreeMap<usize, f64>,
        k: usize,
    },
}
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    List,
    Fit {
        #[serde(flatten)]
        spec: Fit,
    },
    Describe {
        dataset: String,
    },
    Rows {
        dataset: String,
        #[serde(default)]
        offset: usize,
    },
    Neighbors {
        dataset: String,
        row: usize,
        k: usize,
        #[serde(default)]
        exact: bool,
        contains: Option<String>,
        radius: Option<f64>,
    },
    Filter {
        dataset: String,
        column: usize,
        comparison: String,
        value: f64,
        #[serde(default)]
        offset: usize,
    },
    Stats {
        dataset: String,
        column: usize,
    },
    Buffer {
        dataset: String,
        #[serde(default)]
        offset: usize,
        #[serde(default)]
        standardized: bool,
        flatten: Option<String>,
    },
    FitModel {
        dataset: String,
        name: String,
        model: Model,
    },
    Predict {
        dataset: String,
        model_id: String,
        row: Option<usize>,
        vector: Option<Vec<f64>>,
    },
    ModelRows {
        dataset: String,
        model_id: String,
        #[serde(default)]
        offset: usize,
    },
    DeleteModel {
        dataset: String,
        model_id: String,
    },
    Delete {
        dataset: String,
    },
}
#[derive(Serialize, Deserialize, Debug)]
struct Row {
    source: Source,
    slice: Option<usize>,
    start: f64,
    end: f64,
}
type Manifest = BTreeMap<Source, (String, bool)>;
#[derive(Serialize, Deserialize)]
struct Saved {
    spec: Fit,
    version: i32,
    manifest: Vec<(Source, (String, bool))>,
    columns: Vec<String>,
    rows: Vec<Row>,
    raw: Vec<f64>,
    mean: Vec<f64>,
    scale: Vec<f64>,
    skipped: usize,
}
#[derive(Serialize, Deserialize)]
struct SavedModel {
    name: String,
    recipe: Model,
    output: Vec<Value>,
}
fn selection(c: &Catalog, s: &Fit) -> R<Vec<Source>> {
    if s.scopes.is_empty() || s.features.is_empty() || s.name.trim().is_empty() {
        return Err("Choose a name, at least one registered scope and ordered features".into());
    }
    s.scopes
        .iter()
        .map(|v| {
            let p = Source::parse(v)?;
            let l = c.get(&p.library)?;
            if !p.path.is_empty() && !l.folders.contains(&p.path) {
                return Err("Unknown corpus folder".into());
            }
            Ok(p)
        })
        .collect()
}
fn manifest(c: &Catalog, db: &Connection, s: &Fit) -> R<Manifest> {
    let scopes = selection(c, s)?;
    let mut out = Manifest::new();
    let mut lookup = db
        .prepare_cached("SELECT path,stamp FROM match_files WHERE library=? AND version=?")
        .map_err(err)?;
    for l in &c.libraries {
        let dirs: Vec<_> = scopes.iter().filter(|p| p.library == l.id).collect();
        if dirs.is_empty() {
            continue;
        }
        let ready: BTreeMap<String, String> = lookup
            .query_map(params![l.id, VERSION], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        for p in &l.files {
            if dirs.iter().any(|d| under(p, &d.path)) && c.owns(l, p) {
                let stamp = serde_json::to_string(&l.file_stamps.as_ref().and_then(|m| m.get(p)))
                    .map_err(err)?;
                let indexed = ready.get(p) == Some(&stamp);
                out.insert(
                    Source {
                        library: l.id.clone(),
                        path: p.clone(),
                    },
                    (stamp, indexed),
                );
            }
        }
    }
    Ok(out)
}
fn fit(db: &Connection, c: &Catalog, s: Fit, stop: &AtomicBool) -> R<(Saved, native::Engine)> {
    let man = manifest(c, db, &s)?;
    let mut columns = vec![];
    let mut dims = vec![];
    let mut seen = BTreeSet::new();
    for name in &s.features {
        let r = index::field(name).ok_or_else(|| format!("Unknown measured feature {name}"))?;
        if !seen.insert(name) {
            return Err("Duplicate feature".into());
        }
        let w = r.len();
        for (i, j) in r.enumerate() {
            dims.push(j);
            columns.push(if w == 1 {
                name.clone()
            } else {
                format!("{name}[{i}]")
            })
        }
    }
    let mut raw = vec![];
    let mut rows = vec![];
    let mut skipped = 0;
    let mut q=db.prepare_cached("SELECT slice,start,end,features FROM match_rows WHERE library=? AND path=? AND ((? AND slice>=0) OR (NOT ? AND slice=-1)) ORDER BY slice").map_err(err)?;
    for (source, (_, ready)) in &man {
        check(stop)?;
        if !ready {
            continue;
        }
        let mut it = q
            .query(params![source.library, source.path, s.hits, s.hits])
            .map_err(err)?;
        while let Some(r) = it.next().map_err(err)? {
            let v = index::unpack(&r.get::<_, Vec<u8>>(3).map_err(err)?)?;
            if dims.iter().any(|i| !v[*i].is_finite()) {
                skipped += 1;
                continue;
            }
            if rows.len() >= 100_000 || raw.len() + dims.len() > 8_000_000 {
                return Err("Corpus exceeds the interactive limit (100,000 rows or 8M values). Choose a narrower scope.".into());
            }
            raw.extend(dims.iter().map(|i| v[*i]));
            rows.push(Row {
                source: source.clone(),
                slice: usize::try_from(r.get::<_, i64>(0).map_err(err)?).ok(),
                start: r.get(1).map_err(err)?,
                end: r.get(2).map_err(err)?,
            });
        }
    }
    if raw.is_empty() {
        return Err("No analyzed rows with every selected measurement in this scope".into());
    }
    let engine = native::Engine::fit(&raw, dims.len())?;
    let saved = Saved {
        spec: s,
        version: VERSION,
        manifest: man.into_iter().collect(),
        columns,
        rows,
        raw,
        mean: engine.mean.clone(),
        scale: engine.scale.clone(),
        skipped,
    };
    Ok((saved, engine))
}
struct Loaded {
    handle: String,
    s: Saved,
    e: native::Engine,
    catalog: Arc<Catalog>,
    generation: i64,
}
struct Worker {
    loaded: Option<Loaded>,
}
fn desc(h: &str, s: &Saved) -> Value {
    json!({"dataset":h,"name":s.spec.name,"scope":s.spec.scopes,"features":s.spec.features,"columns":s.columns,"hits":s.spec.hits,"slice_set":"default_onset","analysis_version":s.version,"rows":s.rows.len(),"skipped_missing_features":s.skipped,"indexed_files":s.manifest.iter().filter(|(_,(_,r))|*r).count(),"scope_files":s.manifest.len(),"mean":s.mean,"scale":s.scale})
}
fn check(stop: &AtomicBool) -> R<()> {
    if stop.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}
fn scan(e: &native::Engine, row: usize) -> Vec<(usize, f64)> {
    let q = &e.z[row * e.d..(row + 1) * e.d];
    e.z.chunks_exact(e.d)
        .enumerate()
        .map(|(i, v)| {
            (
                i,
                q.iter()
                    .zip(v)
                    .map(|(a, b)| (a - b) * (a - b))
                    .sum::<f64>()
                    .sqrt(),
            )
        })
        .collect()
}
fn neighbors(
    l: &Loaded,
    row: usize,
    k: usize,
    exact: bool,
    contains: Option<String>,
    radius: Option<f64>,
) -> R<Value> {
    if row >= l.e.n || !(1..=200).contains(&k) || radius.is_some_and(|v| !v.is_finite() || v < 0.) {
        return Err("Invalid reference row, k (1–200), or radius".into());
    }
    let text = contains.unwrap_or_default().to_lowercase();
    let mut fetch = (k + 2).min(l.e.n);
    let timer = Instant::now();
    let found = loop {
        let mut v = if exact {
            scan(&l.e, row)
        } else {
            l.e.neighbors(row, fetch)?
        };
        v.sort_by(|(i, a), (j, b)| a.total_cmp(b).then(i.cmp(j)));
        let far = v.last().map(|p| p.1).unwrap_or(0.);
        v.retain(|(i, d)| {
            *i != row
                && radius.is_none_or(|r| *d <= r)
                && (text.is_empty() || l.s.rows[*i].source.path.to_lowercase().contains(&text))
        });
        v.truncate(k);
        if exact
            || fetch == l.e.n
            || radius.is_some_and(|r| far > r)
            || v.len() == k && far > v[k - 1].1
        {
            break v;
        }
        fetch = (fetch * 2).min(l.e.n)
    };
    let micros = timer.elapsed().as_micros() as u64;
    Ok(
        json!({"dataset":l.handle,"backend":if exact{"exact"}else{"flucoma_kdtree"},"query_us":micros,"neighbors":found.into_iter().map(|(i,d)|json!({"row":i,"distance":d,"identity":l.s.rows[i]})).collect::<Vec<_>>()}),
    )
}
impl Model {
    fn run(&self, l: &Loaded, query: &[f64]) -> R<Vec<Value>> {
        let (method, k, labels, values, classes) = match self {
            Self::Kmeans { clusters } => (0, *clusters, vec![], vec![], vec![]),
            Self::Pca { dimensions } => (1, *dimensions, vec![], vec![], vec![]),
            Self::Classify { labels } => {
                let mut classes = vec![];
                let mut ids = vec![];
                let mut ys = vec![];
                for (&row, name) in labels {
                    if row >= l.e.n || name.trim().is_empty() {
                        return Err("Invalid label row or name".into());
                    }
                    let n = classes.iter().position(|v| v == name).unwrap_or_else(|| {
                        classes.push(name.clone());
                        classes.len() - 1
                    });
                    ids.push(row as i32);
                    ys.push(n as f64)
                }
                (2, 1, ids, ys, classes)
            }
            Self::Regress { values, k } => {
                if values.keys().any(|i| *i >= l.e.n) {
                    return Err("Unknown training row".into());
                }
                (
                    3,
                    *k,
                    values.keys().map(|&i| i as i32).collect(),
                    values.values().copied().collect(),
                    vec![],
                )
            }
        };
        let out = l.e.predict(method, k, &labels, &values, query)?;
        Ok(match method {
            1 => out.chunks_exact(k).map(|x| json!(x)).collect(),
            2 => out.iter().map(|n| json!(classes[*n as usize])).collect(),
            0 => out.iter().map(|n| json!(*n as usize)).collect(),
            _ => out.iter().map(|n| json!(n)).collect(),
        })
    }
}
impl Worker {
    fn run(&mut self, prefs: &Path, c: Arc<Catalog>, op: Operation, stop: &AtomicBool) -> R<Value> {
        let store = Connection::open(prefs.join("flucoma-corpus-v1.sqlite")).map_err(err)?;
        store.execute_batch("PRAGMA foreign_keys=ON; CREATE TABLE IF NOT EXISTS datasets(id TEXT PRIMARY KEY,name TEXT,n INTEGER,data TEXT); CREATE TABLE IF NOT EXISTS models(id TEXT PRIMARY KEY, dataset TEXT REFERENCES datasets(id) ON DELETE CASCADE,name TEXT,data TEXT);").map_err(err)?;
        if matches!(op, Operation::List) {
            let mut q = store
                .prepare("SELECT id,name,n FROM datasets ORDER BY name,id")
                .map_err(err)?;
            let sets=q.query_map([],|r|Ok(json!({"dataset":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"rows":r.get::<_,usize>(2)?}))).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
            let mut q = store
                .prepare("SELECT id,dataset,name FROM models ORDER BY name,id")
                .map_err(err)?;
            let models=q.query_map([],|r|Ok(json!({"model_id":r.get::<_,String>(0)?,"dataset":r.get::<_,String>(1)?,"name":r.get::<_,String>(2)?}))).map_err(err)?.collect::<Result<Vec<_>,_>>().map_err(err)?;
            return Ok(json!({"datasets":sets,"models":models}));
        }
        if let Operation::Delete { dataset } = op {
            check(stop)?;
            if store
                .execute("DELETE FROM datasets WHERE id=?", [&dataset])
                .map_err(err)?
                == 0
            {
                return Err("Unknown dataset".into());
            }
            self.loaded = None;
            return Ok(json!({"deleted":dataset}));
        }
        if let Operation::DeleteModel { dataset, model_id } = op {
            check(stop)?;
            if store
                .execute(
                    "DELETE FROM models WHERE id=? AND dataset=?",
                    params![model_id, dataset],
                )
                .map_err(err)?
                == 0
            {
                return Err("Unknown model for dataset".into());
            }
            return Ok(json!({"deleted":model_id}));
        }
        let mut db = Connection::open_with_flags(
            prefs.join("audio-file-analysis.sqlite"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(err)?;
        let tx = db.transaction().map_err(err)?;
        let generation = tx
            .query_row("SELECT n FROM match_generation", [], |r| r.get::<_, i64>(0))
            .map_err(err)?;
        if let Operation::Fit { spec } = op {
            let t = Instant::now();
            let (s, e) = fit(&tx, &c, spec, stop)?;
            let handle = id();
            let mut result = desc(&handle, &s);
            result["fit_ms"] = json!(t.elapsed().as_secs_f64() * 1000.);
            let data = serde_json::to_string(&s).map_err(err)?;
            check(stop)?;
            store
                .execute(
                    "INSERT INTO datasets VALUES(?,?,?,?)",
                    params![handle, s.spec.name, e.n, data],
                )
                .map_err(err)?;
            self.loaded = Some(Loaded {
                handle,
                s,
                e,
                catalog: c,
                generation,
            });
            return Ok(result);
        }
        let handle = match &op {
            Operation::Rows { dataset, .. }
            | Operation::Describe { dataset }
            | Operation::Neighbors { dataset, .. }
            | Operation::Stats { dataset, .. }
            | Operation::Filter { dataset, .. }
            | Operation::Buffer { dataset, .. }
            | Operation::FitModel { dataset, .. }
            | Operation::Predict { dataset, .. }
            | Operation::ModelRows { dataset, .. } => dataset,
            _ => unreachable!(),
        };
        if !store
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM datasets WHERE id=?)",
                [handle],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?
        {
            return Err("Unknown corpus dataset".into());
        }
        if self.loaded.as_ref().is_none_or(|l| &l.handle != handle) {
            let blob: String = store
                .query_row("SELECT data FROM datasets WHERE id=?", [handle], |r| {
                    r.get(0)
                })
                .map_err(err)?;
            let s: Saved = serde_json::from_str(&blob).map_err(err)?;
            if s.version != VERSION {
                return Err("Stale dataset analysis version. Fit a new dataset.".into());
            }
            let e = native::Engine::restore(&s.raw, s.columns.len(), &s.mean, &s.scale)?;
            if e.n != s.rows.len() || e.mean != s.mean || e.scale != s.scale {
                return Err("Saved scaler or dimension mismatch. Fit a new dataset.".into());
            }
            self.loaded = Some(Loaded {
                handle: handle.clone(),
                s,
                e,
                catalog: c.clone(),
                generation: -1,
            })
        }
        let l = self.loaded.as_mut().unwrap();
        if l.generation != generation || !Arc::ptr_eq(&l.catalog, &c) {
            let m = manifest(&c, &tx, &l.s.spec)?;
            if !m.iter().eq(l.s.manifest.iter().map(|(a, b)| (a, b))) {
                return Err("Stale corpus dataset: its scoped files or available measurements changed. Fit a new dataset.".into());
            }
            l.generation = generation;
            l.catalog = c;
        }
        let rowval = |i: usize| json!({"row":i,"identity":l.s.rows[i]});
        let get_model = |model_id: &str| -> R<SavedModel> {
            let s: String = store
                .query_row(
                    "SELECT data FROM models WHERE dataset=? AND id=?",
                    params![l.handle, model_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)?
                .ok_or("Unknown model for dataset")?;
            serde_json::from_str(&s).map_err(err)
        };
        check(stop)?;
        match op {
            Operation::Describe { .. } => Ok(desc(&l.handle, &l.s)),
            Operation::Rows { offset, .. } => Ok(
                json!({"dataset":l.handle,"total":l.e.n,"rows":(offset..l.e.n).take(50).map(rowval).collect::<Vec<_>>()}),
            ),
            Operation::Buffer {
                offset,
                standardized,
                flatten,
                ..
            } => {
                let data = if standardized { &l.e.z } else { &l.s.raw };
                if let Some(axis) = flatten {
                    if axis != "rows" && axis != "columns" {
                        return Err("Flatten by rows or columns".into());
                    }
                    let start = offset.min(l.e.n);
                    let end = (start + 50).min(l.e.n);
                    return Ok(
                        json!({"dataset":l.handle,"offset":offset,"columns":l.s.columns,"standardized":standardized,"axis":axis,"values":native::flatten(&data[start*l.e.d..end*l.e.d],l.e.d,axis=="columns")?}),
                    );
                }
                Ok(
                    json!({"dataset":l.handle,"columns":l.s.columns,"standardized":standardized,"offset":offset,"frames":data.chunks_exact(l.e.d).skip(offset).take(50).collect::<Vec<_>>()}),
                )
            }
            Operation::Stats { column, .. } => {
                if column >= l.e.d {
                    return Err("Invalid feature column".into());
                }
                Ok(
                    json!({"dataset":l.handle,"column":l.s.columns[column],"fields":["mean","standard_deviation","skewness","kurtosis","minimum","median","maximum"],"values":super::flucoma_clients::stats(l.s.raw.chunks_exact(l.e.d).map(|x|x[column]).collect())}),
                )
            }
            Operation::Filter {
                column,
                comparison,
                value,
                offset,
                ..
            } => {
                let r = l.e.filter(column, &comparison, value)?;
                Ok(
                    json!({"dataset":l.handle,"total":r.len(),"rows":r.into_iter().skip(offset).take(50).map(rowval).collect::<Vec<_>>()}),
                )
            }
            Operation::Neighbors {
                row,
                k,
                exact,
                contains,
                radius,
                ..
            } => neighbors(l, row, k, exact, contains, radius),
            Operation::FitModel { name, model, .. } => {
                if name.trim().is_empty() {
                    return Err("Choose a model name".into());
                }
                let out = model.run(l, &l.s.raw)?;
                let mid = id();
                let result = json!({"dataset":l.handle,"model_id":mid,"name":name,"rows":out.len(),"preview":out.iter().take(8).collect::<Vec<_>>()});
                let data = serde_json::to_string(&SavedModel {
                    name: name.clone(),
                    recipe: model,
                    output: out,
                })
                .map_err(err)?;
                check(stop)?;
                store
                    .execute(
                        "INSERT INTO models VALUES(?,?,?,?)",
                        params![mid, l.handle, name, data],
                    )
                    .map_err(err)?;
                Ok(result)
            }
            Operation::ModelRows {
                model_id, offset, ..
            } => {
                let m = get_model(&model_id)?;
                Ok(
                    json!({"dataset":l.handle,"model_id":model_id,"total":m.output.len(),"rows":m.output.iter().enumerate().skip(offset).take(50).map(|(i,v)|json!({"row":i,"identity":l.s.rows[i],"value":v})).collect::<Vec<_>>()}),
                )
            }
            Operation::Predict {
                model_id,
                row,
                vector,
                ..
            } => {
                let m = get_model(&model_id)?;
                let v = match (row, vector) {
                    (Some(i), None) => m.output.get(i).cloned().ok_or("Unknown dataset row")?,
                    (None, Some(v)) if v.len() == l.e.d => m.recipe.run(l, &v)?.remove(0),
                    _ => {
                        return Err(
                            "Choose a row or a raw feature vector in dataset column order".into(),
                        );
                    }
                };
                Ok(json!({"dataset":l.handle,"model_id":model_id,"prediction":v}))
            }
            _ => unreachable!(),
        }
    }
}
struct Task {
    prefs: PathBuf,
    catalog: Arc<Catalog>,
    op: Operation,
    stop: Arc<AtomicBool>,
    reply: mpsc::Sender<R<Value>>,
}
#[derive(Debug, Default)]
pub(crate) struct Jobs {
    tx: Option<mpsc::Sender<Task>>,
    rx: Option<mpsc::Receiver<R<Value>>>,
    stop: Option<Arc<AtomicBool>>,
    pub state: Value,
}
impl Jobs {
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }
    pub fn submit(&mut self, prefs: PathBuf, catalog: Arc<Catalog>, op: Operation) -> R<Value> {
        if self.busy() {
            return Err("A corpus operation is running".into());
        }
        if self.tx.is_none() {
            let (tx, rx) = mpsc::channel::<Task>();
            std::thread::Builder::new()
                .name("flucoma-corpus".into())
                .spawn(move || {
                    let mut w = Worker { loaded: None };
                    for t in rx {
                        let read = !matches!(
                            &t.op,
                            Operation::Fit { .. }
                                | Operation::FitModel { .. }
                                | Operation::Delete { .. }
                                | Operation::DeleteModel { .. }
                        );
                        let r = w.run(&t.prefs, t.catalog, t.op, &t.stop);
                        let _ = t.reply.send(if read { check(&t.stop).and(r) } else { r });
                    }
                })
                .map_err(err)?;
            self.tx = Some(tx)
        }
        let (stop, (tx, rx)) = (Arc::new(AtomicBool::new(false)), mpsc::channel());
        let name = serde_json::to_value(&op).map_err(err)?["operation"].clone();
        self.tx
            .as_ref()
            .unwrap()
            .send(Task {
                prefs,
                catalog,
                op,
                stop: stop.clone(),
                reply: tx,
            })
            .map_err(err)?;
        self.stop = Some(stop);
        self.rx = Some(rx);
        self.state = json!({"id":id(),"operation":name,"status":"running"});
        Ok(self.state.clone())
    }
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        let r = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err("Corpus worker stopped".into()),
        };
        self.rx = None;
        self.stop = None;
        match r {
            Ok(v) => {
                self.state["result"] = v;
                self.state["status"] = json!("complete")
            }
            Err(e) => {
                self.state["status"] = json!(if e == "Cancelled" {
                    "cancelled"
                } else {
                    "failed"
                });
                self.state["error"] = json!(e)
            }
        }
        true
    }
    pub fn cancel(&self, job: &str) -> R<()> {
        if self.state["id"] != job {
            return Err("Unknown corpus job".into());
        }
        if let Some(s) = &self.stop {
            s.store(true, Ordering::Relaxed)
        }
        Ok(())
    }
}
impl Drop for Jobs {
    fn drop(&mut self) {
        if let Some(s) = &self.stop {
            s.store(true, Ordering::Relaxed)
        }
    }
}

pub(crate) const ACTIONS: &[(&str, &str)] = &[
    ("custom", "Custom operation (JSON)…"),
    ("list", "Saved datasets and models"),
    ("fit", "Fit file dataset here"),
    ("hits", "Fit hit dataset here"),
    ("rows", "Show dataset rows"),
    ("neighbors", "Nearest neighbors · KDTree"),
    ("exact", "Nearest neighbors · exact check"),
    ("stats", "Column statistics"),
    ("filter", "Filter by column"),
    ("buffer", "Standardized feature buffer"),
    ("kmeans", "Group rows · K-means"),
    ("pca", "Project rows · PCA"),
    ("classify", "Classify from labeled examples"),
    ("regress", "Predict from numeric examples"),
    ("model_rows", "Show model output"),
    ("predict", "Predict a row or vector"),
    ("delete_model", "Delete selected model…"),
    ("delete", "Delete selected dataset…"),
];
pub(crate) fn template(key: &str, d: Option<&str>, m: Option<&str>, scopes: Vec<String>) -> Value {
    let mut v = json!({"operation":key,"dataset":d});
    match key {
        "list" => v = json!({"operation":"list"}),
        "fit" | "hits" => {
            v = json!({"operation":"fit","name":if key=="fit"{"File timbre"}else{"Hit timbre"},"scopes":scopes,"hits":key=="hits","features":["mean_centroid_hz","mean_flatness_db","time_to_peak_seconds"]})
        }
        "neighbors" | "exact" => {
            v["operation"] = json!("neighbors");
            v["row"] = json!(0);
            v["k"] = json!(8);
            v["exact"] = json!(key == "exact")
        }
        "stats" => v["column"] = json!(0),
        "buffer" => v["standardized"] = json!(true),
        "filter" => {
            v["column"] = json!(0);
            v["comparison"] = json!(">");
            v["value"] = json!(1000)
        }
        "kmeans" | "pca" | "classify" | "regress" => {
            v["operation"] = json!("fit_model");
            v["name"] = json!(key);
            v["model"] = match key {
                "kmeans" => json!({"kind":key,"clusters":3}),
                "pca" => json!({"kind":key,"dimensions":2}),
                "classify" => json!({"kind":key,"labels":{"0":"example A","1":"example B"}}),
                _ => json!({"kind":key,"values":{"0":0,"1":1},"k":1}),
            }
        }
        "model_rows" | "predict" | "delete_model" => {
            v["model_id"] = json!(m);
            if key == "predict" {
                v["row"] = json!(0)
            }
        }
        _ => {}
    }
    v
}

pub(crate) fn input(key: &str) -> (&'static str, &'static str) {
    match key {
        "neighbors" | "exact" => ("Reference row, neighbor count", "0 8"),
        "kmeans" => ("Number of clusters", "3"),
        "pca" => ("Number of dimensions", "2"),
        "classify" => ("Row=label pairs separated by commas", ""),
        "regress" => ("Row=value pairs separated by commas", ""),
        "predict" => ("Reference row", "0"),
        "filter" => ("Column, comparison, value", "0 > 1000"),
        "stats" => ("Column number", "0"),
        "delete" | "delete_model" => ("Type DELETE to confirm", ""),
        _ => ("Operation JSON", ""),
    }
}
pub(crate) fn input_key(q: &Value) -> &str {
    if q["operation"] == "fit_model" {
        q["model"]["kind"].as_str().unwrap_or("")
    } else {
        q["operation"].as_str().unwrap_or("")
    }
}
pub(crate) fn entered(q: &str, value: &str) -> R<String> {
    let mut q: Value = serde_json::from_str(q).map_err(err)?;
    let key = input_key(&q).to_owned();
    let v = value.trim();
    let parts = v.split_whitespace().collect::<Vec<_>>();
    let number = |s: &str| s.parse::<usize>().map_err(err);
    match key.as_str() {
        "custom" => {
            let _: Operation = serde_json::from_str(v).map_err(err)?;
            return Ok(v.into());
        }
        "neighbors" if parts.len() == 2 => {
            q["row"] = json!(number(parts[0])?);
            q["k"] = json!(number(parts[1])?)
        }
        "stats" => q["column"] = json!(number(v)?),
        "predict" => q["row"] = json!(number(v)?),
        "filter" if parts.len() == 3 => {
            q["column"] = json!(number(parts[0])?);
            q["comparison"] = json!(parts[1]);
            q["value"] = json!(parts[2].parse::<f64>().map_err(err)?)
        }
        "pca" | "kmeans" => {
            q["model"][if key == "pca" {
                "dimensions"
            } else {
                "clusters"
            }] = json!(number(v)?)
        }
        "classify" | "regress" => {
            let mut examples = serde_json::Map::new();
            for pair in v.split(',') {
                let (n, label) = pair.split_once('=').ok_or("Enter row=value pairs")?;
                let n = number(n.trim())?.to_string();
                let val = if key == "regress" {
                    json!(label.trim().parse::<f64>().map_err(err)?)
                } else {
                    json!(label.trim())
                };
                if examples.insert(n, val).is_some() {
                    return Err("Duplicate example row".into());
                }
            }
            q["model"][if key == "regress" { "values" } else { "labels" }] =
                Value::Object(examples);
        }
        "delete" | "delete_model" if v == "DELETE" => {}
        _ => return Err(format!("Expected {}", input(&key).0)),
    }
    Ok(q.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn index_matches_exact_with_ties_filters_and_persistent_models() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        let db = Connection::open(p.join("audio-file-analysis.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE match_generation(n);INSERT INTO match_generation VALUES(1);CREATE TABLE match_rows(library,path,slice,start,end,features);CREATE TABLE match_files(library,path,stamp,version);").unwrap();
        let mut cat = Catalog::default();
        let mut files = vec![];
        for (i, x) in [0., 0., 0., 0., 2., 3., 5.].into_iter().enumerate() {
            let path = format!("{i}.wav");
            let mut vector = [0f32; 80];
            vector[0] = x;
            vector[1] = x * 2.;
            let bytes = vector
                .iter()
                .flat_map(|x| x.to_le_bytes())
                .collect::<Vec<_>>();
            db.execute(
                "INSERT INTO match_rows VALUES('L',?,-1,0.,1.,?)",
                params![path, bytes],
            )
            .unwrap();
            db.execute(
                "INSERT INTO match_files VALUES('L',?,'null',?)",
                params![path, VERSION],
            )
            .unwrap();
            files.push(path)
        }
        cat.libraries.push(super::super::library::Library {
            id: "L".into(),
            name: "L".into(),
            root: p.into(),
            files,
            folders: vec![],
            midi_folders: vec![],
            file_stamps: None,
        });
        let mut c = Arc::new(cat);
        let stop = AtomicBool::new(false);
        let mut w = Worker { loaded: None };
        let run = |w: &mut Worker, c: &Arc<Catalog>, v: Value| {
            w.run(p, c.clone(), serde_json::from_value(v).unwrap(), &stop)
        };
        let h=run(&mut w,&c,json!({"operation":"fit","name":"fixture","scopes":["L"],"features":["duration_seconds","time_to_peak_seconds"]})).unwrap()["dataset"].clone();
        for (k, contains, radius, expected) in [
            (2, "", Some(0.), vec![1, 2]),
            (1, "3.", None, vec![3]),
            (1, "xx", None, vec![]),
        ] {
            for exact in [true, false] {
                let v=run(&mut w,&c,json!({"operation":"neighbors","dataset":h,"row":0,"k":k,"contains":contains,"radius":radius,"exact":exact})).unwrap();
                assert_eq!(
                    v["neighbors"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v["row"].as_u64().unwrap())
                        .collect::<Vec<_>>(),
                    expected
                )
            }
        }
        for model in [
            json!({"kind":"classify","labels":{"0":"quiet","6":"bright"}}),
            json!({"kind":"regress","values":{"0":0,"6":10},"k":1}),
            json!({"kind":"kmeans","clusters":2}),
            json!({"kind":"pca","dimensions":1}),
        ] {
            let m = run(
                &mut w,
                &c,
                json!({"operation":"fit_model","dataset":h,"model":model,"name":"example"}),
            )
            .unwrap()["model_id"]
                .clone();
            let published = publication(p, &c, m.as_str().unwrap(), "L");
            if model["kind"] == "classify" {
                let rows = published.unwrap();
                assert_eq!(rows.len(), 7);
                assert!(rows.iter().all(
                    |(_, ix, label)| *ix == -1 && matches!(label.as_str(), "quiet" | "bright")
                ));
            } else {
                assert!(published.is_err())
            }
            let f = |w: &mut Worker, opts: Value| {
                let mut q = json!({"operation":"predict","dataset":h,"model_id":m});
                q.as_object_mut()
                    .unwrap()
                    .extend(opts.as_object().unwrap().clone());
                run(w, &c, q).unwrap()["prediction"].clone()
            };
            let a = f(&mut w, json!({"row":6}));
            w.loaded = None;
            let b = f(&mut w, json!({"vector":[5,10]}));
            if model["kind"] == "pca" {
                assert!((a[0].as_f64().unwrap() - b[0].as_f64().unwrap()).abs() < 1e-9)
            } else {
                assert_eq!(a, b)
            }
        }
        assert_eq!(
            native::flatten(&[1., 2., 3., 4., 5., 6.], 2, true).unwrap(),
            [1., 3., 5., 2., 4., 6.]
        );
        assert_eq!(
            native::flatten(&[1., 2., 3., 4.], 2, false).unwrap(),
            [1., 2., 3., 4.]
        );
        Arc::make_mut(&mut c).libraries[0].files.pop();
        assert!(
            run(&mut w, &c, json!({"operation":"describe","dataset":h}))
                .unwrap_err()
                .contains("Stale")
        );
        run(&mut w, &c, json!({"operation":"delete","dataset":h})).unwrap();
        let v = run(&mut w, &c, json!({"operation":"list"})).unwrap();
        assert_eq!(v, json!({"datasets":[],"models":[]}));
    }
}

/// Publish only current classifier rows, scoped to a single library.
pub(super) fn publication(
    p: &Path,
    c: &Catalog,
    id: &str,
    lib: &str,
) -> R<Vec<(String, i64, String)>> {
    let read = |name: &str| {
        Connection::open_with_flags(p.join(name), OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(err)
    };
    let db = read("flucoma-corpus-v1.sqlite")?;
    let (model, data): (String, String) = db
        .query_row(
            "SELECT m.data,d.data FROM models m JOIN datasets d ON m.dataset=d.id WHERE m.id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(err)?;
    let m: SavedModel = serde_json::from_str(&model).map_err(err)?;
    let s: Saved = serde_json::from_str(&data).map_err(err)?;
    if !matches!(m.recipe, Model::Classify { .. })
        || s.version != VERSION
        || m.output.len() != s.rows.len()
        || !manifest(c, &read("audio-file-analysis.sqlite")?, &s.spec)?
            .iter()
            .eq(s.manifest.iter().map(|(a, b)| (a, b)))
    {
        return Err("A current saved classification model is required".into());
    }
    s.rows
        .into_iter()
        .zip(m.output)
        .filter(|(r, _)| r.source.library == lib)
        .map(|(r, v)| {
            Ok((
                r.source.path,
                r.slice.map_or(-1, |n| n as i64),
                v.as_str().ok_or("Expected classifier label")?.into(),
            ))
        })
        .collect()
}
