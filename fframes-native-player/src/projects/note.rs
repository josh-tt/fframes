//! Read-time note labels for the existing measured pitch. No changes to cached audio analysis.
use serde_json::{Value, json};

fn pitch_number(hz: f64) -> Option<(i32, f64)> {
    if !hz.is_finite() || hz <= 0.0 {
        return None;
    }
    let fractional = 69.0 + 12.0 * (hz / 440.0).log2();
    let note = fractional.round() as i32;
    if !(0..=127).contains(&note) {
        return None;
    }
    Some((note, (fractional - note as f64) * 100.))
}
pub(super) fn midi(hz: f64) -> Option<i32> {
    pitch_number(hz).map(|p| p.0)
}
fn nearest(hz: f64) -> Option<(String, i32, f64)> {
    let (note, cents) = pitch_number(hz)?;
    let name = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ][note as usize % 12];
    Some((format!("{name}{}", note / 12 - 1), note, cents))
}

pub(crate) fn annotate(families: &mut Value) {
    let Some(pitch) = families.get_mut("pitch").and_then(Value::as_object_mut) else {
        return;
    };
    let note = pitch
        .get("median_voiced_pitch_hz")
        .and_then(Value::as_f64)
        .and_then(nearest);
    pitch.insert("nearest_note".into(), json!(note.as_ref().map(|n| &n.0)));
    pitch.insert(
        "nearest_midi_note".into(),
        json!(note.as_ref().map(|n| n.1)),
    );
    pitch.insert(
        "nearest_note_cents_offset".into(),
        json!(note.as_ref().map(|n| n.2)),
    );
}

/// Bare note names also match text. The explicit prefix reserves measured pitch only.
pub(super) struct LibraryQuery {
    text: String,
    note: Option<i32>,
    only_note: bool,
}
impl LibraryQuery {
    pub fn new(input: &str) -> Self {
        let text = input.trim().to_lowercase();
        let token = text.strip_prefix("note:");
        let note = parse_note(token.unwrap_or(&text).trim());
        Self {
            only_note: token.is_some(),
            note,
            text,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    pub fn matches(
        &self,
        name: &str,
        metadata: Option<&super::file_metadata::Record>,
        measured: Option<i32>,
    ) -> bool {
        self.note.is_some() && self.note == measured
            || !self.only_note
                && (self.is_empty()
                    || name.to_lowercase().contains(&self.text)
                    || metadata.is_some_and(|r| r.matches(&self.text)))
    }
    pub fn matched_pitch(&self, measured: Option<i32>) -> bool {
        self.note.is_some() && self.note == measured
    }
}
pub(super) fn parse_note(s: &str) -> Option<i32> {
    let mut chars = s.chars();
    let pitch = match chars.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let mut rest = chars.as_str();
    let accidental = match rest.chars().next()? {
        a @ ('#' | '♯' | 'b' | '♭') => {
            rest = &rest[a.len_utf8()..];
            if matches!(a, '#' | '♯') { 1 } else { -1 }
        }
        _ => 0,
    };
    if rest.len() > 2 {
        return None;
    }
    let octave = rest.parse::<i32>().ok()?;
    if octave.to_string() != rest {
        return None;
    }
    let midi = (octave + 1) * 12 + pitch + accidental;
    (0..=127).contains(&midi).then_some(midi)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concert_pitch_detuning_and_octaves() {
        assert_eq!(nearest(440.), Some(("A4".into(), 69, 0.)));
        for (midi, name, cents) in [
            (60, "C4", 0.),
            (61, "C#4", -12.),
            (0, "C-1", 0.),
            (127, "G9", 0.),
        ] {
            let hz = 440. * 2f64.powf((midi as f64 - 69. + cents / 100.) / 12.);
            let (n, m, c) = nearest(hz).unwrap();
            assert_eq!((n.as_str(), m), (name, midi));
            assert!((c - cents).abs() < 1e-8);
        }
        assert!((nearest(442.).unwrap().2 - 7.8514).abs() < 0.001);
        for hz in [f64::NAN, 0., -1., f64::INFINITY, 1.] {
            assert!(nearest(hz).is_none());
        }
    }
    #[test]
    fn query_matches_note_or_text_with_octave_and_accidentals() {
        for q in [" A#4 ", "Bb4", "a♯4", "b♭4"] {
            assert!(LibraryQuery::new(q).matches("hit", None, Some(70)));
        }
        assert!(LibraryQuery::new("A4").matches("pad a4", None, None));
        assert!(LibraryQuery::new("NOTE:a4").matches("pad", None, Some(69)));
        for q in ["note:A4", "note:H4", "note:", "note:C500"] {
            assert!(!LibraryQuery::new(q).matches("note:a4 pad", None, None));
        }
        assert!(!LibraryQuery::new("A4 bass").matches("bass", None, Some(69)));
        assert!(!LibraryQuery::new("a4").matches("pad", None, Some(57)));
    }
    #[test]
    fn unknown_pitch_has_three_explicit_nulls() {
        let mut f = json!({"pitch":{"median_voiced_pitch_hz":null}});
        annotate(&mut f);
        for k in [
            "nearest_note",
            "nearest_midi_note",
            "nearest_note_cents_offset",
        ] {
            assert_eq!(f["pitch"].get(k), Some(&Value::Null));
        }
    }
}
