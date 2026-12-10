//! Store rebuildable per-sample features in the analysis database and assemble search
//! and project views from those features, authored metadata and cached measurements.
use super::{
    Workspace,
    document::Result,
    library::{Catalog, Source},
    matching, roll_filters,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) fn open(w: &Workspace) -> Option<Connection> {
    let db = matching::rhythm::open(&w.prefs).ok()?;
    db.busy_timeout(std::time::Duration::ZERO).ok()?;
    Some(db)
}

pub(super) fn attach(
    w: &Workspace,
    db: Option<&Connection>,
    s: &Source,
    row: &mut Value,
    limit: Option<&mut usize>,
) {
    let project = limit.is_none();
    let mut measurements = json!({});
    let mut derived = db
        .and_then(|db| cached(db, &w.catalog, s))
        .unwrap_or_else(|| {
            let mut out = names(&w.catalog, s);
            if let Some(db) = db {
                let _ = matching::rhythm::derive(db, &w.catalog, s, &mut out);
            }
            out
        });
    if let Ok(lib) = w.catalog.get(&s.library)
        && let Some(record) = w.metadata.get(lib, &s.path)
    {
        if derived["rhythm"].is_null()
            && let Some(bpm) = super::library_filters::beat_count_bpm(record)
        {
            derived["bpm"] = json!(bpm);
            derived["tempo_source"] = json!("embedded beat count");
        }
        if let Some(props) = &record.audio_file_properties {
            if project {
                row["file_properties"] = json!(props);
            }
            if let Some(seconds) = props.duration_seconds {
                measurements["duration_seconds"] = json!(seconds);
            }
        }
        if let Some(m) = &record.audio_file_metadata {
            let mut meta = json!({});
            for (k, v) in &m.tags {
                if project
                    || matches!(
                        k.as_str(),
                        "genre"
                            | "musical_key"
                            | "bpm"
                            | "instrument"
                            | "category"
                            | "keywords"
                            | "loop_type"
                            | "key"
                            | "style"
                            | "mood"
                    )
                {
                    meta[k] = json!(
                        v.chars()
                            .take(if project { 512 } else { 128 })
                            .collect::<String>()
                    );
                }
            }
            if let Some(apple) = &m.apple {
                if !apple.loop_properties.is_empty() {
                    meta["loop_properties"] = json!(apple.loop_properties);
                }
                if !apple.descriptors.is_empty() {
                    meta["descriptors"] = json!(apple.descriptors);
                }
                for (group, tags) in &apple.tag_groups {
                    meta["tag_groups"][group] =
                        json!(tags.iter().map(|t| &t.label).collect::<Vec<_>>());
                }
            }
            if meta != json!({}) {
                row["metadata"] = meta;
            }
        }
    }
    if project && let Some(extra) = w.enrichment.get(&s.library, &s.path) {
        row["additional_metadata"] = json!(extra);
    }
    if let Some(db) = db {
        matching::rhythm::measurements(db, &w.catalog, s, &mut measurements, project);
    }
    if let Some(left) = limit {
        if let Some(obj) = derived.as_object_mut() {
            obj.remove("key_confidence_margin");
        }
        if let Some(r) = derived.get_mut("rhythm").and_then(Value::as_object_mut)
            && r.contains_key("band_accents")
        {
            if *left == 0 {
                r.remove("band_accents");
            } else {
                *left -= 1;
            }
        }
    }
    if measurements != json!({}) {
        row["measurements"] = measurements;
    }
    if derived != json!({}) {
        row["derived"] = derived;
    }
}

/// A processed asset must never inherit measurements of its unprocessed parent.
pub(super) fn render(data: &Value, row: &mut Value) {
    let families = &data["audio_file_analysis"]["families"];
    for family in ["level", "pitch", "timbre", "timing"] {
        if let Some(fields) = families[family].as_object() {
            for (k, v) in fields {
                if v.is_number() || v.is_string() {
                    row["measurements"][k] = v.clone();
                }
            }
        }
    }
    if let Some(key) = data["musical_estimate"]["likely_musical_key"].as_str() {
        row["derived"]["estimated_key"] = json!(key);
    }
}

/// Derived records are disposable. Bump the revision for a change to the calculations.
const REVISION: i32 = 1;
pub(super) type Names = HashMap<String, Arc<HashMap<String, (Option<String>, Option<String>)>>>;

pub(super) fn init(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS derived_features(
        library TEXT NOT NULL,path TEXT NOT NULL,stamp TEXT NOT NULL,root TEXT NOT NULL,
        data TEXT NOT NULL,steps BLOB NOT NULL,PRIMARY KEY(library,path)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS derived_revision(revision INTEGER,analysis INTEGER,metadata INTEGER,estimator INTEGER);
        CREATE TRIGGER IF NOT EXISTS retire_derived AFTER DELETE ON records BEGIN
          DELETE FROM derived_features WHERE library=OLD.library AND path=OLD.path; END;
        CREATE TRIGGER IF NOT EXISTS replace_derived BEFORE INSERT ON records BEGIN
          DELETE FROM derived_features WHERE library=NEW.library AND path=NEW.path; END;
        CREATE TRIGGER IF NOT EXISTS reset_derived AFTER DELETE ON rhythm_timing BEGIN
          DELETE FROM derived_features WHERE library=OLD.library AND path=OLD.path; END;
        CREATE TRIGGER IF NOT EXISTS retime_derived AFTER INSERT ON rhythm_timing BEGIN
          DELETE FROM derived_features WHERE library=NEW.library AND path=NEW.path; END;
        CREATE TRIGGER IF NOT EXISTS reindex_derived AFTER INSERT ON rhythm_index BEGIN
          DELETE FROM derived_features WHERE library=NEW.library AND path=NEW.path; END;")?;
    let version = [
        REVISION,
        super::file_analysis::VERSION,
        super::file_metadata::READER_VERSION,
        super::key_estimate::VERSION,
    ];
    let tx = db.unchecked_transaction()?;
    if !tx.prepare("SELECT 1 FROM derived_revision WHERE revision=? AND analysis=? AND metadata=? AND estimator=?")?.exists(version)?{
        tx.execute_batch("DELETE FROM derived_features; DELETE FROM derived_revision;")?;
        tx.execute("INSERT INTO derived_revision VALUES(?,?,?,?)",version)?;
    }
    tx.commit()
}

fn names(c: &Catalog, s: &Source) -> Value {
    let mut out = json!({});
    if let Some(f) = roll_filters::family(&s.path) {
        out["family"] = json!(f);
    }
    if let Some(f) = roll_filters::folder_name(c, s) {
        out["folder_name"] = json!(f);
    }
    out
}

fn root<'a>(c: &'a Catalog, s: &Source) -> Option<&'a str> {
    if s.path.contains('/') {
        Some("")
    } else {
        c.get(&s.library).ok()?.root.to_str()
    }
}

