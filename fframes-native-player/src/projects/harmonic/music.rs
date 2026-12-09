//! Pitch evidence lives in source time. Only the projected view uses arrangement time.
use fframes_embeddings::harmonic::Frame;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
const FORMS: &[(&str, &[i32])] = &[
    ("", &[0, 4, 7]),
    ("m", &[0, 3, 7]),
    ("dim", &[0, 3, 6]),
    ("aug", &[0, 4, 8]),
    ("sus2", &[0, 2, 7]),
    ("sus4", &[0, 5, 7]),
    ("maj7", &[0, 4, 7, 11]),
    ("m7", &[0, 3, 7, 10]),
    ("7", &[0, 4, 7, 10]),
    ("m7b5", &[0, 3, 6, 10]),
];
pub fn name(n: i32) -> String {
    format!(
        "{}{}",
        NAMES[n.rem_euclid(12) as usize],
        n.div_euclid(12) - 1
    )
}
pub fn term(s: &str) -> Result<String, String> {
    let (kind, key) = s.split_once(':').ok_or("Missing harmonic term")?;
    let k = key.to_lowercase().replace('♯', "#").replace('♭', "b");
    let root = match k.chars().next() {
        Some('c') => 0i32,
        Some('d') => 2,
        Some('e') => 4,
        Some('f') => 5,
        Some('g') => 7,
        Some('a') => 9,
        Some('b') => 11,
        _ => return Err("Use chord:Am7 or contains-note:C4".into()),
    };
    let (r, rest) = match k.as_bytes().get(1) {
        Some(b'#') => (root + 1, &k[2..]),
        Some(b'b') => (root - 1, &k[2..]),
        _ => (root, &k[1..]),
    };
    if kind == "contains-note" {
        let oct = rest
            .parse::<i32>()
            .map_err(|_| "Include the octave, e.g. C4")?;
        if (-1..=9).contains(&oct) {
            let m = (oct + 1) * 12 + r;
            if (21..=108).contains(&m) {
                return Ok(format!("n{m}"));
            }
        }
        return Err("Use A0 through C8".into());
    }
    let suffix = match rest {
        "maj" => "",
        "min" => "m",
        "min7" => "m7",
        other => other,
    };
    if !FORMS.iter().any(|f| f.0 == suffix) {
        return Err("Unknown chord quality".into());
    }
    Ok(format!("c{}{}", NAMES[r.rem_euclid(12) as usize], suffix))
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Note {
    pub start: f64,
    pub end: f64,
    pub midi: i32,
    pub cents: f64,
    pub strength: f64,
    pub source: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chord {
    pub start: f64,
    pub end: f64,
    pub single: bool,
    pub label: String,
    pub ambiguous: bool,
    pub strength: f64,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Report {
    #[serde(default)]
    pub region_ids: Vec<String>,
    pub duration: f64,
    pub notes: Vec<Note>,
    pub chords: Vec<Chord>,
    pub sources: Vec<String>,
    pub spans: Vec<(f64, f64)>,
}
pub fn notes(frames: impl Iterator<Item = Frame>) -> Vec<Note> {
    let mut last = [None::<usize>; 88];
    let mut out: Vec<Note> = vec![];
    for f in frames {
        let t = f.tick as f64 * 0.02;
        for p in f.pitches {
            let idx = &mut last[(p.midi - 21) as usize];
            let strength = p.strength as f64 / 255.;
            if let Some(i) = *idx
                && t - out[i].end < 0.021
            {
                let n = &mut out[i];
                let a = 0.02 / (t + 0.02 - n.start);
                n.cents += (p.cents as f64 - n.cents) * a;
                n.strength += (strength - n.strength) * a;
                n.end = t + 0.02;
                continue;
            }
            *idx = Some(out.len());
            out.push(Note {
                start: t,
                end: t + 0.02,
                midi: p.midi.into(),
                cents: p.cents.into(),
                strength,
                source: 0,
            })
        }
    }
    out.retain(|n| n.end - n.start >= 0.059);
    out
}
impl Note {
    pub fn hz(&self) -> f64 {
        440. * 2f64.powf((self.midi as f64 - 69. + self.cents / 100.) / 12.)
    }
}
fn quality(active: &BTreeMap<i32, usize>) -> (String, bool) {
    if active.is_empty() {
        return (String::new(), false);
    }
    let bass = active.keys().next().unwrap().rem_euclid(12);
    let pcs = active.keys().fold(0u16, |v, n| v | 1 << n.rem_euclid(12));
    if pcs.count_ones() == 1 {
        return (NAMES[bass as usize].into(), false);
    }
    let mut matches = vec![];
    for r in 0..12 {
        for &(s, intervals) in FORMS {
            if intervals.len() == pcs.count_ones() as usize
                && intervals.iter().all(|x| pcs & (1 << ((r + x) % 12)) != 0)
            {
                matches.push((r, format!("{}{s}", NAMES[r as usize])))
            }
        }
    }
    if matches.is_empty() {
        return ("?".into(), true);
    }
    let label = matches
        .iter()
        .find(|(r, _)| *r == bass)
        .unwrap_or(&matches[0])
        .1
        .clone();
    (label, matches.len() > 1)
}
impl Report {
    pub fn finish(&mut self) {
        self.notes.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut events = vec![];
        for n in &self.notes {
            events.push((n.start, n.midi, true, n.strength));
            events.push((n.end, n.midi, false, n.strength))
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut active = BTreeMap::new();
        let mut sum = 0.;
        let mut count = 0;
        let mut from = 0.;
        self.chords.clear();
        for (t, m, add, v) in events {
            if t - from > 1e-6 && count > 0 {
                let (label, ambiguous) = quality(&active);
                let single = active.keys().all(|n| {
                    n.rem_euclid(12) == active.first_key_value().unwrap().0.rem_euclid(12)
                });
                if let Some(prev) = self.chords.last_mut()
                    && prev.single == single
                    && prev.label == label
                    && (prev.end - from).abs() < 1e-5
                {
                    prev.end = t;
                    prev.strength = prev.strength.min(sum / count as f64)
                } else {
                    self.chords.push(Chord {
                        single,
                        start: from,
                        end: t,
                        label,
                        ambiguous,
                        strength: sum / count as f64,
                    })
                }
            }
            if add {
                *active.entry(m).or_insert(0) += 1;
                count += 1;
                sum += v
            } else {
                let entry = active.get_mut(&m).unwrap();
                *entry -= 1;
                if *entry == 0 {
                    active.remove(&m);
                }
                count -= 1;
                sum -= v
            }
            from = t;
        }
        self.chords.retain(|c| c.end - c.start >= 0.099);
        for c in &mut self.chords {
            if c.strength < 0.58 {
                c.ambiguous = true
            }
        }
    }
    pub(crate) fn stable_chords(&self) -> impl Iterator<Item = &Chord> {
        self.chords.iter().filter(|c| {
            !c.single
                && !c.ambiguous
                && c.label != "?"
                && c.strength >= 0.58
                && c.end - c.start >= 0.159
        })
    }
    pub fn terms(&self) -> BTreeSet<String> {
        self.notes
            .iter()
            .map(|n| format!("n{}", n.midi))
            .chain(self.stable_chords().map(|c| format!("c{}", c.label)))
            .collect()
    }
    pub fn project(&mut self, notes: &[Note], r: &fframes::SampleRegion) {
        let rate = f64::from(r.mix.rate);
        let shift = r
            .mix
            .timing
            .pitch_cents
            .map_or_else(|| 12. * rate.log2(), |v| v / 100.);
        let off = f64::from(r.mix.offset);
        let source = self.sources.len();
        self.region_ids.push(r.id.clone());
        self.sources.push(r.sample.clone());
        self.spans.push((r.start, r.start + r.duration));
        for n in notes {
            let a = ((n.start - off) / rate).max(0.);
            let b = ((n.end - off) / rate).min(r.duration);
            if a >= b {
                continue;
            }
            let (x, y) = if r.mix.reverse {
                (r.duration - b, r.duration - a)
            } else {
                (a, b)
            };
            let pitch = n.midi as f64 + n.cents / 100. + shift;
            self.notes.push(Note {
                start: r.start + x,
                end: r.start + y,
                midi: pitch.round() as i32,
                cents: (pitch - pitch.round()) * 100.,
                source,
                ..*n
            })
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inverted_and_ambiguous() {
        for &(suffix, steps) in FORMS {
            let a = steps.iter().map(|n| (60 + n, 1)).collect();
            assert_eq!(quality(&a).0, format!("C{suffix}"))
        }
        assert_eq!(quality(&BTreeMap::from([(52, 1), (55, 1), (60, 1)])).0, "C");
        assert!(quality(&BTreeMap::from([(48, 1), (50, 1), (55, 1)])).1);
        assert_eq!(term("chord:Bbm7").unwrap(), "cA#m7");
        assert_eq!(term("contains-note:C4").unwrap(), "n60");
    }
}

#[cfg(test)]
#[test]
fn trims_reverse_rate_and_silence() {
    let note = Note {
        start: 1.5,
        end: 2.,
        midi: 60,
        cents: 20.,
        strength: 0.9,
        source: 0,
    };
    let mut r = fframes::SampleRegion {
        id: "r1".into(),
        start: 10.,
        duration: 1.,
        sample: "hit".into(),
        mix: Default::default(),
    };
    r.mix.rate = 2.;
    r.mix.offset = 1.;
    r.mix.reverse = true;
    let mut out = Report::default();
    out.project(
        &[
            note.clone(),
            Note {
                start: 0.,
                end: 0.8,
                ..note.clone()
            },
        ],
        &r,
    );
    r.id = "r2".into();
    r.start = 14.;
    out.project(&[note], &r);
    out.finish();
    let n = &out.notes[0];
    assert_eq!((n.start, n.end, n.midi), (10.5, 10.75, 72));
    assert!((n.cents - 20.).abs() < 0.001);
    assert_eq!(out.notes.len(), 2);
    assert_eq!(out.chords.len(), 2);
    assert!(out.chords[0].single);
    assert_eq!(out.terms(), BTreeSet::from(["n72".into()]));
    assert_eq!(
        out.page(&serde_json::json!({"start_seconds":11,"end_seconds":14}))
            .unwrap()["span_count"],
        0
    );
}
