//! Read-time note labels for the existing measured pitch. No changes to cached audio analysis.
use serde_json::{Value, json};

fn nearest(hz: f64) -> Option<(String, i32, f64)> {
    if !hz.is_finite() || hz <= 0.0 {
        return None;
    }
    let fractional = 69.0 + 12.0 * (hz / 440.0).log2();
    let note = fractional.round() as i32;
    if !(0..=127).contains(&note) {
        return None;
    }
    let name = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ][note as usize % 12];
    Some((
        format!("{name}{}", note / 12 - 1),
        note,
        (fractional - note as f64) * 100.0,
    ))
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
