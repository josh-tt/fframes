use super::super::library::{Catalog, included};
use super::{
    index::{DIM, field, unpack},
    *,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
#[derive(Debug, Clone)]
pub(super) struct Input {
    pub q: Query,
    pub inc: Vec<Source>,
    pub exc: Vec<Source>,
    pub source: Source,
    pub offset: Option<f64>,
    pub catalog: Arc<Catalog>,
    pub prefs: PathBuf,
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
#[derive(Clone)]
struct Moments {
    n: [usize; DIM],
    mean: [f64; DIM],
    m2: [f64; DIM],
}
impl Default for Moments {
    fn default() -> Self {
        Self {
            n: [0; DIM],
            mean: [0.; DIM],
            m2: [0.; DIM],
        }
    }
}
impl Moments {
    fn add(&mut self, v: &[f64; DIM]) {
        for (i, &x) in v.iter().enumerate() {
            if x.is_finite() {
                self.n[i] += 1;
                let d = x - self.mean[i];
                self.mean[i] += d / self.n[i] as f64;
                self.m2[i] += d * (x - self.mean[i]);
            }
        }
    }
    fn inv(&self) -> [f64; DIM] {
        std::array::from_fn(|i| {
            if self.m2[i] > 0. {
                (self.n[i] as f64 / self.m2[i]).sqrt()
            } else {
                0.
            }
        })
    }
}
fn values(v: &[f64]) -> Value {
    if v.len() == 1 { json!(v[0]) } else { json!(v) }
}
fn evaluate(
    rules: &[Rule],
    r: &[f64; DIM],
    v: &[f64; DIM],
    inv: &[f64; DIM],
    details: bool,
) -> Option<(f64, Option<f64>, Vec<Value>)> {
    let pure = rules
        .iter()
        .filter(|r| !r.required)
        .all(|r| r.direction == Direction::Match);
    let (mut sum, mut weight) = (0., 0.);
    let mut out = vec![];
    for rule in rules {
        let range = field(&rule.field)?;
        let i = range.start;
        let group = range.len();
        let mut sq = 0.;
        let mut n = 0;
        for j in range.clone() {
            if !v[j].is_finite()
                || (!matches!(rule.direction, Direction::Range) && !r[j].is_finite())
            {
                return None;
            }
            if inv[j] > 0. {
                sq += ((v[j] - r[j]) * inv[j]).powi(2);
                n += 1
            }
        }
        let d = if n == 0 { 0. } else { (sq / n as f64).sqrt() };
        let diff = v[i] - r[i];
        let delta = diff * inv[i];
        let gap = if rule.direction == Direction::Range {
            (rule.min? - v[i]).max(v[i] - rule.max?).max(0.)
        } else {
            0.
        };
        let pass = match rule.direction {
            Direction::Match => d <= rule.threshold.unwrap_or(0.),
            Direction::Contrast => d >= rule.threshold.unwrap_or(0.),
            Direction::Higher => diff > 0.,
            Direction::Lower => diff < 0.,
            Direction::Range => gap == 0.,
        };
        if rule.required && !pass {
            return None;
        }
        let s = match rule.direction {
            Direction::Match => 1. / (1. + d),
            Direction::Contrast => d / (1. + d),
            Direction::Higher | Direction::Lower => {
                0.5 + 0.5 * delta / (1. + delta.abs())
                    * if rule.direction == Direction::Higher {
                        1.
                    } else {
                        -1.
                    }
            }
            Direction::Range => 1. / (1. + gap * inv[i]),
        };
        if !rule.required && n > 0 {
            weight += rule.weight;
            sum += rule.weight * if pure { d * d } else { s }
        }
        if details {
            out.push(json!({"field":rule.field,"unit":super::index::unit(&rule.field),"direction":rule.direction,"required":rule.required,"weight":rule.weight,"reference":values(&r[i..i+group]),"candidate":values(&v[i..i+group]),"standardized_distance":d,"met":pass,"preference_score":s,"constant":n==0}))
        }
    }
    let x = if weight > 0. { sum / weight } else { 0. };
    Some(if pure {
        let d = x.sqrt();
        (1. / (1. + d), Some(d), out)
    } else {
        (x, None, out)
    })
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Interval {
    pub source: Source,
    pub slice: Option<usize>,
    pub start: f64,
    pub end: f64,
}
// Worker-local and bounded. An Arc identity pins the catalog snapshot; persisted generation
// invalidates statistics as backfill or analysis publishes rows.
#[derive(Default)]
pub(super) struct Cache {
    pub(super) text_encoder: Option<(PathBuf, fframes_embeddings::Encoder)>,
    entry: Option<Scaling>,
}

struct Scaling {
    database: PathBuf,
    catalog: Arc<Catalog>,
    key: String,
    generation: i64,
    inv: [f64; DIM],
    ready_rows: usize,
    files: usize,
    ready_files: usize,
    indexed_files: usize,
    stale: usize,
    failed: usize,
}
pub(super) fn run(
    input: Input,
    cache: &mut Cache,
    stop: &AtomicBool,
    progress: &AtomicUsize,
) -> Result<Value> {
    if input.q.preset.rhythmic() {
        return super::rhythm::search(input, stop, progress);
    }
    if input.q.semantic.amount() > 0 {
        return super::semantic::run(input, cache, stop, progress);
    }
    acoustic(input, cache, stop, progress, false)
}
pub(super) fn acoustic(
    input: Input,
    cache: &mut Cache,
    stop: &AtomicBool,
    progress: &AtomicUsize,
    collect_all: bool,
) -> Result<Value> {
    let Input {
        q,
        inc,
        exc,
        source,
        offset,
        catalog,
        prefs,
    } = input;
    let derived = super::super::derived_tags::Filter::load(
        &prefs,
        &catalog,
        q.property_filter.as_deref().unwrap_or_default(),
    )?;
    let check = || {
        if stop.load(Ordering::Relaxed) {
            Err("Cancelled".to_string())
        } else {
            Ok(())
        }
    };
    check()?;
    let profile = std::env::var_os("FFRAMES_PROFILE_MATCH").is_some();
    let started = std::time::Instant::now();
    let mut verification = std::time::Duration::ZERO;
    let mut normalization = std::time::Duration::ZERO;
    let mut ranking = std::time::Duration::ZERO;
    let mut db = Connection::open_with_flags(
        q.slice_set.database(&prefs),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(err)?;
    if q.tag.is_some() {
        db.execute(
            "ATTACH DATABASE ? AS metadata",
            [prefs
                .join("audio-file-metadata.sqlite")
                .to_string_lossy()
                .as_ref()],
        )
        .map_err(err)?;
    }
    let db = db.transaction().map_err(err)?;
    let version = super::super::file_analysis::VERSION;
    let valid = |lib: &str, p: &str, st: &str| {
        catalog.get(lib).is_ok_and(|l| {
            catalog.owns(l, p)
                && l.file_stamps
                    .as_ref()
                    .and_then(|m| m.get(p))
                    .is_some_and(|s| serde_json::to_string(s).unwrap() == st)
        })
    };
    let sql = "SELECT slice,start,end,features,stamp FROM match_rows JOIN match_files USING(library,path) WHERE library=?1 AND path=?2 AND version=?3 AND ((?4 IS NULL AND slice=?5) OR (?4 IS NOT NULL AND slice>=0 AND start<=?4 AND end>?4)) LIMIT 1";
    let (slice, start, end, blob, stamp): (i64, f64, f64, Vec<u8>, String) = db
        .query_row(
            sql,
            params![
                source.library,
                source.path,
                version,
                offset,
                q.slice.map_or(-1, |i| i as i64)
            ],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(err)?
        .ok_or("Current analysis missing for reference file or hit")?;
    if !valid(&source.library, &source.path, &stamp) {
        return Err("Stale reference analysis".into());
    }
    let reference = Interval {
        source: source.clone(),
        slice: (slice >= 0).then_some(slice as usize),
        start,
        end,
    };
    let rv = unpack(&blob)?;
    let hits = q.hits.unwrap_or(slice >= 0);
    let mut rules = q.rules();
    rules.sort_by_key(|rule| !rule.required);
    for rule in &rules {
        if rule.direction != Direction::Range
            && rv[field(&rule.field).unwrap()]
                .iter()
                .any(|v| !v.is_finite())
        {
            return Err(format!(
                "Reference has no usable {} measurement",
                rule.field
            ));
        }
    }
    let mut missing = 0usize;
    let mut required_filtered = 0usize;
    let mut text_filtered = 0usize;
    let mut indexed_files = 0usize;
    let mut stats = Moments::default();
    let mut best: Vec<(f64, String, String, i64, Value)> = vec![];
    let mut matched = 0;
    let mut ready_rows = 0;
    let mut usable = 0;
    let mut files = 0;
    let mut ready_files = 0;
    let mut stale = 0;
    let mut failed = 0;
    let generation: i64 = db
        .query_row("SELECT n FROM match_generation", [], |r| r.get(0))
        .map_err(err)?;
    let cache_key =
        serde_json::to_string(&(&inc, &exc, hits, q.slice_set, version)).map_err(err)?;
    let ids: BTreeSet<_> = inc.iter().map(|s| s.library.as_str()).collect();
    let mut inv = [0.; DIM];
    // Coverage and normalization share the same catalog and SQLite read snapshot.
    // Never reuse query-specific filtering, scores, or audition availability.
    let reused = if let Some(saved) = &cache.entry
        && Arc::ptr_eq(&saved.catalog, &catalog)
        && saved.key == cache_key
        && saved.generation == generation
        && saved.database == q.slice_set.database(&prefs)
    {
        inv = saved.inv;
        ready_rows = saved.ready_rows;
        files = saved.files;
        ready_files = saved.ready_files;
        indexed_files = saved.indexed_files;
        stale = saved.stale;
        failed = saved.failed;
        true
    } else {
        false
    };
    let name = q.name.as_ref().map(|s| s.to_lowercase());
    let tag = q.tag.as_ref().map(|s| s.to_lowercase());
    // Paths in the catalog and the SQLite primary keys use the same byte order.
    // Merge overlapping includes so that a nested assignment cannot duplicate results.
    let mut windows = BTreeMap::new();
    for &id in &ids {
        let l = catalog.get(id)?;
        let mut spans = vec![];
        for root in inc.iter().filter(|root| root.library == id) {
            let (start, end) = if root.path.is_empty() {
                (0, l.files.len())
            } else {
                let lo = format!("{}/", root.path);
                let hi = format!("{}0", root.path);
                (
                    l.files.partition_point(|s| s < &lo),
                    l.files.partition_point(|s| s < &hi),
                )
            };
            if start < end {
                spans.push((start, end))
            }
        }
        spans.sort_unstable();
        let mut merged: Vec<(usize, usize)> = vec![];
        for (a, b) in spans {
            if let Some(last) = merged.last_mut()
                && a <= last.1
            {
                last.1 = last.1.max(b)
            } else {
                merged.push((a, b))
            }
        }
        if reused {
            windows.insert(id, merged);
            continue;
        }
        windows.insert(id, merged.clone());
        for (a, b) in merged {
            for (j, p) in l.files[a..b].iter().enumerate() {
                if j % 256 == 0 {
                    check()?
                }
                if included(&inc, &exc, id, p) && catalog.owns(l, p) {
                    files += 1
                }
            }
        }
    }
    let mut tag_stmt = if tag.is_some() {
        Some(db.prepare_cached("SELECT json_extract(data,'$.audio_file_metadata.tags') FROM metadata.records WHERE library=? AND path=? AND stamp=?").map_err(err)?)
    } else {
        None
    };
    let setup = started.elapsed();
    for pass in usize::from(reused)..2 {
        let phase = std::time::Instant::now();
        for &id in &ids {
            let l = catalog.get(id)?;
            for &(a, b) in &windows[id] {
                let lo = &l.files[a];
                let hi = &l.files[b - 1];
                let mut paths = db
                .prepare_cached("SELECT s.path,s.stamp,s.version,s.error,m.path IS NOT NULL FROM match_status s LEFT JOIN match_files m USING(library,path,stamp,version) WHERE s.library=? AND s.path BETWEEN ? AND ?")
                .map_err(err)?;
                if pass == 0 {
                    let status = std::time::Instant::now();
                    let mut rr = paths.query(params![id, lo, hi]).map_err(err)?;
                    while let Some(row) = rr.next().map_err(err)? {
                        check()?;
                        let p = row.get_ref(0).map_err(err)?.as_str().map_err(err)?;
                        if !included(&inc, &exc, id, p)
                            || l.files
                                .binary_search_by(|path| path.as_str().cmp(p))
                                .is_err()
                            || !catalog.owns(l, p)
                        {
                            continue;
                        }
                        let st = row.get_ref(1).map_err(err)?.as_str().map_err(err)?;
                        if !valid(id, p, st) || row.get::<_, i32>(2).map_err(err)? != version {
                            stale += 1
                        } else if row.get::<_, Option<String>>(3).map_err(err)?.is_some() {
                            failed += 1
                        } else {
                            indexed_files += usize::from(row.get::<_, bool>(4).map_err(err)?);
                            ready_files += 1
                        }
                    }
                    verification += status.elapsed();
                }

                let mut stmt=db.prepare_cached(if hits{"SELECT r.path,r.slice,r.start,r.end,r.features,m.stamp FROM match_rows r JOIN match_files m USING(library,path) WHERE r.library=? AND r.slice>=0 AND m.version=? AND r.path BETWEEN ? AND ?"}else{"SELECT r.path,r.slice,r.start,r.end,r.features,m.stamp FROM match_files m JOIN match_rows r ON r.library=m.library AND r.path=m.path AND r.slice=-1 WHERE m.library=? AND m.version=? AND m.path BETWEEN ? AND ?"}).map_err(err)?;
                let mut rr = stmt.query(params![id, version, lo, hi]).map_err(err)?;
                let mut last = String::new();
                let mut owned = false;
                let mut filter = true;
                while let Some(row) = rr.next().map_err(err)? {
                    let n = progress.fetch_add(1, Ordering::Relaxed);
                    if n % 128 == 0 {
                        check()?
                    }
                    let p = row.get_ref(0).map_err(err)?.as_str().map_err(err)?;
                    if p != last {
                        last.clear();
                        last.push_str(p);
                        let st = row.get_ref(5).map_err(err)?.as_str().map_err(err)?;
                        owned = included(&inc, &exc, id, p) && valid(id, p, st);
                        filter = name.as_ref().is_none_or(|q| p.to_lowercase().contains(q));
                        if owned
                            && pass == 1
                            && filter
                            && let (Some(s), Some(q)) = (&mut tag_stmt, &tag)
                        {
                            let tags: Option<String> = s
                                .query_row(params![id, p, st], |r| r.get(0))
                                .optional()
                                .map_err(err)?
                                .flatten();
                            filter = tags
                                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                                .and_then(|v| {
                                    v.as_object().map(|m| {
                                        m.values().any(|v| {
                                            v.as_str().is_some_and(|t| t.to_lowercase().contains(q))
                                        })
                                    })
                                })
                                .unwrap_or(false)
                        }
                    }
                    if !owned || pass == 1 && !derived.allows(id, p, row.get(1).map_err(err)?) {
                        continue;
                    }
                    let sample = profile && n % 256 == 0;
                    let stamp = sample.then(std::time::Instant::now);
                    let f = unpack(row.get_ref(4).map_err(err)?.as_blob().map_err(err)?)?;
                    if pass == 0 {
                        stats.add(&f);
                        if let Some(t) = stamp {
                            normalization += t.elapsed() * 256;
                        }
                        ready_rows += 1;
                        continue;
                    }

                    let ix: i64 = row.get(1).map_err(err)?;
                    if id == source.library && p == source.path && ix == slice {
                        continue;
                    }
                    if !filter {
                        text_filtered += 1;
                        continue;
                    }
                    let evaluated = evaluate(&rules, &rv, &f, &inv, false);
                    if let Some(t) = stamp {
                        ranking += t.elapsed() * 256;
                    }
                    if let Some((score, distance, _)) = evaluated {
                        usable += 1;
                        if q.radius.zip(distance).is_some_and(|(limit, d)| d > limit) {
                            continue;
                        }
                        matched += 1;
                        let pos = if collect_all {
                            best.len()
                        } else {
                            best.partition_point(|(s, l, p2, i, _)| {
                                *s > score
                                    || *s == score && (l.as_str(), p2.as_str(), *i) < (id, p, ix)
                            })
                        };
                        if !collect_all && pos >= q.k {
                            continue;
                        }
                        let interval = Interval {
                            source: Source {
                                library: id.into(),
                                path: p.into(),
                            },
                            slice: (ix >= 0).then_some(ix as usize),
                            start: row.get(2).map_err(err)?,
                            end: row.get(3).map_err(err)?,
                        };
                        best.insert(pos,(score,id.into(),p.into(),ix,json!({"interval":interval,"source_stamp":row.get::<_,String>(5).map_err(err)?,"score":score,"distance":distance,"contributions":evaluate(&rules,&rv,&f,&inv,true).unwrap().2})));
                        if !collect_all {
                            best.truncate(q.k);
                        }
                    } else if rules.iter().any(|rule| {
                        f[field(&rule.field).unwrap()]
                            .iter()
                            .any(|v| !v.is_finite())
                    }) {
                        missing += 1;
                    } else {
                        required_filtered += 1;
                    }
                }
            }
        }
        if profile {
            eprintln!(
                "match setup={setup:?} pass={pass} elapsed={:?} coverage={verification:?} estimated_normalization={normalization:?} estimated_score={ranking:?}",
                phase.elapsed()
            );
        }
        if pass == 0 && !reused {
            inv = stats.inv();
            check()?;
            cache.entry = Some(Scaling {
                database: q.slice_set.database(&prefs),
                catalog: catalog.clone(),
                key: cache_key.clone(),
                generation,
                inv,
                ready_rows,
                files,
                ready_files,
                indexed_files,
                stale,
                failed,
            });
        }
    }
    check()?;
    let results: Vec<_> = best
        .into_iter()
        .map(|(_, _, _, _, mut v)| {
            let i = &v["interval"]["source"];
            v["audition_available"] = json!(
                catalog
                    .indexed_path(&Source {
                        library: i["library"].as_str().unwrap().into(),
                        path: i["path"].as_str().unwrap().into()
                    })
                    .is_ok()
            );
            v
        })
        .collect();
    Ok(
        json!({"status":"complete","query":q,"criteria":rules,"reference":reference,"reference_stamp":stamp,"analysis_version":version,"reused_scaling":reused,"results":results,"evidence_used":{"measurements":!rules.is_empty(),"metadata":tag.is_some(),"names":name.is_some()},"coverage":{"eligible_files":files,"indexed_files":indexed_files,"pending_index_files":ready_files-indexed_files,"missing_measurement_rows":missing,"required_filter_rejections":required_filtered,"text_filter_rejections":text_filtered,"radius_rejections":usable-matched,"ready_files":ready_files,"stale_files":stale,"failed_files":failed,"pending_files":files-ready_files-stale-failed,"ready_rows":ready_rows,"passed_criteria":usable,"matched":matched}}),
    )
}

/// Score only the candidates already authorized by Roll, using the normal Similar preset.
pub(super) fn character_scores<'a>(
    prefs: &std::path::Path,
    catalog: &Catalog,
    origin: Option<&Source>,
    project_file: &std::path::Path,
    candidates: Vec<&'a Source>,
    cache: &super::super::roll_cache::Snapshot,
    need: &dyn Fn(super::super::library::RollFilter) -> String,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<(&'a Source, f64)>> {
    let mut db = Connection::open_with_flags(
        prefs.join("audio-file-analysis.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(err)?;
    let transaction = db.transaction().map_err(err)?;
    let mut lookup = transaction.prepare_cached("SELECT r.features FROM match_files m JOIN match_rows r USING(library,path) WHERE m.library=? AND m.path=? AND m.version=? AND m.stamp=? AND r.slice=-1").map_err(err)?;
    let mut vector = |s: &Source| -> Result<Option<[f64; DIM]>> {
        use super::super::roll_cache::Measurement;
        let Some(key) = cache.key(catalog, s, "character") else {
            return Ok(None);
        };
        if let Some(Measurement::Character(v)) = cache.get(key) {
            return unpack(&v).map(Some);
        }
        let lib = catalog.get(&s.library)?;
        let Some(stamp) = lib.file_stamps.as_ref().and_then(|m| m.get(&s.path)) else {
            return Ok(None);
        };
        let blob: Option<Vec<u8>> = lookup
            .query_row(
                params![
                    s.library,
                    s.path,
                    super::super::file_analysis::VERSION,
                    serde_json::to_string(stamp).map_err(err)?
                ],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        if let Some(blob) = blob {
            let features = unpack(&blob)?;
            cache.put(key, Measurement::Character(blob.into()));
            Ok(Some(features))
        } else {
            Ok(None)
        }
    };
    let reference = match origin
        .filter(|s| catalog.get(&s.library).is_ok())
        .map(&mut vector)
        .transpose()?
        .flatten()
    {
        Some(v) => v,
        None => index::feature_values(
            &super::super::roll_analysis::character(prefs, project_file)
                .ok_or_else(|| need(super::super::library::RollFilter::Character))?,
        ),
    };
    let rules = Preset::Similar.rules();
    let usable = |v: &[f64; DIM]| {
        rules
            .iter()
            .all(|rule| v[field(&rule.field).unwrap()].iter().all(|x| x.is_finite()))
    };
    if !usable(&reference) {
        return Err("Source has insufficient audio analysis for Character".into());
    }
    let mut stats = Moments::default();
    stats.add(&reference);
    let mut measured = Vec::new();
    for source in candidates {
        if cancelled() {
            return Err("Roll cancelled".into());
        }
        if let Some(v) = vector(source)?
            && usable(&v)
        {
            stats.add(&v);
            measured.push((source, v));
        }
    }
    if measured.is_empty() {
        return Err("No analyzed alternatives in the Roll source".into());
    }
    let scale = stats.inv();
    let mut scores: Vec<_> = measured
        .into_iter()
        .filter_map(|(source, v)| {
            evaluate(&rules, &reference, &v, &scale, false).map(|(score, _, _)| (source, score))
        })
        .collect();
    scores.sort_by(|a, b| b.1.total_cmp(&a.1));
    Ok(scores)
}
