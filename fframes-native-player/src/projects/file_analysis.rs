//! Versioned analysis of decoded samples. No filename or authored tag enters a measurement.
use flucoma_rs::{
    analyzation::{Loudness, MelBands, OnsetFunction, YinFft},
    fourier::{Stft, WindowType},
    segmentation::OnsetSlice,
};
use serde_json::{Value, json};
use std::path::Path;
pub(super) const VERSION: i32 = 4;
pub(super) fn measure(path: &Path) -> Result<Value, String> {
    // Fixed rate makes the analysis window and pitch range comparable across files.
    measure_inner(path, false).map(|v| v.0)
}
pub(super) fn measure_profile(path: &Path) -> Result<(Value, super::rhythm::Profile), String> {
    let (value, p) = measure_inner(path, true)?;
    Ok((value, p.unwrap()))
}
fn measure_inner(
    path: &Path,
    collect: bool,
) -> Result<(Value, Option<super::rhythm::Profile>), String> {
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
    let starts = onsets(&samples, None)?;
    let mut dsp = Descriptors::new(sr)?;
    let mut profile = collect.then(|| super::rhythm::Profile::new(&samples));
    let mut families = dsp.describe(&samples, profile.as_mut())?;
    if let Some(p) = profile.as_mut() {
        p.finish()
    }
    families["timing"]["onset_count"] = json!(starts.len());
    families["timing"]["onset_seconds"] =
        json!(starts.iter().map(|i| *i as f64 / sr).collect::<Vec<_>>());
    let mut slices = Vec::with_capacity(starts.len());
    for (index, &start) in starts.iter().enumerate() {
        let end = starts.get(index + 1).copied().unwrap_or(samples.len());
        slices.push(json!({"index":index,"start_seconds":start as f64/sr,"end_seconds":end as f64/sr,"families":dsp.summarize(&samples[start..end])?}));
    }
    Ok((
        json!({"analysis_sample_rate_hz":sr,"window_samples":N,"hop_samples":H,"channels":"mono downmix","families":families,"slices":slices}),
        profile,
    ))
}
const N: usize = 1024;
const H: usize = 256;
const B: usize = 40;

fn fill(frame: &mut [f64; N], samples: &[f32]) {
    frame.fill(0.);
    for (a, b) in frame.iter_mut().zip(samples) {
        *a = *b as f64
    }
}
pub(super) struct Descriptors {
    sr: f64,
    stft: Stft,
    pitch: YinFft,
    loud: Loudness,
    mel: MelBands,
    clients: super::flucoma_clients::Clients,
}
impl Descriptors {
    pub(super) fn new(sr: f64) -> Result<Self, String> {
        Ok(Self {
            sr,
            stft: Stft::new(N, N, H, WindowType::Hann)?,
            pitch: YinFft::new(N / 2 + 1)?,
            loud: Loudness::new(N, sr)?,
            mel: MelBands::new(B, N / 2 + 1, 20., sr / 2., sr, N)?,
            clients: super::flucoma_clients::Clients::new(sr)?,
        })
    }
    pub(super) fn summarize(&mut self, samples: &[f32]) -> Result<Value, String> {
        self.describe(samples, None)
    }
    fn describe(
        &mut self,
        samples: &[f32],
        mut profile: Option<&mut super::rhythm::Profile>,
    ) -> Result<Value, String> {
        let sr = self.sr;
        self.loud.reset();
        let mut mel_sum = [0.; B];
        let raw = self.clients.means(samples)?;
        let mut loud_max = f64::NEG_INFINITY;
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
            let p = self.pitch.process_frame(&mag, 50., 2000., sr);
            if p.confidence >= 0.85 && (50.0..=2000.).contains(&p.pitch_hz) {
                pitches.push(p.pitch_hz)
            }
            // The native power option squares the input tensor in place. Square in Rust
            // so the read-only slice passed through the binding stays read-only.
            for bin in &mut mag {
                *bin *= *bin;
            }
            if let Some(p) = profile.as_deref_mut() {
                p.spectrum(start, &mag)
            }
            let bands = self.mel.process_frame(&mag, false, false, false);
            for (sum, v) in mel_sum.iter_mut().zip(bands) {
                *sum += v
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
        let valid = active > 0;
        Ok(json!({
            "timing":{"duration_seconds":samples.len() as f64/sr},
            "level":{"sample_peak_dbfs":20.*(peak as f64).log10(),"maximum_frame_loudness_db":(peak>0.).then_some(loud_max),"time_to_peak_seconds":(peak>0.).then_some(peak_i as f64/sr),"peak_to_last_minus20db_seconds":(peak>0.).then_some(tail.saturating_sub(peak_i) as f64/sr)},
            "timbre":{"mean_centroid_hz":valid.then_some(raw[25]),"mean_spread_hz":valid.then_some(raw[26]),"mean_skewness":valid.then_some(raw[27]),"mean_kurtosis":valid.then_some(raw[28]),"mean_rolloff95_hz":valid.then_some(raw[29]),"mean_flatness_db":valid.then_some(raw[30]),"mean_crest_db":valid.then_some(raw[31]),"mean_mel_power":(active>0).then(||mel_sum.map(|x|x/n).to_vec()),"mean_mfcc":valid.then_some(&raw[..13])},
            "pitch":{"median_voiced_pitch_hz":reliable.then(||pitches[pitches.len()/2]),"voiced_frame_fraction":pitches.len() as f64/n,"chroma":valid.then_some(&raw[13..25])}
        }))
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
            0
        );
        // Independent CLI 1.0.10 measurements on the same generated 1-second PCM16 tone.
        // Check all three clients, including chroma order and SpectralShape dB units.
        for (actual, expected) in [
            (&s["timbre"]["mean_mfcc"][0], -228.86857351),
            (&c[0], 0.31358490),
            (&s["timbre"]["mean_flatness_db"], -66.73116833),
            (&s["timbre"]["mean_crest_db"], 47.41576895),
        ] {
            assert!(
                (actual.as_f64().unwrap() - expected).abs() < 0.002,
                "{actual} vs {expected}"
            );
        }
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

pub(super) fn onsets(
    samples: &[f32],
    stop: Option<&std::sync::atomic::AtomicBool>,
) -> Result<Vec<usize>, String> {
    let mut onset = OnsetSlice::new(N, N, 5)?;
    let mut starts = Vec::new();
    let mut frame = [0.; N];
    for start in (0..samples.len()).step_by(H) {
        if let Some(stop) = stop {
            super::measurements::check(stop)?;
        }
        fill(&mut frame, &samples[start..]);
        if onset.process_frame(&frame, OnsetFunction::PowerSpectrum, 5, 0.15, 2, 0) > 0. {
            starts.push(start);
        }
    }
    Ok(starts)
}