pub(super) fn cached(db: &Connection, c: &Catalog, s: &Source) -> Option<Value> {
    let st = matching::rhythm::stamp(c, s)?;
    let data: String = db
        .prepare_cached(
            "SELECT data FROM derived_features WHERE library=? AND path=? AND stamp=? AND root=?",
        )
        .ok()?
        .query_row(params![s.library, s.path, st, root(c, s)?], |r| r.get(0))
        .ok()?;
    let mut row = serde_json::from_str(&data).ok()?;
    matching::rhythm::attach_feel(db, c, s, &mut row);
    Some(row)
}

pub(super) fn steps(db: &Connection, c: &Catalog, s: &Source) -> Option<Vec<u8>> {
    let st = matching::rhythm::stamp(c, s)?;
    db.prepare_cached("SELECT steps FROM derived_features WHERE library=? AND path=? AND stamp=?")
        .ok()?
        .query_row(params![s.library, s.path, st], |r| r.get(0))
        .ok()
}

pub(super) fn store(db: &Connection, c: &Catalog, s: &Source, st: &str) -> Result<()> {
    let mut out = names(c, s);
    let steps = matching::rhythm::derive(db, c, s, &mut out)?;
    db.prepare_cached("INSERT OR REPLACE INTO derived_features VALUES(?,?,?,?,?,?)")
        .and_then(|mut q| {
            q.execute(params![
                s.library,
                s.path,
                st,
                root(c, s).unwrap_or_default(),
                out.to_string(),
                steps
            ])
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Run after both upstream workers finish. Use bounded transactions so playback and
/// corrections can interrupt a large backfill. No source files are opened here.
pub(super) fn warm(
    prefs: &Path,
    c: &Catalog,
    lib: &str,
    stop: &AtomicBool,
    busy: &AtomicBool,
    held: &AtomicBool,
    paused: &AtomicBool,
) -> Result<Names> {
    let l = c.get(lib)?;
    let err = |e: rusqlite::Error| e.to_string();
    let db = Connection::open(prefs.join("audio-file-analysis.sqlite")).map_err(err)?;
    db.execute(
        "ATTACH DATABASE ? AS meta",
        [prefs.join("audio-file-metadata.sqlite").to_string_lossy()],
    )
    .map_err(err)?;
    let mut map = HashMap::new();
    let mut missing = Vec::new();
    for path in &l.files {
        if !super::index_control::wait(paused, stop) {
            return Err("Cancelled".into());
        }
        if !c.owns(l, path) {
            continue;
        }
        let s = Source {
            library: lib.into(),
            path: path.clone(),
        };
        let Some(st) = matching::rhythm::stamp(c, &s) else {
            continue;
        };
        let pair=db.prepare_cached("SELECT json_extract(data,'$.family'),json_extract(data,'$.folder_name') FROM derived_features WHERE library=? AND path=? AND stamp=? AND root=?").map_err(err)?
            .query_row(params![lib,path,st,root(c,&s)],|r|Ok((r.get(0)?,r.get(1)?)));
        match pair {
            Ok(v) => {
                map.insert(path.clone(), v);
            }
            Err(rusqlite::Error::QueryReturnedNoRows) => missing.push((s, st)),
            Err(e) => return Err(err(e)),
        }
    }
    for chunk in missing.chunks(32) {
        if c.held(lib, super::index_control::Group::Analysis)
            || !super::index_control::wait(paused, stop)
            || held.load(Ordering::Acquire)
        {
            break;
        }
        super::file_metadata::pace(busy, stop);
        let tx = db.unchecked_transaction().map_err(err)?;
        for (s, st) in chunk {
            if stop.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            store(&tx, c, s, st)?;
            map.insert(
                s.path.clone(),
                (
                    roll_filters::family(&s.path),
                    roll_filters::folder_name(c, s),
                ),
            );
        }
        tx.commit().map_err(err)?;
    }
    Ok(HashMap::from([(lib.to_owned(), Arc::new(map))]))
}

/// Keep the indexed analysis intact and project only requested fields into the reply.
pub(super) fn include(row: &mut Value, mut extra: Value, details: bool, rhythm: bool) {
    if !details {
        if rhythm && !extra["derived"]["rhythm"].is_null() {
            row["derived"]["rhythm"] = extra["derived"]["rhythm"].take();
        }
        return;
    }
    if !rhythm && let Some(d) = extra.get_mut("derived").and_then(Value::as_object_mut) {
        d.remove("rhythm");
    }
    if let Value::Object(fields) = extra {
        row.as_object_mut().unwrap().extend(fields);
    }
}
