//! Rebuildable binary search vectors. All detailed measurements remain in records.
use rusqlite::{Connection, params};
use serde_json::Value;
pub(super) const FIELDS: &[(&str, usize)] = &[
    ("duration_seconds", 1),
    ("time_to_peak_seconds", 1),
    ("peak_to_last_minus20db_seconds", 1),
    ("mean_centroid_hz", 1),
    ("mean_spread_hz", 1),
    ("mean_skewness", 1),
    ("mean_kurtosis", 1),
    ("mean_rolloff95_hz", 1),
    ("mean_flatness_db", 1),
    ("mean_crest_db", 1),
    ("median_voiced_pitch_hz", 1),
    ("voiced_frame_fraction", 1),
    ("sample_peak_dbfs", 1),
    ("maximum_frame_loudness_db", 1),
    ("onset_count", 1),
    ("mean_mfcc", 13),
    ("mean_mel_power", 40),
    ("chroma", 12),
];
pub(super) fn unit(field: &str) -> &'static str {
    if field.ends_with("_seconds") {
        "seconds"
    } else if field.ends_with("_hz") {
        "Hz"
    } else if field.ends_with("_dbfs") {
        "dBFS"
    } else if field.ends_with("_db") {
        "dB"
    } else {
        match field {
            "onset_count" => "count",
            "voiced_frame_fraction" => "fraction",
            "mean_mel_power" => "power",
            "chroma" => "pitch-class weight",
            "mean_mfcc" => "coefficient",
            _ => "dimensionless",
        }
    }
}
pub(super) const DIM: usize = 80;
pub(crate) fn field(key: &str) -> Option<std::ops::Range<usize>> {
    let mut n = 0;
    for &(k, w) in FIELDS {
        if key == k {
            return Some(n..n + w);
        }
        n += w
    }
    None
}
pub(crate) fn init(db: &Connection) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS match_rows(library TEXT NOT NULL,path TEXT NOT NULL,slice INTEGER NOT NULL,start REAL NOT NULL,end REAL NOT NULL,features BLOB NOT NULL,PRIMARY KEY(library,path,slice)) WITHOUT ROWID;
 CREATE TABLE IF NOT EXISTS match_files(library TEXT NOT NULL,path TEXT NOT NULL,stamp TEXT NOT NULL,version INTEGER NOT NULL,PRIMARY KEY(library,path)) WITHOUT ROWID;
 CREATE TABLE IF NOT EXISTS match_status(library TEXT NOT NULL,path TEXT NOT NULL,stamp TEXT NOT NULL,version INTEGER NOT NULL,error TEXT,PRIMARY KEY(library,path)) WITHOUT ROWID;
 CREATE TABLE IF NOT EXISTS match_generation(n INTEGER NOT NULL);
 INSERT INTO match_generation SELECT 0 WHERE NOT EXISTS(SELECT 1 FROM match_generation);
 CREATE TRIGGER IF NOT EXISTS match_status_retire AFTER DELETE ON records BEGIN DELETE FROM match_status WHERE library=OLD.library AND path=OLD.path;UPDATE match_generation SET n=n+1;END;
 CREATE TRIGGER IF NOT EXISTS match_status_insert AFTER INSERT ON records BEGIN INSERT OR REPLACE INTO match_status VALUES(NEW.library,NEW.path,NEW.stamp,NEW.version,json_extract(NEW.data,'$.error')); UPDATE match_generation SET n=n+1;END;
 CREATE TRIGGER IF NOT EXISTS match_index_generation AFTER INSERT ON match_files BEGIN UPDATE match_generation SET n=n+1;END;
 CREATE TRIGGER IF NOT EXISTS match_retire BEFORE DELETE ON records BEGIN DELETE FROM match_rows WHERE library=OLD.library AND path=OLD.path;DELETE FROM match_files WHERE library=OLD.library AND path=OLD.path;END;
 CREATE TRIGGER IF NOT EXISTS match_replace BEFORE INSERT ON records BEGIN DELETE FROM match_rows WHERE library=NEW.library AND path=NEW.path;DELETE FROM match_files WHERE library=NEW.library AND path=NEW.path;END;")?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS match_format(version INTEGER NOT NULL)")?;
    // Bump independently of the FluCoMa analysis version when columns or units change.
    const FORMAT: i32 = 1;
    let format: Option<i32> =
        tx.query_row("SELECT max(version) FROM match_format", [], |r| r.get(0))?;
    if format != Some(FORMAT) {
        tx.execute_batch("DELETE FROM match_rows; DELETE FROM match_files; DELETE FROM match_format; UPDATE match_generation SET n=n+1")?;
        tx.execute("INSERT INTO match_format VALUES(?)", [FORMAT])?;
    }
    tx.commit()
}
pub(crate) fn store(
    db: &Connection,
    lib: &str,
    path: &str,
    stamp: &str,
    version: i32,
    a: &Value,
) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    store_rows(&tx, lib, path, stamp, version, a)?;
    tx.commit()
}
pub(crate) fn store_rows(
    tx: &Connection,
    lib: &str,
    path: &str,
    stamp: &str,
    version: i32,
    a: &Value,
) -> rusqlite::Result<()> {
    {
        let mut sql = tx.prepare_cached("INSERT OR REPLACE INTO match_rows VALUES(?,?,?,?,?,?)")?;
        let mut row = |slice: i64, start: f64, end: f64, f: &Value| -> rusqlite::Result<()> {
            let bytes: Vec<u8> = feature_values(f)
                .into_iter()
                .flat_map(|v| (v as f32).to_le_bytes())
                .collect();
            sql.execute(params![lib, path, slice, start, end, bytes])?;
            Ok(())
        };
        row(
            -1,
            0.,
            a["families"]["timing"]["duration_seconds"]
                .as_f64()
                .unwrap_or(0.),
            &a["families"],
        )?;
        for (i, s) in a["slices"].as_array().into_iter().flatten().enumerate() {
            row(
                i as i64,
                s["start_seconds"].as_f64().unwrap_or(0.),
                s["end_seconds"].as_f64().unwrap_or(0.),
                &s["families"],
            )?;
        }
    }
    tx.execute(
        "INSERT OR REPLACE INTO match_files VALUES(?,?,?,?)",
        params![lib, path, stamp, version],
    )?;
    Ok(())
}
pub(crate) fn unpack(b: &[u8]) -> Result<[f64; DIM], String> {
    if b.len() != 4 * DIM {
        return Err("Invalid library search vector".into());
    }
    let mut out = [0.; DIM];
    for (i, c) in b.chunks_exact(4).enumerate() {
        out[i] = f32::from_le_bytes(c.try_into().unwrap()) as f64
    }
    Ok(out)
}

pub(super) fn feature_values(f: &Value) -> [f64; DIM] {
    let mut values = [f64::NAN; DIM];
    let mut i = 0;
    for &(k, w) in FIELDS {
        let v = ["timing", "level", "pitch", "timbre"]
            .iter()
            .find_map(|g| f[*g].get(k));
        for j in 0..w {
            let n = v
                .and_then(|v| {
                    if w == 1 {
                        v.as_f64()
                    } else {
                        v.get(j)?.as_f64()
                    }
                })
                .unwrap_or(f64::NAN);
            values[i] = n;
            i += 1;
        }
    }
    values
}
