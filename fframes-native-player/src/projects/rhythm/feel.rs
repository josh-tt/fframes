//! Estimate recurring subdivisions from attacks in the existing 10 ms RMS profile.
//! Grid energy is deliberately not the input: binning to sixteenths loses triplets.
use serde_json::{Value, json};

pub(in crate::projects) fn estimate(envelope: &[u8], bpm: f64, origin: f64) -> Value {
    let unknown = json!({"label":"unknown"});
    if !(20.0..=300.).contains(&bpm) || !origin.is_finite() {
        return unknown;
    }
    // Rising edges, with 30 ms of history and a short refractory period. Keep
    // the strongest edge in an attack, not all the bins along its slope.
    let mut edges = Vec::<(usize, u8)>::new();
    for (i, &v) in envelope.iter().enumerate() {
        let base = if i == 0 {
            0
        } else {
            *envelope[i.saturating_sub(3)..i].iter().min().unwrap()
        };
        let rise = v.saturating_sub(base);
        if rise < 24 {
            continue;
        }
        if let Some(last) = edges.last_mut().filter(|last| i - last.0 < 4) {
            if rise > last.1 {
                *last = (i, rise);
            }
        } else {
            edges.push((i, rise));
        }
    }
    let max = edges.iter().map(|e| e.1).max().unwrap_or(0);
    let hits: Vec<_> = edges
        .iter()
        .filter(|e| e.1 >= max / 5)
        .map(|e| (e.0 as f64 * 0.01 + 0.005 - origin) * bpm / 60.)
        .collect();
    if hits.len() < 6 {
        return unknown;
    }
    // Require several pairs within the same pulse. An isolated offbeat or a
    // four-on-the-floor kick alone cannot distinguish straight from swung.
    for pulses in [1., 2.] {
        let tolerance = (0.014 * bpm / 60. * pulses).clamp(0.032, 0.060);
        let mut pairs = std::collections::BTreeMap::<i64, Vec<f64>>::new();
        for &beat in &hits {
            let x = beat * pulses;
            let k = (x + tolerance).floor();
            pairs.entry(k as i64).or_default().push(x - k);
        }
        let mut thirds = 0;
        let mut single_downbeats = 0;

        let mut offbeats = Vec::new();
        for phases in pairs.values() {
            let Some(&first) = phases.first().filter(|p| p.abs() <= tolerance) else {
                continue;
            };
            let off = |i: usize| phases[i] - first;
            match phases.len() {
                1 => single_downbeats += 1,
                3 if (off(1) - 1. / 3.).abs() <= tolerance
                    && (off(2) - 2. / 3.).abs() <= tolerance =>
                {
                    thirds += 1
                }
                2 => offbeats.push(off(1)),
                _ => {}
            }
        }
        // A single coherent feel must account for most detected attacks.
        // A rest can leave a lone downbeat. It is compatible with either
        // pattern but must never count as evidence for one.
        let supported = |n: usize, width: usize| {
            n >= 3
                && n * width * 2 >= hits.len()
                && (n * width + single_downbeats) * 4 >= hits.len() * 3
        };
        let unit = if pulses == 1. { "8ths" } else { "16ths" };
        if supported(thirds, 3) {
            return json!({"label":"triplet","unit":unit,"groups":thirds});
        }
        // At fast tempos one 10 ms frame spans almost 6% of an eighth.
        // Classify the median, so rounding never votes twice for one pair.
        if supported(offbeats.len(), 2) {
            offbeats.sort_by(f64::total_cmp);
            let median = (offbeats[offbeats.len() / 2] + offbeats[(offbeats.len() - 1) / 2]) * 0.5;
            let consistent = offbeats
                .iter()
                .filter(|&&x| (x - median).abs() <= tolerance)
                .count();
            if !supported(consistent, 2) {
                continue;
            }
            if (median - 0.5).abs() <= 0.04 {
                return json!({"label":"straight","unit":unit,"groups":consistent});
            }
            if (0.565..=0.71).contains(&median) {
                return json!({"label":"swung","unit":unit,"groups":consistent,"swing_percent":(100.*median).round() as u8});
            }
        }
    }
    unknown
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(bpm: f64, origin: f64, phases: &[f64]) -> Value {
        let mut x = vec![0; ((origin + 8. * 60. / bpm) * 100.).ceil() as usize];
        for b in 0..8 {
            for &p in phases {
                let i = ((origin + (b as f64 + p) * 60. / bpm) * 100.).floor() as usize;
                x[i] = 255;
            }
        }
        estimate(&x, bpm, origin)
    }
    #[test]
    fn distinguishes_complete_triplets_from_shuffle_and_straight_pairs() {
        for tempo in [93., 123., 126., 129., 172.] {
            for origin in [0., 0.073] {
                for (pattern, label, unit) in [
                    (&[0., 0.5][..], "straight", "8ths"),
                    (&[0., 0.25, 0.5, 0.75], "straight", "16ths"),
                    (&[0., 1. / 3., 2. / 3.], "triplet", "8ths"),
                    (&[0., 2. / 3.], "swung", "8ths"),
                    (&[0., 0.6], "swung", "8ths"),
                    (&[0., 0.3, 0.5, 0.8], "swung", "16ths"),
                    (
                        &[0., 1. / 6., 2. / 6., 0.5, 4. / 6., 5. / 6.],
                        "triplet",
                        "16ths",
                    ),
                ] {
                    let r = run(tempo, origin, pattern);
                    assert_eq!(r["label"], label, "{tempo} {origin} {pattern:?} {r}");
                    assert_eq!(r["unit"], unit);
                }
            }
        }
    }
    #[test]
    fn occasional_rests_preserve_the_recurring_pattern() {
        for (positions, label) in [
            (&[0, 25][..], "straight"),
            (&[0, 30], "swung"),
            (&[0, 17, 33], "triplet"),
        ] {
            let mut x = vec![0; 400];
            for b in 0..8 {
                for &i in positions {
                    if i == 0 || b % 2 == 0 {
                        x[b * 50 + i] = 240;
                    }
                }
            }
            assert_eq!(estimate(&x, 120., 0.)["label"], label);
        }
    }
    #[test]
    fn ambiguous_pulses_and_mixed_subdivisions_are_not_guesses() {
        for p in [&[][..], &[0.], &[0.5], &[0., 1. / 3., 0.5, 2. / 3.]] {
            assert_eq!(run(120., 0., p)["label"], "unknown");
        }
    }
}
