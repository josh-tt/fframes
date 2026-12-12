//! Musical aggregation over the two channel profiles already used by the mix report.
use super::super::file_analysis::onsets;
use super::*;

const BLOCK: usize = SR / 100;
fn power(frames: &[[f32; 6]], start: f64, end: f64) -> [f64; 6] {
    let mut sums = [0.; 6];
    let a = start * 100.;
    let b = end * 100.;
    let first = a.floor() as usize;
    for (i, row) in frames
        .iter()
        .enumerate()
        .take(b.ceil() as usize)
        .skip(first)
    {
        let weight = (b.min(i as f64 + 1.) - a.max(i as f64)) / (b - a);
        for (sum, x) in sums.iter_mut().zip(row) {
            *sum += weight * f64::from(*x)
        }
    }
    sums
}
fn db(p: f64) -> Option<f64> {
    (p > 0.).then(|| 10. * p.log10())
}

pub(super) fn series(
    grid: Option<fframes::MusicalGrid>,
    start: f64,
    profiles: &[Profile],
    channels: [&[f32]; 2],
    curves: fframes::LoudnessCurves,
    stop: &AtomicBool,
) -> Result<Value> {
    let duration = channels[0].len() as f64 / SR as f64;
    let end = start + duration;
    let interval = grid.map_or(1., |g| g.bar());
    if !interval.is_finite() || interval <= 0. || duration / interval > 100_000. {
        return Err("Invalid grid or too many bars. Select a shorter range.".into());
    }
    // Average channel power rather than downmixing out-of-phase signals.
    let frames: Vec<_> = profiles[0]
        .frames
        .iter()
        .zip(&profiles[1].frames)
        .map(|(l, r)| std::array::from_fn(|i| l[i] * 0.5 + r[i] * 0.5))
        .collect();
    debug_assert_eq!(frames.len(), channels[0].len().div_ceil(BLOCK));
    let mut attacks = onsets(channels[0], Some(stop))?;
    attacks.extend(onsets(channels[1], Some(stop))?);
    attacks.sort_unstable();
    attacks.dedup_by(|b, a| *b - *a < SR / 50);
    let step = grid.map_or(0.125, |g| g.quarter() / 4.);
    let first = (start / interval + 1e-9).floor() as usize;
    let mut rows = Vec::new();
    let mut peak = 0f64;
    for i in first..=((end / interval).floor() as usize) {
        check(stop)?;
        let a = (i as f64 * interval).max(start);
        let b = ((i + 1) as f64 * interval).min(end);
        if b - a < 0.5 / SR as f64 {
            continue;
        }
        let level = power(&frames, a - start, b - start);
        let mut cells = Vec::new();
        let mut t = a;
        while t < b - 1e-10 {
            let next = (((t / step + 1e-9).floor() + 1.) * step).min(b);
            if next <= t {
                break;
            }
            let v = power(&frames, t - start, next - start)[0];
            peak = peak.max(v);
            cells.push(v);
            t = next;
        }
        let count =
            |s: f64| attacks.partition_point(|x| *x < ((s - start) * SR as f64).round() as usize);
        rows.push((i, a, b, level, cells, count(b) - count(a)));
    }
    let bars: Vec<_> = rows
        .into_iter()
        .map(|(i, a, b, p, cells, hits)| {
            let total = p[1..].iter().sum::<f64>();
            let density = cells
                .iter()
                .filter(|x| **x > 0. && **x >= peak * 0.01)
                .count() as f64
                / cells.len().max(1) as f64;
            json!({"bar":grid.map(|_|i+1),"start_seconds":a,"end_seconds":b,"rms_dbfs":db(p[0]),
            "bands_dbfs":p[1..].iter().copied().map(db).collect::<Vec<_>>(),
            "band_fraction":(total>0.).then(||p[1..].iter().map(|x|x/total).collect::<Vec<_>>()),
            "onset_count":hits,"density":density})
        })
        .collect();
    Ok(
        json!({"basis":if grid.is_some(){"bars"}else{"seconds"},"grid":grid,"bars":bars,"total":bars.len(),
        "density_threshold_db_relative":-20,"cell_seconds":step,"band_edges_hz":super::super::rhythm::EDGES,
        "hop_seconds":0.1,"window_start_seconds":start,"momentary_window_seconds":0.4,"short_term_window_seconds":3.,
        "momentary_lufs":curves.momentary,"short_term_lufs":curves.short_term}),
    )
}

