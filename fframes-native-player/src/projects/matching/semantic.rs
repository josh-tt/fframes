use super::super::{
    library::included,
    semantic::{blend, catalog_stamp, check_current},
};
use super::{
    search::{Cache, Input, Interval},
    *,
};
use fframes_embeddings::{Encoder, combined, cosine, storage::Store};
use rusqlite::OptionalExtension;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub(super) fn run(
    input: Input,
    cache: &mut Cache,
    stop: &AtomicBool,
    progress: &AtomicUsize,
) -> Result<Value> {
    query(input, cache, stop, progress).map_err(|e| e.to_string())
}

fn query(
    input: Input,
    cache: &mut Cache,
    stop: &AtomicBool,
    progress: &AtomicUsize,
) -> fframes_embeddings::Result<Value> {
    let q = &input.q;
    let _priority = super::super::semantic::Interactive::begin();
    let store = Store::reader(&input.prefs)?;
    let mut reference = Value::Null;
    let mut vector = None;
    let mut stamp = None;
    if !input.source.library.is_empty() {
        let src = &input.source;
        let st = catalog_stamp(&input.catalog, src).ok_or("Refresh the reference library")?;
        let current = input.catalog.indexed_path(src)?;
        if !check_current(&input.catalog, src, &current) {
            return Err("Reference changed; refresh its library".into());
        }
        let row=store.rows(&src.library,&src.path,&st,q.slice.is_some() || q.source_hit)?.into_iter().find(|r|{
            if let Some(t)=input.offset{let i=(t*48000.) as usize;r.start<=i && i<r.end}
            else{r.slice==q.slice.map_or(-1,|s|s as i64)}
        }).ok_or("Reference has no current semantic embedding. Index its library and requested hits.")?;
        reference = json!(Interval {
            source: src.clone(),
            slice: usize::try_from(row.slice).ok(),
            start: row.start as f64 / 48000.,
            end: row.end as f64 / 48000.
        });
        stamp = Some(st);
        vector = Some(row.vector);
    }
    if !q.semantic.description.trim().is_empty() {
        if !fframes_embeddings::pack::installed(&input.prefs) {
            cache.text_encoder = None;
            return Err("Install the semantic model pack first".into());
        }
        if cache
            .text_encoder
            .as_ref()
            .is_none_or(|(p, _)| p != &input.prefs)
        {
            cache.text_encoder = Some((input.prefs.clone(), Encoder::open(&input.prefs)?));
        }
        let text = cache
            .text_encoder
            .as_mut()
            .unwrap()
            .1
            .text(&q.semantic.description)?;
        vector = Some(match vector {
            Some(a) => combined(&a, &text)?,
            None => text,
        });
    }
    let vector = vector.ok_or("Choose a reference or enter a description")?;
    let hits = q.hits.unwrap_or(!reference["slice"].is_null());
    let ranges = q
        .rules()
        .into_iter()
        .filter(|r| q.text_only() && r.required)
        .collect::<Vec<_>>();
    let range_db = if ranges.is_empty() {
        None
    } else {
        readonly(&input.prefs, "audio-file-analysis.sqlite")?
    };
    let acoustic = !q.text_only()
        && (q.semantic.amount() < 100 && q.use_analysis
            || q.radius.is_some()
            || q.rules().iter().any(|r| r.required));
    let mut acoustic_rows = BTreeMap::new();
    if acoustic {
        let mut req = input.clone();
        req.q.semantic.enabled = false;
        req.q.property_filter = None;
        if q.semantic.amount() == 100 && q.radius.is_none() {
            req.q.criteria = Some(q.rules().into_iter().filter(|r| r.required).collect());
        }
        let result = super::search::acoustic(req, cache, stop, progress, true)?;
        for v in result["results"].as_array().into_iter().flatten() {
            let i: Interval = serde_json::from_value(v["interval"].clone())?;
            acoustic_rows.insert((i.source, i.slice), v.clone());
        }
    }
    let derived = super::super::derived_tags::Filter::load(
        &input.prefs,
        &input.catalog,
        q.property_filter.as_deref().unwrap_or_default(),
    )?;
    let grammar = q
        .property_filter
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(super::super::library_filters::Query::parse)
        .transpose()?;
    let sources = if grammar.is_some() && q.use_metadata {
        Some(super::super::metadata_sources::Store::load(&input.prefs)?)
    } else {
        None
    };
    let analysis = if grammar.is_some() && q.use_analysis {
        readonly(&input.prefs, "audio-file-analysis.sqlite")?
    } else {
        None
    };
    let properties = if grammar.is_some() && q.use_metadata {
        readonly(&input.prefs, "audio-file-metadata.sqlite")?
    } else {
        None
    };
    let meta = if q.tag.is_some() {
        Some(rusqlite::Connection::open_with_flags(
            input.prefs.join("audio-file-metadata.sqlite"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?)
    } else {
        None
    };
    let mut rows = Vec::new();
    let mut scores = Vec::new();
    let mut eligible = 0;
    let mut indexed = 0;
    let mut matched = 0;
    let purely_semantic = !acoustic || q.semantic.amount() == 100;
    let mut best_scores = Vec::<f64>::new();
    for lib in &input.catalog.libraries {
        if !input.inc.iter().any(|s| s.library == lib.id) {
            continue;
        }
        for path in &lib.files {
            if stop.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            if !derived.file(&lib.id, path, hits)
                || !included(&input.inc, &input.exc, &lib.id, path)
                || !input.catalog.owns(lib, path)
                || q.name
                    .as_ref()
                    .is_some_and(|s| !path.to_lowercase().contains(&s.to_lowercase()))
            {
                continue;
            }
            let src = Source {
                library: lib.id.clone(),
                path: path.clone(),
            };
            let Some(st) = catalog_stamp(&input.catalog, &src) else {
                continue;
            };
            if let (Some(meta), Some(tag)) = (&meta, &q.tag) {
                let v:Option<String>=meta.query_row("SELECT json_extract(data,'$.audio_file_metadata.tags') FROM records WHERE library=? AND path=? AND stamp=?",rusqlite::params![lib.id,path,st],|r|r.get(0)).optional()?.flatten();
                let tags: Value = serde_json::from_str(v.as_deref().unwrap_or("null"))?;
                if !tags.as_object().is_some_and(|m| {
                    m.values().any(|v| {
                        v.as_str()
                            .is_some_and(|v| v.to_lowercase().contains(&tag.to_lowercase()))
                    })
                }) {
                    continue;
                }
            }
            let mut wanted_hit = None;
            if let Some(g) = &grammar {
                let m = record(
                    properties.as_ref(),
                    &src,
                    &st,
                    super::super::file_metadata::READER_VERSION,
                )?;
                let mut a = record(
                    analysis.as_ref(),
                    &src,
                    &st,
                    super::super::file_analysis::VERSION,
                )?;
                if let (Some(r), Some(db)) = (&mut a, analysis.as_ref())
                    && let Some(v) = &r.analysis
                {
                    r.nearest_midi_note = v["families"]["pitch"]["median_voiced_pitch_hz"]
                        .as_f64()
                        .and_then(super::super::note::midi);
                    let key = super::super::key_estimate::read(db, &src.library, &src.path, &st)?;
                    r.filter_facts =
                        super::super::library_filters::Facts::from_analysis_and_key(v, &key);
                }
                let Some(hit) = g.evaluate_sources(
                    if q.use_names { path } else { "" },
                    m.as_ref(),
                    a.as_ref(),
                    sources
                        .as_ref()
                        .and_then(|s| s.get(&src.library, &src.path)),
                ) else {
                    continue;
                };
                wanted_hit = hit;
            }
            eligible += 1;
            let data = store.rows(&lib.id, path, &st, hits)?;
            if data.is_empty() {
                continue;
            }
            let Ok(real) = input.catalog.indexed_path(&src) else {
                continue;
            };
            if !check_current(&input.catalog, &src, &real) {
                continue;
            }
            indexed += 1;
            for r in data {
                if !derived.allows(&lib.id, path, r.slice) {
                    continue;
                }
                let slice = usize::try_from(r.slice).ok();
                if hits && wanted_hit.is_some() && wanted_hit != slice {
                    continue;
                }
                if src == input.source && reference["slice"] == json!(slice) {
                    continue;
                }
                if !ranges.is_empty() {
                    let Some(db) = range_db.as_ref() else {
                        continue;
                    };
                    let raw:Option<Vec<u8>>=db.prepare_cached("SELECT features FROM match_rows JOIN match_files USING(library,path) WHERE library=? AND path=? AND version=? AND stamp=? AND slice=?")?.query_row(rusqlite::params![src.library,src.path,super::super::file_analysis::VERSION,st,r.slice],|row|row.get(0)).optional()?;
                    let Some(raw) = raw else {
                        continue;
                    };
                    let features = super::index::unpack(&raw)?;
                    if !ranges.iter().all(|r| {
                        super::index::field(&r.field).is_some_and(|f| {
                            (r.min.unwrap()..=r.max.unwrap()).contains(&features[f.start])
                        })
                    }) {
                        continue;
                    }
                }
                let orig = acoustic_rows.remove(&(src.clone(), slice));
                if acoustic && orig.is_none() {
                    continue;
                }
                let a = orig
                    .as_ref()
                    .and_then(|v| v["score"].as_f64())
                    .unwrap_or(0.);
                let s = f64::from(cosine(&vector, &r.vector));
                matched += 1;
                let place = if purely_semantic {
                    let ix = best_scores.partition_point(|&other| other >= s);
                    if ix >= q.k {
                        continue;
                    }
                    Some(ix)
                } else {
                    None
                };
                let mut result=orig.unwrap_or_else(||json!({"interval":Interval{source:src.clone(),slice,start:r.start as f64/48000.,end:r.end as f64/48000.},"source_stamp":st,"audition_available":true}));
                result["semantic_score"] = json!(s);
                result["acoustic_score"] = if acoustic { json!(a) } else { Value::Null };
                if let Some(ix) = place {
                    result["score"] = json!((1. + s) * 0.5);
                    best_scores.insert(ix, s);
                    rows.insert(ix, result);
                    best_scores.truncate(q.k);
                    rows.truncate(q.k);
                } else {
                    scores.push((a, s));
                    rows.push(result);
                }
                progress.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    let ranked = blend(&scores, if acoustic { q.semantic.amount() } else { 100 });
    for (r, s) in rows.iter_mut().zip(ranked) {
        r["score"] = json!(s);
    }
    rows.sort_by(|a, b| {
        b["score"]
            .as_f64()
            .unwrap()
            .total_cmp(&a["score"].as_f64().unwrap())
    });
    rows.truncate(q.k);
    Ok(
        json!({"status":"complete","reference":reference,"reference_stamp":stamp,"query":q,"criteria":q.rules(),"results":rows,"coverage":{"matched":matched,"shortfall":q.k.saturating_sub(matched),"eligible_files":eligible,"indexed_files":indexed,"pending_files":eligible-indexed},"evidence_used":{"semantic":true,"measurements":acoustic}}),
    )
}

fn readonly(
    p: &std::path::Path,
    name: &str,
) -> fframes_embeddings::Result<Option<rusqlite::Connection>> {
    let path = p.join(name);
    if !path.is_file() {
        return Ok(None);
    }
    Ok(Some(rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?))
}
fn record(
    db: Option<&rusqlite::Connection>,
    src: &Source,
    st: &str,
    version: i32,
) -> fframes_embeddings::Result<Option<super::super::file_metadata::Record>> {
    let Some(db) = db else {
        return Ok(None);
    };
    let raw: Option<String> = db
        .prepare_cached(
            "SELECT data FROM records WHERE library=? AND path=? AND stamp=? AND version=?",
        )?
        .query_row(rusqlite::params![src.library, src.path, st, version], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(raw.map(|v| serde_json::from_str(&v)).transpose()?)
}
