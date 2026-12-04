//! Versioned analysis of decoded samples. No filename or authored tag enters a measurement.
use flucoma_rs::{
    analyzation::{Loudness, OnsetFunction, YinFft},
    fourier::{Stft, WindowType},
    segmentation::OnsetSlice,
};
use serde_json::{Value, json};
use std::path::Path;
pub(super) const VERSION: i32 = 2;
pub(super) fn measure(path: &Path) -> Result<Value, String> {
    // Fixed rate makes the analysis window and pitch range comparable across files.
    let a =
        fframes::media::PreloadedAudioData::decode_raw_file_stereo(Some(44100), &path.to_owned())
            .map_err(|e| format!("{e:?}"))?;
    let sr = a.sample_rate as f64;
    let mut samples = a.samples.into_owned();
    if let Some(right) = a.right {
        for (l, r) in samples.iter_mut().zip(right.iter()) {
            *l = 0.5 * *l + 0.5 * *r;
        }
    }
    if samples.is_empty() || samples.iter().any(|s| !s.is_finite()) {
        return Err("No finite audio buffer".into());
    }
    const N: usize = 1024;
    const H: usize = 256;
    let mut stft = Stft::new(N, N, H, WindowType::Hann)?;
    let mut pitch = YinFft::new(N / 2 + 1)?;
    let mut onset = OnsetSlice::new(N, N, 5)?;
    let mut loud = Loudness::new(N, sr)?;
    let mut loud_max = f64::NEG_INFINITY;
    let mut cents = 0.;
    let mut rolloff = 0.;
    let mut flat = 0.;
    let mut spread = 0.;
    let mut skew = 0.;
    let mut kurt = 0.;
    let mut crest = 0.;
    let mut active = 0;
    let mut pitches = vec![];
    let mut cuts = vec![];
    let mut frame = [0.; N];
    for start in (0..samples.len()).step_by(H) {
        frame.fill(0.);
        for (a, b) in frame.iter_mut().zip(&samples[start..]) {
            *a = *b as f64
        }
        if start % N == 0 {
            loud_max = loud_max.max(loud.process_frame(&frame, true, false).loudness_db);
        }
        if onset.process_frame(&frame, OnsetFunction::PowerSpectrum, 5, 0.15, 2, 0) > 0. {
            cuts.push(start as f64 / sr);
        }
        let mag = stft.process_frame(&frame).magnitudes();
        let sum: f64 = mag.iter().sum();
        if sum < 1e-7 {
            continue;
        }
        active += 1;
        let hz = sr / N as f64;
        let center = mag
            .iter()
            .enumerate()
            .map(|(i, m)| i as f64 * hz * m)
            .sum::<f64>()
            / sum;
        cents += center;
        let mut moments = [0.; 3];
        let mut cumulative = 0.;
        let mut boundary = None;
        for (i, &m) in mag.iter().enumerate() {
            let d = i as f64 * hz - center;
            for (j, v) in moments.iter_mut().enumerate() {
                *v += m * d.powi(j as i32 + 2) / sum
            }
            cumulative += m;
            if boundary.is_none() && cumulative >= sum * 0.95 {
                boundary = Some(i)
            }
        }
        let sigma = moments[0].sqrt();
        spread += sigma;
        if sigma > 1e-9 {
            skew += moments[1] / sigma.powi(3);
            kurt += moments[2] / sigma.powi(4)
        }
        rolloff += boundary.unwrap_or(mag.len() - 1) as f64 * hz;
        let mean = sum / mag.len() as f64;
        flat +=
            (mag.iter().map(|m| m.max(1e-20).ln()).sum::<f64>() / mag.len() as f64).exp() / mean;
        crest += mag.iter().copied().fold(0., f64::max) / mean;
        let p = pitch.process_frame(&mag, 50., 2000., sr);
        if p.confidence >= 0.85 && (50.0..=2000.).contains(&p.pitch_hz) {
            pitches.push(p.pitch_hz)
        }
    }
    pitches.sort_by(f64::total_cmp);
    let reliable = pitches.len() >= 3 && pitches.len() * 2 >= active;
    let n = active as f64;
    let peak = samples.iter().map(|v| v.abs()).fold(0., f32::max);
    let peak_i = samples.iter().position(|v| v.abs() == peak).unwrap_or(0);
    let tail = samples
        .iter()
        .rposition(|v| v.abs() >= peak * 0.1)
        .unwrap_or(peak_i);
    Ok(
        json!({"backend":"FluCoMa (OnsetSlice, STFT, YINFFT, Loudness)","analysis_sample_rate_hz":sr,"window_samples":N,"hop_samples":H,"channels":"mono downmix","summary":{
    "duration_seconds":samples.len() as f64/sr,"sample_peak_dbfs":20.*(peak as f64).log10(),"maximum_frame_loudness_db":(peak>0.).then_some(loud_max),"time_to_peak_seconds":(peak>0.).then_some(peak_i as f64/sr),"peak_to_last_minus20db_seconds":(peak>0.).then_some(tail.saturating_sub(peak_i) as f64/sr),
    "mean_centroid_hz":cents/n,"mean_spread_hz":spread/n,"mean_skewness":skew/n,"mean_kurtosis":kurt/n,"mean_rolloff95_hz":rolloff/n,"mean_flatness_ratio":flat/n,"mean_crest_ratio":crest/n,"median_voiced_pitch_hz":reliable.then(||pitches[pitches.len()/2]),"voiced_frame_fraction":pitches.len() as f64/n,"onset_count":cuts.len()},"onset_seconds":cuts}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(signal: impl Fn(f64) -> f64) -> Value {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("control.wav");
        let n = 44100u32;
        let mut b = b"RIFF".to_vec();
        b.extend((36 + n * 2).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(n.to_le_bytes());
        b.extend((n * 2).to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend((n * 2).to_le_bytes());
        for i in 0..n {
            b.extend(((signal(i as f64 / n as f64) * 32767.) as i16).to_le_bytes());
        }
        std::fs::write(&path, b).unwrap();
        measure(&path).unwrap()
    }
    #[test]
    fn silence_has_no_hits_or_pitch_and_tone_recovers_pitch_and_peak() {
        let silence = fixture(|_| 0.);
        assert_eq!(silence["summary"]["onset_count"], 0);
        assert!(silence["summary"]["median_voiced_pitch_hz"].is_null());
        let tone = fixture(|t| 0.5 * (t * 440. * std::f64::consts::TAU).sin());
        let s = &tone["summary"];
        assert!(
            (s["median_voiced_pitch_hz"].as_f64().unwrap() - 440.).abs() < 12.,
            "{s}"
        );
        assert!((s["sample_peak_dbfs"].as_f64().unwrap() + 6.02).abs() < 0.02);
        let hits = fixture(|t| {
            if [0.2, 0.5, 0.8]
                .iter()
                .any(|h| (0.0..0.002).contains(&(t - h)))
            {
                0.8
            } else {
                0.
            }
        });
        for t in [0.2, 0.5, 0.8] {
            assert!(
                hits["onset_seconds"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| (v.as_f64().unwrap() - t).abs() < 0.026),
                "{hits}"
            )
        }
    }
}
