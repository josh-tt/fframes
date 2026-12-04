//! Shared Libraries text grammar and compact facts for searching cached file analyses.
use super::{
    file_metadata::Record,
    note::{self, LibraryQuery},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Facts {
    duration: Option<f64>,
    attack: Option<f64>,
    tail: Option<f64>,
    density: Option<f64>,
    // One representative (the first default hit) per MIDI note. No descriptor arrays in RAM.
    hits: Vec<(i32, usize)>,
    #[serde(skip)]
    key: Option<String>,
}
impl Facts {
    fn from_analysis(a: &Value) -> Self {
        let f = &a["families"];
        let duration = f["timing"]["duration_seconds"].as_f64();
        let mut hits = Vec::new();
        let mut seen = [false; 128];
        for s in a["slices"].as_array().into_iter().flatten() {
            if let (Some(n), Some(i)) = (
                s["families"]["pitch"]["median_voiced_pitch_hz"]
                    .as_f64()
                    .and_then(note::midi),
                s["index"].as_u64(),
            ) && !seen[n as usize]
            {
                seen[n as usize] = true;
                hits.push((n, i as usize));
            }
        }
        Self {
            duration,
            attack: f["level"]["time_to_peak_seconds"].as_f64(),
            tail: f["level"]["peak_to_last_minus20db_seconds"].as_f64(),
            density: duration
                .filter(|&d| d > 0.)
                .and_then(|d| Some(f["timing"]["onset_count"].as_f64()? / d)),
            hits,
            key: None,
        }
    }
}
pub(super) fn init(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS library_filter_v1(library TEXT,path TEXT,stamp TEXT,version INTEGER,facts TEXT,PRIMARY KEY(library,path)); CREATE TRIGGER IF NOT EXISTS filter_retire AFTER DELETE ON records BEGIN DELETE FROM library_filter_v1 WHERE library=OLD.library AND path=OLD.path; END; CREATE TRIGGER IF NOT EXISTS filter_replace BEFORE INSERT ON records BEGIN DELETE FROM library_filter_v1 WHERE library=NEW.library AND path=NEW.path; END;")
}
pub(super) fn load(
    db: &Connection,
    lib: &str,
    path: &str,
    stamp: &str,
    version: i32,
) -> rusqlite::Result<Facts> {
    let cached:Option<String>=db.prepare_cached("SELECT facts FROM library_filter_v1 WHERE library=? AND path=? AND stamp=? AND version=?")?.query_row(params![lib,path,stamp,version],|r|r.get(0)).optional()?;
    let mut facts = if let Some(raw) = cached {
        serde_json::from_str(&raw).map_err(|_| rusqlite::Error::InvalidQuery)?
    } else {
        let raw:Option<String>=db.prepare_cached("SELECT json_extract(data,'$.analysis') FROM records WHERE library=? AND path=? AND stamp=? AND version=?")?.query_row(params![lib,path,stamp,version],|r|r.get(0)).optional()?.flatten();
        let facts = raw
            .and_then(|s| serde_json::from_str(&s).ok())
            .map(|a| Facts::from_analysis(&a))
            .unwrap_or_default();
        db.execute(
            "INSERT OR REPLACE INTO library_filter_v1 VALUES(?,?,?,?,?)",
            params![
                lib,
                path,
                stamp,
                version,
                serde_json::to_string(&facts).unwrap()
            ],
        )?;
        facts
    };
    let est = super::key_estimate::read(db, lib, path, stamp)?;
    facts.key = est["likely_musical_key"].as_str().and_then(key);
    Ok(facts)
}

fn pitch_class(s: &str) -> Option<i32> {
    note::parse_note(&format!("{s}4")).map(|m| m % 12)
}
fn key(s: &str) -> Option<String> {
    let s = s.trim().to_lowercase().replace(' ', "");
    let (root, mode) = ["minor", "major", "min", "maj", "m"]
        .iter()
        .find_map(|m| {
            s.strip_suffix(m).map(|r| {
                (
                    r,
                    if matches!(*m, "minor" | "min" | "m") {
                        "minor"
                    } else {
                        "major"
                    },
                )
            })
        })
        .unwrap_or((&s, "major"));
    Some(format!("{} {mode}", pitch_class(root)?))
}
#[derive(Debug, Clone, Copy)]
enum Quantity {
    Duration,
    Attack,
    Tail,
    Bpm,
    Density,
}
impl Quantity {
    fn number(self, s: &str) -> Option<f64> {
        let (s, scale) = if matches!(self, Self::Duration | Self::Attack | Self::Tail) {
            if let Some(n) = s.strip_suffix("ms") {
                (n, 0.001)
            } else {
                (s.strip_suffix('s').unwrap_or(s), 1.)
            }
        } else {
            (s, 1.)
        };
        let v = s.parse::<f64>().ok()? * scale;
        (v.is_finite() && v >= 0.).then_some(v)
    }
}
enum Filter {
    Number(Quantity, f64, f64),
    Note(bool, i32, bool),
    Key(bool, String),
}
pub(super) struct Query {
    base: LibraryQuery,
    filters: Vec<Filter>,
}
impl Query {
    pub fn parse(input: &str) -> Result<Self, String> {
        let mut words = Vec::new();
        let mut filters = Vec::new();
        let mut have_hit = false;
        let mut remaining = input.split_whitespace().peekable();
        while let Some(word) = remaining.next() {
            let lower = word.to_lowercase();
            let Some((field, value)) = lower.split_once(':') else {
                words.push(word);
                continue;
            };
            let invalid = || format!("Invalid {field} filter: {value}");
            match field {
                "note" | "hit-note" => {
                    let hit = field == "hit-note";
                    if hit && have_hit {
                        return Err("Use one hit-note per search".into());
                    }
                    have_hit |= hit;
                    let (n, class) = note::parse_note(value)
                        .map(|n| (n, false))
                        .or_else(|| pitch_class(value).map(|n| (n, true)))
                        .ok_or_else(invalid)?;
                    filters.push(Filter::Note(hit, n, class));
                }
                "key" | "estimated-key" => filters.push(Filter::Key(field == "estimated-key", {
                    let spaced = remaining
                        .peek()
                        .filter(|s| {
                            matches!(s.to_lowercase().as_str(), "major" | "minor" | "maj" | "min")
                        })
                        .map(|_| ());
                    let mut v = value.to_string();
                    if spaced.is_some() {
                        v.push_str(remaining.next().unwrap());
                    }
                    key(&v).ok_or_else(invalid)?
                })),
                "duration" | "attack" | "tail" | "bpm" | "density" => {
                    let q = match field {
                        "duration" => Quantity::Duration,
                        "attack" => Quantity::Attack,
                        "tail" => Quantity::Tail,
                        "bpm" => Quantity::Bpm,
                        _ => Quantity::Density,
                    };
                    let (lo, hi) = if let Some((a, b)) = value.split_once("..") {
                        if a.is_empty() && b.is_empty() {
                            return Err(invalid());
                        }
                        (
                            if a.is_empty() {
                                0.
                            } else {
                                q.number(a).ok_or_else(invalid)?
                            },
                            if b.is_empty() {
                                f64::INFINITY
                            } else {
                                q.number(b).ok_or_else(invalid)?
                            },
                        )
                    } else {
                        let v = q.number(value).ok_or_else(invalid)?;
                        (v, v)
                    };
                    if lo > hi {
                        return Err(invalid());
                    }
                    filters.push(Filter::Number(q, lo, hi));
                }
                _ => words.push(word),
            }
        }
        Ok(Self {
            base: LibraryQuery::new(&words.join(" ")),
            filters,
        })
    }
    pub fn is_empty(&self) -> bool {
        self.filters.is_empty() && self.base.is_empty()
    }
    // Outer Option means the file matches, inner Option identifies the first matching hit.
    pub fn evaluate(
        &self,
        name: &str,
        meta: Option<&Record>,
        analysis: Option<&Record>,
    ) -> Option<Option<usize>> {
        let a = analysis.filter(|r| r.stale_version.is_none() && r.error.is_none());
        let midi = a.and_then(|r| r.nearest_midi_note);
        if !self.base.matches(name, meta, midi) {
            return None;
        }
        let tag = |k: &str| {
            meta?
                .audio_file_metadata
                .as_ref()?
                .tags
                .get(k)
                .map(String::as_str)
        };
        let mut slice = None;
        for f in &self.filters {
            match f {
                Filter::Note(hit, n, class) => {
                    let test = |m: i32| if *class { m % 12 == *n } else { m == *n };
                    if *hit {
                        slice = Some(a?.filter_facts.hits.iter().find(|(m, _)| test(*m))?.1)
                    } else if !midi.is_some_and(test) {
                        return None;
                    }
                }
                Filter::Key(est, k) => {
                    let actual = if *est {
                        a?.filter_facts.key.clone()
                    } else {
                        key(tag("musical_key")?)
                    };
                    if actual.as_ref() != Some(k) {
                        return None;
                    }
                }
                Filter::Number(q, lo, hi) => {
                    let x = match q {
                        Quantity::Bpm => tag("bpm")?.trim().parse::<f64>().ok(),
                        Quantity::Duration => meta
                            .and_then(|r| r.audio_file_properties.as_ref()?.duration_seconds)
                            .or_else(|| a?.filter_facts.duration),
                        Quantity::Attack => a?.filter_facts.attack,
                        Quantity::Tail => a?.filter_facts.tail,
                        Quantity::Density => a?.filter_facts.density,
                    }?;
                    if !(*lo..=*hi).contains(&x) {
                        return None;
                    }
                }
            }
        }
        Some(slice)
    }
    pub fn matched_pitch(&self, m: Option<i32>) -> bool {
        self.base.matched_pitch(m)
            || self
                .filters
                .iter()
                .any(|f| matches!(f, Filter::Note(false, _, _)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn combined_filters_keep_publisher_claims_separate_and_resolve_first_hit() {
        let mut r:Record=serde_json::from_value(json!({"audio_file_metadata":{"tags":{"bpm":"172","musical_key":"F minor"},"broadcast_wave":{}}})).unwrap();
        r.nearest_midi_note = Some(69);
        r.filter_facts = Facts::from_analysis(
            &json!({"families":{"timing":{"duration_seconds":2,"onset_count":8},"level":{"time_to_peak_seconds":0.009,"peak_to_last_minus20db_seconds":0.1}},"slices":[{"index":3,"families":{"pitch":{"median_voiced_pitch_hz":440}}},{"index":6,"families":{"pitch":{"median_voiced_pitch_hz":880}}}]}),
        );
        r.filter_facts.key = key("E major");
        let run = |q: &str| {
            Query::parse(q)
                .unwrap()
                .evaluate("break.wav", Some(&r), Some(&r))
        };
        assert_eq!(
            run(
                "break note:A hit-note:a density:4 bpm:170..174 key:F minor estimated-key:Emaj duration:1s..2000ms attack:..10ms tail:100ms"
            ),
            Some(Some(3))
        );
        assert_eq!(run("hit-note:A5"), Some(Some(6)));
        for q in [
            "key:Emaj",
            "estimated-key:Fmin",
            "hit-note:G",
            "note:A3",
            "duration:..1s",
            "density:4.1..",
            "bpm:173..",
            "attack:..8ms",
        ] {
            assert_eq!(run(q), None, "{q}");
        }
        assert!(
            Query::parse("key:Fmin")
                .unwrap()
                .evaluate("Fmin", None, None)
                .is_none()
        );
    }
    #[test]
    fn invalid_filters_do_not_become_broad_queries() {
        for q in [
            "density:..",
            "duration:300ms..2ms",
            "tail:NaN",
            "attack:-1",
            "note:H",
            "key:Hmin",
            "bpm:fast",
            "hit-note:A hit-note:D",
        ] {
            assert!(Query::parse(q).is_err(), "{q}");
        }
    }
}
