//! Index tempo-independent RMS bytes. Timing edits only re-bin the compact envelope.
use super::super::library::{Catalog, included};
use super::{search::Input, *};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
const VERSION: i32 = 1;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub(in crate::projects) fn init(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS rhythm_index(library TEXT,path TEXT,stamp TEXT,version INTEGER,seconds REAL,envelope BLOB,PRIMARY KEY(library,path)) WITHOUT ROWID;
 CREATE TABLE IF NOT EXISTS rhythm_timing(library TEXT,path TEXT,stamp TEXT,bpm REAL,origin REAL,PRIMARY KEY(library,path));
 CREATE TRIGGER IF NOT EXISTS drop_pattern AFTER DELETE ON rhythm_profiles BEGIN DELETE FROM rhythm_index WHERE library=OLD.library AND path=CAST(OLD.path AS TEXT); END;")
}
pub(in crate::projects) fn index(
    db: &Connection,
    lib: &str,
    key: &[u8],
    stamp: &str,
    p: &super::super::rhythm::Profile,
) -> rusqlite::Result<()> {
    let envelope = p.envelope();
    db.execute(
        "INSERT OR REPLACE INTO rhythm_index VALUES(?,CAST(? AS TEXT),?,?,?,?)",
        params![lib, key, stamp, VERSION, p.seconds(), envelope],
    )?;
    Ok(())
}
pub(in crate::projects) fn indexed(
    db: &Connection,
    lib: &str,
    key: &[u8],
    stamp: &str,
) -> Result<bool> {
    db.prepare_cached("SELECT 1 FROM rhythm_index WHERE library=? AND path=CAST(? AS TEXT) AND stamp=? AND version=?").and_then(|mut q|q.exists(params![lib,key,stamp,VERSION])).map_err(err)
}
#[derive(Debug, Serialize)]
struct Pattern {
    bpm: f64,
    origin: f64,
    seconds: f64,
    tempo_source: &'static str,
    alignment: &'static str,
    steps: Vec<u8>,
}
fn filename(path: &str) -> Option<f64> {
    let name = path.rsplit('/').next()?.to_ascii_lowercase();
    let mut found = None;
    // Construction kits commonly use Kick[174]. Only treat bare bracketed
    // numbers as tempo in a loop folder, never as a general sample number.
    if path
        .split('/')
        .any(|part| part.eq_ignore_ascii_case("loops"))
    {
        for part in name.split('[').skip(1) {
            if let Some((n, _)) = part.split_once(']')
                && let Ok(bpm) = n.parse::<f64>()
                && (20.0..=400.0).contains(&bpm)
            {
                if found.is_some_and(|old| old != bpm) {
                    return None;
                }
                found = Some(bpm);
            }
        }
    }
    for (i, _) in name.match_indices("bpm") {
        if name[i + 3..].starts_with(char::is_alphabetic) {
            continue;
        }
        let prefix = name[..i].trim_end_matches([' ', '_', '-']);
        let number = prefix
            .rsplit(|c: char| !c.is_ascii_digit() && c != '.')
            .next()?
            .parse::<f64>()
            .ok()?;
        if found.is_some_and(|n| n != number) {
            return None;
        }
        found = Some(number);
    }
    found
}
fn pattern(
    path: &str,
    seconds: f64,
    x: &[u8],
    meta: &Value,
    manual: Option<(f64, f64)>,
    use_names: bool,
) -> std::result::Result<Pattern, &'static str> {
    let (bpm, origin, tempo_source) = loop_tempo(path, seconds, meta, manual, use_names)?;
    if x.is_empty() {
        return Err("silent");
    }
    let n = (seconds * bpm / 240.).round() as usize * 16;
    let mut energy = vec![0f64; n.min(256)];
    for (i, &v) in x.iter().enumerate() {
        let step = step_index(i, bpm, origin, n);
        if step < energy.len() {
            energy[step] += f64::from(v).powi(2)
        }
    }
    let peak = energy.iter().copied().fold(0., f64::max);
    let floor = energy.iter().copied().fold(peak, f64::min);
    if peak < 1. || floor > 0.92 * peak {
        return Err("no clear accents");
    }
    let steps: Vec<_> = energy
        .iter()
        .map(|e| (((e - floor) / (peak - floor)).sqrt() * 100.).round() as u8)
        .collect();
    if steps.iter().filter(|&&s| s >= 25).count() < 2 {
        return Err("too few accents");
    }
    Ok(Pattern {
        bpm,
        origin,
        seconds,
        tempo_source,
        alignment: if manual.is_some() {
            "corrected"
        } else {
            "inferred at file start"
        },
        steps,
    })
}
fn score(a: &Pattern, b: &Pattern, gaps: bool) -> f64 {
    score_steps(&a.steps, &b.steps, gaps)
}
fn score_steps(a: &[u8], b: &[u8], gaps: bool) -> f64 {
    let (m, n) = (a.len(), b.len());
    let len = (1..=16)
        .map(|v| v * 16)
        .find(|l| l % m == 0 && l % n == 0)
        .unwrap_or(256);
    let (mut dot, mut aa, mut bb, mut gap, mut gg) = (0., 0., 0., 0., 0.);
    for i in 0..len {
        let x = a[i % m] as f64 / 100.;
        let y = b[i % n] as f64 / 100.;
        dot += x * y;
        aa += x * x;
        bb += y * y;
        gap += (1. - x) * y;
        gg += (1. - x).powi(2)
    }
    let overlap = dot / (aa * bb).sqrt();
    if gaps {
        (gap / (gg * bb).sqrt().max(1e-9) * (1. - overlap)).clamp(0., 1.)
    } else {
        overlap.clamp(0., 1.)
    }
}
pub(in crate::projects) fn open(p: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        p.join("audio-file-analysis.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(err)?;
    db.execute(
        "ATTACH DATABASE ? AS meta",
        [p.join("audio-file-metadata.sqlite").to_string_lossy()],
    )
    .map_err(err)?;
    db.execute_batch("BEGIN").map_err(err)?;
    Ok(db)
}
pub(in crate::projects) fn stamp(c: &Catalog, s: &Source) -> Option<String> {
    Some(json!(c.get(&s.library).ok()?.file_stamps.as_ref()?.get(&s.path)?).to_string())
}
fn read(
    db: &Connection,
    c: &Catalog,
    s: &Source,
    q: Option<&Query>,
) -> Result<std::result::Result<(Pattern, String), String>> {
    let Some(st) = stamp(c, s) else {
        return Ok(Err("pending".into()));
    };
    let mut sql=db.prepare_cached("SELECT i.seconds,i.envelope,t.bpm,t.origin,m.data FROM rhythm_index i LEFT JOIN rhythm_timing t USING(library,path,stamp) LEFT JOIN meta.records m USING(library,path,stamp) WHERE i.library=? AND i.path=? AND i.stamp=? AND i.version=?").map_err(err)?;
    let row = sql
        .query_row(params![s.library, s.path, st, VERSION], |r| {
            Ok((
                r.get(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, Option<f64>>(2)?.zip(r.get(3)?),
                r.get::<_, Option<String>>(4)?,
            ))
        })
        .optional()
        .map_err(err)?;
    let Some((seconds, x, manual, data)) = row else {
        let failed=db.prepare_cached("SELECT 1 FROM match_status WHERE library=? AND path=? AND stamp=? AND error IS NOT NULL").and_then(|mut stmt|stmt.exists(params![s.library,s.path,st])).map_err(err)?;
        return Ok(Err(
            if failed { "analysis failed" } else { "pending" }.into()
        ));
    };
    let meta = if q.is_none_or(|q| q.use_metadata) {
        data.as_deref()
            .and_then(|d| serde_json::from_str::<Value>(d).ok())
            .unwrap_or_default()
    } else {
        Value::Null
    };
    let meta = &meta["audio_file_metadata"];
    if q.and_then(|q| q.tag.as_ref()).is_some_and(|t| {
        !meta["tags"]
            .to_string()
            .to_lowercase()
            .contains(&t.to_lowercase())
    }) {
        return Ok(Err("tag".into()));
    }
    Ok(pattern(
        &s.path,
        seconds,
        &x,
        meta,
        manual,
        q.is_none_or(|q| q.use_names),
    )
    .map(|p| (p, st))
    .map_err(err))
}
fn step_index(i: usize, bpm: f64, origin: f64, n: usize) -> usize {
    (((i as f64 * 0.01 + 0.005 - origin) * bpm / 15.).floor() as isize).rem_euclid(n as isize)
        as usize
}

fn compact(steps: &[u8]) -> Vec<String> {
    steps
        .chunks_exact(16)
        .map(|bar| {
            bar.iter()
                .map(|&x| char::from(b'0' + ((u16::from(x) * 9 + 50) / 100) as u8))
                .collect()
        })
        .collect()
}

impl Pattern {
    fn bars(&self) -> usize {
        (self.seconds * self.bpm / 240.).round() as usize
    }
    fn summary(&self) -> Value {
        let mut out = json!({"bpm":(self.bpm*100.).round()/100.,"tempo_source":self.tempo_source,
          "origin_seconds":self.origin,"bars_4_4":self.bars(),"subdivision":16,
          "accents":compact(&self.steps),"complete":self.steps.len()==self.bars()*16,
          "active_steps":self.steps.iter().filter(|&&x|x>=25).count(),
          "strongest_16ths":self.steps.iter().enumerate().filter_map(|(i,&x)|(x==100).then_some(i+1)).collect::<Vec<_>>()});
        if out["complete"] == false {
            out["more"] = json!("analyze_rhythm_grid");
        }
        out
    }

    /// Share one peak across bands to preserve relative levels, including silence.
    fn bands(&self, frames: &[[f32; 6]]) -> Value {
        let mut energy = vec![[0f64; 3]; self.steps.len()];
        for (i, f) in frames.iter().enumerate() {
            let idx = step_index(i, self.bpm, self.origin, self.bars() * 16);
            if let Some(e) = energy.get_mut(idx) {
                e[0] += f64::from(f[1]) + f64::from(f[2]);
                e[1] += f64::from(f[3]) + f64::from(f[4]);
                e[2] += f64::from(f[5]);
            }
        }
        let peak = energy.iter().flatten().copied().fold(0., f64::max);
        let mut out = json!({});
        for (i, key) in ["low", "mid", "high"].into_iter().enumerate() {
            let steps: Vec<_> = energy
                .iter()
                .map(|e| {
                    if peak > 0. {
                        (100. * (e[i] / peak).sqrt()).round() as u8
                    } else {
                        0
                    }
                })
                .collect();
            out[key] = json!(compact(&steps));
        }
        out
    }
}

/// Read only the indexed envelope, including for pre-classifier libraries.
/// No file decode, new background work or whole-library cache invalidation.
pub(in crate::projects) fn attach_feel(db: &Connection, c: &Catalog, s: &Source, row: &mut Value) {
    let Some(grid) = row.get_mut("rhythm") else {
        return;
    };
    if grid.get("feel").is_some() {
        return;
    }
    let (Some(bpm), Some(origin), Some(st)) = (
        grid["bpm"].as_f64(),
        grid["origin_seconds"].as_f64(),
        stamp(c, s),
    ) else {
        return;
    };
    let Ok(mut query) = db.prepare_cached(
        "SELECT envelope FROM rhythm_index WHERE library=? AND path=? AND stamp=? AND version=?",
    ) else {
        return;
    };
    if let Ok(feel) = query.query_row(params![s.library, s.path, st, VERSION], |r| {
        Ok(super::super::rhythm::feel::estimate(
            r.get_ref(0)?.as_blob()?,
            bpm,
            origin,
        ))
    }) {
        grid["feel"] = feel;
    }
}

/// Compute the reusable musical features and retain the unquantized matching steps.
pub(in crate::projects) fn derive(
    db: &Connection,
    c: &Catalog,
    s: &Source,
    out: &mut Value,
) -> Result<Vec<u8>> {
    let pattern = read(db, c, s, None)?.ok().map(|(p, _)| p);
    let st = stamp(c, s).ok_or("Missing file stamp")?;
    if let Some(p) = &pattern {
        out["rhythm"] = p.summary();
        out["loop_type"] = json!("whole_4_4_loop");
        attach_feel(db, c, s, out);
    }
    if let Some(profile) = super::super::rhythm::load(db, &s.library, s.path.as_bytes(), &st) {
        if let Some(band) = super::super::rhythm::dominant_band(&profile) {
            out["dominant_band_hz"] = json!(band);
        }
        if let Some(p) = pattern.as_ref().filter(|p| p.bars() <= 16) {
            out["rhythm"]["band_accents"] = p.bands(&profile.frames);
        }
    }
    let est = super::super::key_estimate::read(db, &s.library, &s.path, &st).map_err(err)?;
    if let Some(key) = est["likely_musical_key"].as_str() {
        out["estimated_key"] = json!(key);
        out["key_confidence_margin"] = est["likely_musical_key_confidence"].clone();
    }
    Ok(pattern.map_or_else(Vec::new, |p| p.steps))
}

pub(in crate::projects) fn measurements(
    db: &Connection,
    c: &Catalog,
    s: &Source,
    measurements: &mut Value,
    project: bool,
) {
    let Some(st) = stamp(c, s) else { return };
    let Ok(bytes) = db.prepare_cached("SELECT r.features FROM match_files m JOIN match_rows r USING(library,path) WHERE m.library=? AND m.path=? AND m.stamp=? AND m.version=? AND r.slice=-1")
        .and_then(|mut q|q.query_row(params![s.library,s.path,st,super::super::file_analysis::VERSION],|r|r.get::<_,Vec<u8>>(0))) else {return};
    let Ok(v) = super::index::unpack(&bytes) else {
        return;
    };
    for key in [
        "duration_seconds",
        "time_to_peak_seconds",
        "peak_to_last_minus20db_seconds",
        "onset_count",
        "maximum_frame_loudness_db",
        "mean_centroid_hz",
        "voiced_frame_fraction",
        "mean_flatness_db",
        "sample_peak_dbfs",
        "median_voiced_pitch_hz",
        "mean_rolloff95_hz",
        "mean_spread_hz",
        "mean_crest_db",
        "mean_skewness",
        "mean_kurtosis",
    ] {
        if !project && key == "sample_peak_dbfs" {
            break;
        }
        if let Some(range) = super::index::field(key) {
            let n = v[range.start];
            if n.is_finite() {
                let scale = if key.ends_with("_seconds") {
                    10000.
                } else {
                    100.
                };
                measurements[key] = if key == "onset_count" {
                    json!(n as usize)
                } else {
                    json!((n * scale).round() / scale)
                };
            }
        }
    }
}
fn interval(s: &Source, p: &Pattern) -> Value {
    json!({"source":s,"slice":null,"start":0.,"end":p.seconds,"rhythm":p})
}
pub(super) fn search(input: Input, stop: &AtomicBool, progress: &AtomicUsize) -> Result<Value> {
    let Input {
        q,
        source,
        catalog,
        prefs,
        inc,
        exc,
        ..
    } = input;
    let db = open(&prefs)?;
    let (a, stamp) = read(
        &db,
        &catalog,
        &source,
        Some(&Query {
            tag: None,
            ..q.clone()
        }),
    )?
    .map_err(|e| format!("Reference: {e}. Check timing or analysis."))?;
    let mut skipped = BTreeMap::<String, usize>::new();
    let mut best = vec![];
    let mut eligible = 0;
    let mut pending = 0;
    let derived = super::super::derived_tags::Filter::load(
        &prefs,
        &catalog,
        q.property_filter.as_deref().unwrap_or_default(),
    )?;
    let gaps = q.preset == Preset::InterlockingRhythm;
    for l in &catalog.libraries {
        for path in &l.files {
            if stop.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            if !derived.allows(&l.id, path, -1)
                || !included(&inc, &exc, &l.id, path)
                || !catalog.owns(l, path)
                || q.name
                    .as_ref()
                    .is_some_and(|n| !path.to_lowercase().contains(&n.to_lowercase()))
            {
                continue;
            }
            let s = Source {
                library: l.id.clone(),
                path: path.clone(),
            };
            if s == source {
                continue;
            }
            progress.fetch_add(1, Ordering::Relaxed);
            let (b, st) = match read(&db, &catalog, &s, Some(&q))? {
                Ok(v) => v,
                Err(e) => {
                    if e == "pending" {
                        pending += 1
                    } else {
                        *skipped.entry(e).or_default() += 1
                    }
                    continue;
                }
            };
            eligible += 1;
            let sc = score(&a, &b, gaps);
            let i = best.partition_point(|(v, k, _, _): &(f64, Source, Pattern, String)| {
                *v > sc || *v == sc && k < &s
            });
            if i < q.k {
                best.insert(i, (sc, s, b, st));
                best.truncate(q.k)
            }
        }
    }
    let results:Vec<_>=best.into_iter().map(|(score,s,b,st)|json!({"score":score,"interval":interval(&s,&b),"source_stamp":st,"audition_available":catalog.indexed_path(&s).is_ok(),"aligned_rate":a.bpm/b.bpm,"pitch_change_semitones":12.*(a.bpm/b.bpm).log2()})).collect();
    Ok(
        json!({"status":"complete","query":q,"criteria":[],"reference":interval(&source,&a),"reference_stamp":stamp,"results":results,"explanation":if gaps{"Gap similarity discounted by accent overlap"}else{"Cosine similarity of sixteenth-note accents"},"coverage":{"eligible_files":eligible,"matched":eligible,"pending_files":pending,"skipped_files":skipped.values().sum::<usize>(),"skipped_reasons":skipped}}),
    )
}
pub(in crate::projects) fn rank_roll<'a>(
    prefs: &Path,
    c: &Catalog,
    o: Option<&Source>,
    p: &Path,
    v: Vec<&'a Source>,
    character: bool,
    rhythm: bool,
    cache: &super::super::roll_cache::Snapshot,
    need: &dyn Fn(super::super::library::RollFilter) -> String,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<&'a Source>> {
    Ok(
        roll_scores(prefs, c, o, p, v, character, rhythm, cache, need, cancelled)?
            .into_iter()
            .map(|x| x.0)
            .collect(),
    )
}
pub(in crate::projects) fn roll_scores<'a>(
    prefs: &Path,
    c: &Catalog,
    o: Option<&Source>,
    p: &Path,
    v: Vec<&'a Source>,
    character: bool,
    rhythm: bool,
    cache: &super::super::roll_cache::Snapshot,
    need: &dyn Fn(super::super::library::RollFilter) -> String,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<(&'a Source, f64)>> {
    let v = if character {
        search::character_scores(prefs, c, o, p, v, cache, need, cancelled)?
    } else {
        v.into_iter().map(|s| (s, 0.)).collect()
    };
    if !rhythm {
        return Ok(v);
    }
    let db = open(prefs)?;
    let (a, _) = read(&db, c, o.ok_or("Rhythm requires a library loop")?, None)?
        .map_err(|e| format!("Roll reference: {e}"))?;
    let mut ranked = vec![];
    for (s, sc) in v {
        if cancelled() {
            return Err("Roll cancelled".into());
        }
        use super::super::roll_cache::Measurement;
        let Some(k) = cache.key(c, s, "rhythm") else {
            continue;
        };
        let steps = if let Some(Measurement::Rhythm(v)) = cache.get(k) {
            v
        } else {
            let steps = match super::super::derived_features::steps(&db, c, s) {
                Some(v) => v,
                None => read(&db, c, s, None)?
                    .map(|(p, _)| p.steps)
                    .unwrap_or_default(),
            };
            let steps: std::sync::Arc<[u8]> = steps.into();
            cache.put(k, Measurement::Rhythm(steps.clone()));
            steps
        };
        if !steps.is_empty() {
            let r = score_steps(&a.steps, &steps, false);
            ranked.push((s, if character { (sc + r) / 2. } else { r }))
        }
    }
    if ranked.is_empty() {
        return Err("No indexed loops with reliable timing in this Roll source".into());
    }
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    Ok(ranked)
}
impl Workspace {
    pub(crate) fn rhythm_timing(&self, s: &Source) -> Value {
        let Some(st) = stamp(&self.catalog, s) else {
            return Value::Null;
        };
        Connection::open_with_flags(
            self.prefs.join("audio-file-analysis.sqlite"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .and_then(|db| {
            db.query_row(
                "SELECT bpm,origin FROM rhythm_timing WHERE library=? AND path=? AND stamp=?",
                params![s.library, s.path, st],
                |r| Ok(json!({"bpm":r.get::<_,f64>(0)?,"origin":r.get::<_,f64>(1)?})),
            )
        })
        .unwrap_or_default()
    }
    pub(crate) fn set_rhythm_timing(
        &self,
        s: &Source,
        bpm: Option<f64>,
        origin: Option<f64>,
    ) -> Result<Value> {
        let path = self.catalog.indexed_path(s)?;
        let st = stamp(&self.catalog, s).ok_or("Refresh library first")?;
        if !self.match_stamp_current(s, &path, &st) {
            return Err("Source changed. Refresh library first.".into());
        }
        let db = Connection::open_with_flags(
            self.prefs.join("audio-file-analysis.sqlite"),
            OpenFlags::SQLITE_OPEN_READ_WRITE,
        )
        .map_err(err)?;
        db.busy_timeout(std::time::Duration::from_millis(35))
            .map_err(err)?;
        db.execute(
            "ATTACH DATABASE ? AS meta",
            [self
                .prefs
                .join("audio-file-metadata.sqlite")
                .to_string_lossy()],
        )
        .map_err(err)?;
        let tx = db.unchecked_transaction().map_err(err)?;
        if let Some(b) = bpm {
            let o = origin.unwrap_or(0.);
            let seconds: f64 = db
                .query_row(
                    "SELECT seconds FROM rhythm_index WHERE library=? AND path=? AND stamp=?",
                    params![s.library, s.path, st],
                    |r| r.get(0),
                )
                .map_err(|_| "Wait for rhythm indexing")?;
            if !(20.0..=400.).contains(&b) || !(0.0..seconds).contains(&o) {
                return Err("Enter 20–400 BPM and a first beat inside the loop".into());
            }
            db.execute(
                "INSERT OR REPLACE INTO rhythm_timing VALUES(?,?,?,?,?)",
                params![s.library, s.path, st, b, o],
            )
            .map_err(err)?;
        } else if origin.is_none() {
            db.execute(
                "DELETE FROM rhythm_timing WHERE library=? AND path=?",
                params![s.library, s.path],
            )
            .map_err(err)?;
        } else {
            return Err("Specify BPM with first beat".into());
        }
        super::super::derived_features::store(&tx, &self.catalog, s, &st)?;
        tx.commit().map_err(err)?;
        Ok(json!({"source":s,"rhythm_timing":self.rhythm_timing(s)}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_bars_and_band_alignment() {
        let mut p = Pattern {
            bpm: 120.,
            origin: 0.25,
            seconds: 4.,
            tempo_source: "corrected",
            alignment: "corrected",
            steps: vec![0; 32],
        };
        p.steps[16] = 100;
        let r = p.summary();
        assert_eq!(
            r["accents"],
            json!(["0000000000000000", "9000000000000000"])
        );
        assert_eq!(r["strongest_16ths"], json!([17]));
        assert_eq!(r["complete"], true);
        let mut f = vec![[0.; 6]; 400];
        f[25][1] = 1.;
        f[225][4] = 0.25;
        f[0][5] = 1.;
        let b = p.bands(&f);
        assert_eq!(b["low"][0], "9000000000000000");
        assert_eq!(b["mid"][1], "5000000000000000");
        assert_eq!(b["high"][1], "0000000000000090");
        p.seconds = 34.;
        p.steps.resize(256, 0);
        let r = p.summary();
        assert_eq!(r["complete"], false);
        assert_eq!(r["accents"].as_array().unwrap().len(), 16);
        assert_eq!(r["more"], "analyze_rhythm_grid");
    }

    #[test]
    fn time_alignment_and_density() {
        let make = |seconds: f64, bpm: f64, shift: usize, origin: f64| {
            let mut x = vec![0; (seconds * 100.) as usize];
            for i in 0..(seconds * bpm / 60.).round() as usize {
                x[(i as f64 * 6000. / bpm) as usize + shift] = 255
            }
            pattern("", seconds, &x, &Value::Null, Some((bpm, origin)), false).unwrap()
        };
        let a = make(2., 120., 0, 0.);
        let b = make(4., 120., 0, 0.);
        let c = make(2.4, 100., 0, 0.);
        for p in [b, c, make(2., 120., 25, 0.25)] {
            assert!((score(&a, &p, false) - 1.).abs() < 1e-8)
        }
        let off = make(2., 120., 25, 0.);
        assert!(score(&a, &off, true) > score(&a, &a, true));
        assert!(score(&a, &off, false) < 0.01);
        let mut x = vec![0; 200];
        x[0] = 255;
        assert!(pattern("120bpm", 2., &x, &Value::Null, None, true).is_err());
        assert!(pattern("120bpm", 2., &[], &Value::Null, None, true).is_err());
        assert_eq!(filename("128bpm_120bpm.wav"), None);
        assert_eq!(filename("Drums 120 BPM.wav"), Some(120.));
    }
}

pub(in crate::projects) fn loop_tempo(
    path: &str,
    seconds: f64,
    meta: &Value,
    manual: Option<(f64, f64)>,
    use_names: bool,
) -> std::result::Result<(f64, f64, &'static str), &'static str> {
    let props = &meta["apple"]["loop_properties"];
    let num = |v: &Value| {
        v.as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .or_else(|| v.as_f64())
    };
    if path.split('/').any(|p| {
        matches!(
            p.to_ascii_lowercase().replace([' ', '-', '_'], "").as_str(),
            "oneshot" | "oneshots"
        )
    }) || props["loop_type"]
        .as_str()
        .is_some_and(|s| s.to_ascii_lowercase().contains("one"))
    {
        return Err("one-shot");
    }
    if props["time_signature"].as_str().is_some_and(|s| s != "4/4") {
        return Err("requires 4/4");
    }
    if meta["apple"]["tag_groups"]["Content Type"]
        .as_array()
        .is_some_and(|a| {
            a.iter().any(|v| {
                matches!(
                    v["label"].as_str(),
                    Some("One Shot" | "One-shot" | "One Shot Sample")
                )
            })
        })
    {
        return Err("one-shot");
    }
    let (bpm, origin, tempo_source) = if let Some((b, o)) = manual {
        (b, o, "corrected")
    } else if let Some(b) = num(&meta["tags"]["bpm"]) {
        (b, 0., "embedded BPM")
    } else if let Some(n) = num(&props["beat_count"]) {
        (60. * n / seconds, 0., "embedded beat count")
    } else if let Some(b) = filename(path).filter(|_| use_names) {
        (b, 0., "filename")
    } else {
        return Err("unknown tempo");
    };
    if !(20.0..=400.).contains(&bpm) || origin < 0. || origin >= seconds {
        return Err("invalid timing");
    }
    if !seconds.is_finite() || seconds <= 0. {
        return Err("invalid duration");
    }
    let bars = seconds * bpm / 240.;
    if bars.round() < 1. || (bars - bars.round()).abs() * 240. / bpm > 0.035 {
        return Err("not a whole 4/4 loop");
    }
    Ok((bpm, origin, tempo_source))
}
