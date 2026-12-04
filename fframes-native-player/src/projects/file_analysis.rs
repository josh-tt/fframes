//! Versioned analysis of decoded samples. No filename or authored tag enters a measurement.
use flucoma_rs::{
    analyzation::{Loudness, MelBands, OnsetFunction, YinFft},
    fourier::{Stft, WindowType},
    segmentation::OnsetSlice,
};
use serde_json::{Value, json};
use std::path::Path;
pub(super) const VERSION: i32 = 3;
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
    let mut onset = OnsetSlice::new(N, N, 5)?;
    let mut starts = Vec::new();
    let mut frame = [0.; N];
    for start in (0..samples.len()).step_by(H) {
        fill(&mut frame, &samples[start..]);
        if onset.process_frame(&frame, OnsetFunction::PowerSpectrum, 5, 0.15, 2, 0) > 0. {
            starts.push(start);
        }
    }
    let mut dsp = Descriptors::new(sr)?;
    let mut families = dsp.summarize(&samples);
    families["timing"]["onset_count"] = json!(starts.len());
    families["timing"]["onset_seconds"] =
        json!(starts.iter().map(|i| *i as f64 / sr).collect::<Vec<_>>());
    let mut slices = Vec::with_capacity(starts.len());
    for (index, &start) in starts.iter().enumerate() {
        let end = starts.get(index + 1).copied().unwrap_or(samples.len());
        slices.push(json!({"index":index,"start_seconds":start as f64/sr,"end_seconds":end as f64/sr,"families":dsp.summarize(&samples[start..end])}));
    }
    Ok(
        json!({"analysis_sample_rate_hz":sr,"window_samples":N,"hop_samples":H,"channels":"mono downmix","families":families,"slices":slices}),
    )
}
const N: usize = 1024;
const H: usize = 256;
const B: usize = 40;
const C: usize = 13;
fn fill(frame: &mut [f64; N], samples: &[f32]) {
    frame.fill(0.);
    for (a, b) in frame.iter_mut().zip(samples) {
        *a = *b as f64
    }
}
struct Descriptors {
    sr: f64,
    stft: Stft,
    pitch: YinFft,
    loud: Loudness,
    mel: MelBands,
    dct: [[f64; B]; C],
}
impl Descriptors {
    fn new(sr: f64) -> Result<Self, String> {
        Ok(Self {
            sr,
            stft: Stft::new(N, N, H, WindowType::Hann)?,
            pitch: YinFft::new(N / 2 + 1)?,
            loud: Loudness::new(N, sr)?,
            mel: MelBands::new(B, N / 2 + 1, 20., sr / 2., sr, N)?,
            dct: std::array::from_fn(|k| {
                std::array::from_fn(|b| {
                    (if k == 0 { 1. / B as f64 } else { 2. / B as f64 }).sqrt()
                        * (std::f64::consts::PI * k as f64 * (b as f64 + 0.5) / B as f64).cos()
                })
            }),
        })
    }
    fn summarize(&mut self, samples: &[f32]) -> Value {
        let sr = self.sr;
        self.loud.reset();
        let mut mel_sum = [0.; B];
        let mut cepstrum = [0.; C];
        let mut chroma = [0.; 12];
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

        let mut frame = [0.; N];
        for start in (0..samples.len()).step_by(H) {
            fill(&mut frame, &samples[start..]);
            if start % N == 0 {
                loud_max = loud_max.max(self.loud.process_frame(&frame, true, false).loudness_db);
            }
            let mut mag = self.stft.process_frame(&frame).magnitudes();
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
            flat += (mag.iter().map(|m| m.max(1e-20).ln()).sum::<f64>() / mag.len() as f64).exp()
                / mean;
            crest += mag.iter().copied().fold(0., f64::max) / mean;
            let p = self.pitch.process_frame(&mag, 50., 2000., sr);
            if p.confidence >= 0.85 && (50.0..=2000.).contains(&p.pitch_hz) {
                pitches.push(p.pitch_hz)
            }
            // Pitch classes from interpolated local spectral peaks. Accumulate linear power.
            for i in 1..mag.len() - 1 {
                if mag[i] <= mag[i - 1] || mag[i] < mag[i + 1] {
                    continue;
                }
                let [l, m, r] = [mag[i - 1], mag[i], mag[i + 1]].map(|v| v.max(1e-20).ln());
                let delta = (0.5 * (l - r) / (l - 2. * m + r)).clamp(-0.5, 0.5);
                let f = (i as f64 + delta) * hz;
                if (55.0..=5000.).contains(&f) {
                    let note = (69. + 12. * (f / 440.).log2()).round() as i32;
                    chroma[note.rem_euclid(12) as usize] += mag[i] * mag[i];
                }
            }
            // The native power option squares the input tensor in place. Square in Rust
            // so the read-only slice passed through the binding stays read-only.
            for bin in &mut mag {
                *bin *= *bin;
            }
            let bands = self.mel.process_frame(&mag, false, false, false);
            let log_bands: [f64; B] = std::array::from_fn(|i| bands[i].max(1e-12).ln());
            for (sum, v) in mel_sum.iter_mut().zip(bands) {
                *sum += v
            }
            for (v, w) in cepstrum.iter_mut().zip(&self.dct) {
                *v += w
                    .iter()
                    .zip(log_bands.iter())
                    .map(|(x, y)| x * y)
                    .sum::<f64>();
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
        let energy: f64 = chroma.iter().sum();
        json!({
            "timing":{"duration_seconds":samples.len() as f64/sr},
            "level":{"sample_peak_dbfs":20.*(peak as f64).log10(),"maximum_frame_loudness_db":(peak>0.).then_some(loud_max),"time_to_peak_seconds":(peak>0.).then_some(peak_i as f64/sr),"peak_to_last_minus20db_seconds":(peak>0.).then_some(tail.saturating_sub(peak_i) as f64/sr)},
            "timbre":{"mean_centroid_hz":cents/n,"mean_spread_hz":spread/n,"mean_skewness":skew/n,"mean_kurtosis":kurt/n,"mean_rolloff95_hz":rolloff/n,"mean_flatness_ratio":flat/n,"mean_crest_ratio":crest/n,"mean_mel_power":(active>0).then(||mel_sum.map(|x|x/n).to_vec()),"mean_mfcc":(active>0).then(||cepstrum.map(|x|x/n))},
            "pitch":{"median_voiced_pitch_hz":reliable.then(||pitches[pitches.len()/2]),"voiced_frame_fraction":pitches.len() as f64/n,"chroma":(energy>0.).then(||chroma.map(|x|x/energy))}
        })
    }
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
        assert_eq!(silence["families"]["timing"]["onset_count"], 0);
        assert!(silence["families"]["pitch"]["median_voiced_pitch_hz"].is_null());
        let tone = fixture(|t| 0.5 * (t * 440. * std::f64::consts::TAU).sin());
        let s = &tone["families"];
        let c = s["pitch"]["chroma"].as_array().unwrap();
        assert_eq!(
            c.iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| a.as_f64().unwrap().total_cmp(&b.as_f64().unwrap()))
                .unwrap()
                .0,
            9
        );
        assert_eq!(s["timbre"]["mean_mel_power"].as_array().unwrap().len(), 40);
        assert_eq!(s["timbre"]["mean_mfcc"].as_array().unwrap().len(), 13);
        assert!(
            (s["pitch"]["median_voiced_pitch_hz"].as_f64().unwrap() - 440.).abs() < 12.,
            "{s}"
        );
        assert!((s["level"]["sample_peak_dbfs"].as_f64().unwrap() + 6.02).abs() < 0.02);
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
        let slices = hits["slices"].as_array().unwrap();
        assert_eq!(
            Some(slices.len() as u64),
            hits["families"]["timing"]["onset_count"].as_u64()
        );
        for (i, slice) in slices.iter().enumerate() {
            assert_eq!(slice["index"], i);
            assert_eq!(
                slice["start_seconds"],
                hits["families"]["timing"]["onset_seconds"][i]
            );
            let end = slice["end_seconds"].as_f64().unwrap();
            let start = slice["start_seconds"].as_f64().unwrap();
            assert!(end > start);
            assert!(
                (end - start
                    - slice["families"]["timing"]["duration_seconds"]
                        .as_f64()
                        .unwrap())
                .abs()
                    < 1e-10
            );
            assert_eq!(
                end,
                slices
                    .get(i + 1)
                    .map_or(1., |s| s["start_seconds"].as_f64().unwrap())
            );
        }
        for t in [0.2, 0.5, 0.8] {
            assert!(
                hits["families"]["timing"]["onset_seconds"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| (v.as_f64().unwrap() - t).abs() < 0.026),
                "{hits}"
            )
        }
    }
    #[test]
    fn capability_inventory_matches_produced_descriptor_fields() {
        let catalog: Value =
            serde_json::from_str(include_str!("../../analysis_capabilities.json")).unwrap();
        assert_eq!(catalog["schema_version"], VERSION);
        let file = fixture(|_| 0.);
        assert_eq!(file["slices"], json!([]));
        for (family, fields) in file["families"].as_object().unwrap() {
            let declared = catalog["families"][family]["supported"].as_array().unwrap();
            assert_eq!(fields.as_object().unwrap().len(), declared.len());
            for name in declared {
                assert!(fields.get(name.as_str().unwrap()).is_some())
            }
        }
        for (family, key) in [
            ("pitch", "chroma"),
            ("timbre", "mean_mfcc"),
            ("timbre", "mean_mel_power"),
        ] {
            assert!(file["families"][family][key].is_null())
        }
    }
}
