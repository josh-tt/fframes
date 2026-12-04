//! Experimental whole-file key inference from measured chroma; independent of publisher tags.
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
pub const VERSION: i32 = 2;
const MAJOR: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];
const NAMES: [&str; 12] = [
    "A", "Bb", "B", "C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab",
];
pub fn estimate(f: &Value) -> Value {
    let mut result = json!({"estimator":"fframes Krumhansl–Kessler profile correlation","estimator_version":VERSION,"input_analysis_version":super::file_analysis::VERSION,"scope":"whole_file","experimental":true,"likely_musical_key":null,"likely_musical_key_confidence":null,"confidence_semantics":"correlation margin between best and second of 24 templates; not a probability"});
    let reason = (|| -> Option<&str> {
        if f["timing"]["duration_seconds"].as_f64().unwrap_or(0.) < 1. {
            return Some("Too short to establish a tonal key");
        }
        let Some(bins) = f["pitch"]["chroma"].as_array() else {
            return Some("No measured chroma");
        };
        let v: Vec<f64> = bins.iter().filter_map(Value::as_f64).collect();
        if v.len() != 12 {
            return Some("Incomplete chroma");
        }
        let sum: f64 = v.iter().sum();
        if sum <= 1e-9 {
            return Some("No pitched energy");
        }
        let mut sorted = v.clone();
        sorted.sort_by(|a, b| b.total_cmp(a));
        if sorted[..2].iter().sum::<f64>() / sum > 0.76 {
            return Some("Too few pitch classes");
        }
        if f["pitch"]["voiced_frame_fraction"]
            .as_f64()
            .unwrap_or_default()
            < 0.18
        {
            return Some("Insufficient voiced coverage");
        }
        let mean = sum / 12.;
        let power = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>();
        if power < 1e-9 {
            return Some("Diffuse chroma");
        }
        let mut guesses = vec![];
        for (mode, profile) in [("major", MAJOR), ("minor", MINOR)] {
            let avg = profile.iter().sum::<f64>() / 12.;
            let norm = (power * profile.iter().map(|x| (x - avg).powi(2)).sum::<f64>()).sqrt();
            for root in 0..12 {
                let score = (0..12)
                    .map(|i| (v[(root + i) % 12] - mean) * (profile[i] - avg))
                    .sum::<f64>()
                    / norm;
                guesses.push((score, root, mode));
            }
        }
        guesses.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (score, root, mode) = guesses[0];
        let margin = score - guesses[1].0;
        result["likely_musical_key_confidence"] = json!(margin);
        if score < 0.65 || margin < 0.08 {
            return Some("Ambiguous tonic or mode");
        }
        result["likely_musical_key"] = json!(format!("{} {}", NAMES[root], mode));
        result["tonic"] = json!(NAMES[root]);
        result["mode"] = json!(mode);
        None
    })();
    result["reason"] = json!(reason);
    result
}
// A separate, longer window resolves low notes that share bins in the v4 timbre FFT.
fn tonal_profile(path: &std::path::Path) -> Option<Value> {
    use flucoma_rs::{
        analyzation::YinFft,
        fourier::{Stft, WindowType},
    };
    let a =
        fframes::media::PreloadedAudioData::decode_raw_file_stereo(Some(22050), &path.to_owned())
            .ok()?;
    let mut x = a.samples.into_owned();
    if let Some(r) = a.right {
        for (l, r) in x.iter_mut().zip(r.iter()) {
            *l = (*l + *r) * 0.5
        }
    }
    let mut fft = Stft::new(4096, 4096, 1024, WindowType::Hann).ok()?;
    let mut yin = YinFft::new(2049).ok()?;
    let mut bins = [0.; 12];
    let mut voiced = 0usize;
    let mut total = 0usize;
    for frame in x.windows(4096).step_by(1024) {
        total += 1;
        if frame.iter().all(|v| v.abs() < 0.0001) {
            continue;
        }
        let f = frame.iter().map(|&v| v as f64).collect::<Vec<_>>();
        let p = yin.process_frame(&fft.process_frame(&f).magnitudes(), 45., 2000., 22050.);
        if p.confidence >= 0.8 && p.pitch_hz.is_finite() && p.pitch_hz > 0. {
            let pc = (12. * (p.pitch_hz / 440.).log2()).round() as i64;
            bins[pc.rem_euclid(12) as usize] += p.confidence;
            voiced += 1
        }
    }
    Some(
        json!({"timing":{"duration_seconds":x.len() as f64/22050.},"pitch":{"chroma":bins,"voiced_frame_fraction":voiced as f64/total.max(1) as f64}}),
    )
}
pub fn init(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS musical_estimates(library TEXT,path TEXT,stamp TEXT,analysis_version INTEGER,estimator_version INTEGER,value TEXT,PRIMARY KEY(library,path));CREATE TRIGGER IF NOT EXISTS musical_estimate_retire AFTER DELETE ON records BEGIN DELETE FROM musical_estimates WHERE library=OLD.library AND path=OLD.path;END;")
}
// Read just the families object on backfill; never deserialize or rewrite the v4 slice array.
pub fn ensure(
    db: &Connection,
    lib: &str,
    path: &str,
    stamp: &str,
    file: &std::path::Path,
) -> rusqlite::Result<()> {
    let v = super::file_analysis::VERSION;
    let f:Option<Option<String>>=db.query_row("SELECT json_extract(data,'$.analysis.families') FROM records WHERE library=?1 AND path=?2 AND stamp=?3 AND version=?4 AND NOT EXISTS(SELECT 1 FROM musical_estimates WHERE library=?1 AND path=?2 AND stamp=?3 AND analysis_version=?4 AND estimator_version=?5)",params![lib,path,stamp,v,VERSION],|r|r.get(0)).optional()?;
    if let Some(Some(raw)) = f {
        let data = serde_json::from_str(&raw).map_err(|_| rusqlite::Error::InvalidQuery)?;
        let mut inference = estimate(&data);
        inference["input"] = json!("mean_chroma");
        if inference["likely_musical_key"].is_null()
            && data["timing"]["duration_seconds"].as_f64().unwrap_or(0.) >= 1.
        {
            let stamp_matches = || {
                file.canonicalize().ok().as_deref() == Some(file)
                    && serde_json::to_string(&super::file_metadata::FileStamp::read(file))
                        .ok()
                        .as_deref()
                        == Some(stamp)
            };
            if !stamp_matches() {
                return Ok(());
            }
            if let Some(f) = tonal_profile(file) {
                inference = estimate(&f);
                inference["input"] = json!(
                    "YINFFT pitch-class histogram, 22050 Hz, window 4096, hop 1024, confidence >= 0.8"
                );
            }
            if !stamp_matches() {
                return Ok(());
            }
        }
        db.execute(
            "INSERT OR REPLACE INTO musical_estimates VALUES(?,?,?,?,?,?)",
            params![lib, path, stamp, v, VERSION, inference.to_string()],
        )?;
    }
    Ok(())
}
pub fn read(db: &Connection, lib: &str, path: &str, stamp: &str) -> rusqlite::Result<Value> {
    let raw:Option<String>=db.query_row("SELECT value FROM musical_estimates WHERE library=? AND path=? AND stamp=? AND analysis_version=? AND estimator_version=?",params![lib,path,stamp,super::file_analysis::VERSION,VERSION],|r|r.get(0)).optional()?;
    Ok(raw
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_are_independent_of_metadata_and_invalidated_by_revision() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE records(library TEXT,path TEXT,stamp TEXT,version INTEGER,data TEXT)",
        )
        .unwrap();
        init(&db).unwrap();
        let f = json!({"timing":{"duration_seconds":3.},"pitch":{"chroma":MAJOR,"voiced_frame_fraction":1.}});
        let data = json!({"analysis":{"families":f},"metadata":{"key":"D minor"}}).to_string();
        let version = super::super::file_analysis::VERSION;
        db.execute(
            "INSERT INTO records VALUES('lib','file','revision',?,?)",
            params![version, data],
        )
        .unwrap();
        ensure(
            &db,
            "lib",
            "file",
            "revision",
            std::path::Path::new("missing"),
        )
        .unwrap();
        assert_eq!(
            read(&db, "lib", "file", "revision").unwrap()["likely_musical_key"],
            "A major"
        );
        assert!(read(&db, "lib", "file", "changed").unwrap().is_null());
        db.execute("UPDATE musical_estimates SET estimator_version=0", [])
            .unwrap();
        assert!(read(&db, "lib", "file", "revision").unwrap().is_null());
        ensure(
            &db,
            "lib",
            "file",
            "revision",
            std::path::Path::new("missing"),
        )
        .unwrap();
        db.execute("DELETE FROM records", []).unwrap();
        assert!(read(&db, "lib", "file", "revision").unwrap().is_null());
    }
}