impl Snapshot {
    pub(crate) fn energy(&self, mut args: Value, stop: &AtomicBool, all: bool) -> Result<Value> {
        let obj = args
            .as_object_mut()
            .ok_or("Expected an energy map request")?;
        let offset: usize = serde_json::from_value(obj.remove("offset").unwrap_or(json!(0)))
            .map_err(|_| "Invalid offset")?;
        let limit: usize = serde_json::from_value(obj.remove("limit").unwrap_or(json!(64)))
            .map_err(|_| "Invalid limit")?;
        if !(1..=128).contains(&limit) {
            return Err("Expected 1 to 128 intervals".into());
        }
        let mut v = self.cached(args, "energy", stop, |a| {
            self.render_mix(a, stop, false, true)
        })?;
        if all {
            return Ok(v);
        }
        let total = v["total"].as_u64().unwrap() as usize;
        if offset >= total {
            return Err("Energy offset out of range".into());
        }
        let end = (offset + limit).min(total);
        let start = v["window_start_seconds"].as_f64().unwrap();
        let hop = |i: usize| {
            (((v["bars"][i]["start_seconds"].as_f64().unwrap() - start) * 10. - 1e-8).ceil())
                as usize
        };
        let from = hop(offset);
        let to = if end < total { hop(end) } else { usize::MAX };
        for key in ["momentary_lufs", "short_term_lufs"] {
            let curve = v[key].as_array_mut().unwrap();
            curve.truncate(to);
            curve.drain(..from.min(curve.len()));
        }
        let rows = v["bars"].as_array_mut().unwrap();
        rows.truncate(end);
        rows.drain(..offset);
        v["window_start_seconds"] = json!(start + from as f64 / 10.);
        v["offset"] = json!(offset);
        v["next_offset"] = json!((end < total).then_some(end));
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stereo_power_partial_bars_and_activity() {
        let stop = AtomicBool::new(false);
        let grid = fframes::MusicalGrid {
            bpm: 120.,
            numerator: 3,
            denominator: 4,
        };
        let l: Vec<f32> = (0..4 * SR)
            .map(|i| {
                let t = i as f32 / SR as f32;
                let hz = if i < SR * 3 / 2 { 1000. } else { 90. };
                (t * hz * std::f32::consts::TAU).sin() * 0.2
            })
            .collect();
        let r: Vec<_> = l.iter().map(|v| -v).collect();
        let profiles = [
            Profile::compute(&l, &stop).unwrap(),
            Profile::compute(&r, &stop).unwrap(),
        ];
        let (summary, curves) = fframes::analyze_audio_with_curves(&l, &r, SR, &[]);
        let v = series(Some(grid), 0., &profiles, [&l, &r], curves, &stop).unwrap();
        assert_eq!(v["total"], 3);
        assert_eq!(v["bars"][2]["end_seconds"], 4.);
        assert_eq!(v["bars"][0]["density"], 1.);
        assert!(v["bars"][0]["band_fraction"][3].as_f64().unwrap() > 0.9);
        assert!(v["bars"][1]["band_fraction"][1].as_f64().unwrap() > 0.8);
        assert!(
            (v["bars"][0]["rms_dbfs"].as_f64().unwrap()
                - v["bars"][1]["rms_dbfs"].as_f64().unwrap())
            .abs()
                < 0.1
        );
        assert_eq!(
            v["momentary_lufs"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_f64)
                .reduce(f64::max)
                .map(|x| (x * 100.).round() / 100.),
            summary.max_momentary_lufs
        );
        assert_eq!(v["short_term_lufs"].as_array().unwrap().len(), 11);
    }
    #[test]
    fn build_and_isolated_attacks_have_different_density() {
        let stop = AtomicBool::new(false);
        let signal: Vec<_> = (0..5 * SR)
            .map(|i| {
                let t = i as f32 / SR as f32;
                let amplitude = if i < 3 * SR {
                    0.03 + 0.07 * t
                } else if i < 4 * SR {
                    0.24
                } else if i % (SR / 2) < SR / 20 {
                    0.4
                } else {
                    0.
                };
                amplitude * (t * 90. * std::f32::consts::TAU).sin()
            })
            .collect();
        let profiles = [
            Profile::compute(&signal, &stop).unwrap(),
            Profile::compute(&signal, &stop).unwrap(),
        ];
        let (_, curves) = fframes::analyze_audio_with_curves(&signal, &signal, SR, &[]);
        let v = series(None, 0., &profiles, [&signal, &signal], curves, &stop).unwrap();
        let rows = &v["bars"];
        for n in 1..4 {
            assert!(
                rows[n]["rms_dbfs"].as_f64().unwrap() > rows[n - 1]["rms_dbfs"].as_f64().unwrap()
            );
        }
        assert_eq!(rows[3]["density"], 1.);
        assert!(rows[4]["density"].as_f64().unwrap() < 0.5);
        assert!(rows[4]["onset_count"].as_u64().unwrap() > 0);
    }

    #[test]
    fn silence_and_page_boundaries() {
        let s = Snapshot {
            song: Default::default(),
            bank: Default::default(),
            staged: Default::default(),
            duration: 4.25,
            cycle: Some(0.25..4.25),
        };
        let stop = AtomicBool::new(false);
        let a = s
            .energy(json!({"cycle":true,"limit":2}), &stop, false)
            .unwrap();
        let b = s
            .energy(json!({"cycle":true,"offset":2}), &stop, false)
            .unwrap();
        assert_eq!(a["basis"], "seconds");
        assert_eq!(a["bars"][0]["start_seconds"], 0.25);
        assert_eq!(a["bars"][0]["density"], 0.);
        assert!(a["bars"][0]["rms_dbfs"].is_null());
        assert_eq!(a["next_offset"], 2);
        assert_eq!(
            a["momentary_lufs"].as_array().unwrap().len()
                + b["momentary_lufs"].as_array().unwrap().len(),
            37
        );
        assert!(s.energy(json!({"limit":129}), &stop, false).is_err());
    }
}
