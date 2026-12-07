//! Immutable analysis snapshots shared by Arrange, the session and the Agent.
use super::{document::Result, rhythm::Profile};
use fframes::{
    AudioMixOptions, AudioMixer, AudioTimelineSamples, CombinedMediaProvider, MediaProvider,
    ProjectAudioBank, SampleArrangement, TimeBase,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

pub(super) const SR: usize = 44100;
pub(crate) struct Snapshot {
    pub song: SampleArrangement,
    pub duration: f64,
    pub cycle: Option<Range<f64>>,
    pub bank: Arc<ProjectAudioBank>,
    pub staged: ProjectAudioBank,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct MixRequest {
    track_ids: Vec<String>,
    section_id: Option<String>,
    cycle: bool,
    start_seconds: Option<f64>,
    end_seconds: Option<f64>,
}
impl Snapshot {
    pub fn provider(&self) -> CombinedMediaProvider<'_, 2> {
        CombinedMediaProvider::from([&self.staged as &dyn MediaProvider, self.bank.as_ref()])
    }
    pub fn mix(mut self, args: Value, stop: &AtomicBool) -> Result<Value> {
        let q: MixRequest = serde_json::from_value(args).map_err(|e| e.to_string())?;
        let seconds = q.start_seconds.is_some() || q.end_seconds.is_some();
        if seconds as usize + q.cycle as usize + q.section_id.is_some() as usize > 1 {
            return Err("Choose one range, cycle or section".into());
        }
        let sections = &self.song.sections;
        let range = if let Some(id) = q.section_id.as_ref() {
            let i = sections
                .iter()
                .position(|s| &s.id == id)
                .ok_or("Unknown section")?;
            sections[i].start..sections.get(i + 1).map_or(self.duration, |s| s.start)
        } else if q.cycle {
            self.cycle.clone().ok_or("Mark a cycle first")?
        } else {
            q.start_seconds.unwrap_or(0.)..q.end_seconds.unwrap_or(self.duration)
        };
        if !(range.start >= 0. && range.end <= self.duration + 1e-7 && range.end > range.start) {
            return Err("Range outside the song".into());
        }
        if !q.track_ids.is_empty() {
            for id in &q.track_ids {
                if !self.song.tracks.iter().any(|t| &t.id == id) {
                    return Err(format!("Unknown track {id}"));
                }
            }
            // Keep all lanes so that a solo outside the requested set is respected.
            for t in &mut self.song.tracks {
                if !q.track_ids.contains(&t.id) {
                    t.regions.clear()
                }
            }
        }
        let sample = |x: f64| (x * SR as f64).round() as usize;
        let span = sample(range.start)..sample(range.end);
        if span.is_empty() || span.len() > SR * 1800 {
            return Err("Select a nonempty range up to 30 minutes".into());
        }
        let bank = self.provider();
        let map = self.song.append_to(fframes::AudioMap(None));
        let resolved = map
            .resolve_with_scenes::<AudioTimelineSamples>(
                None,
                &TimeBase {
                    fps: 30,
                    sample_rate: SR,
                },
                |k| {
                    Ok(bank
                        .resolve_audio(k)
                        .map_or(0., |a| a.duration_in_seconds() as f64))
                },
            )
            .map_err(|e| e.to_string())?;
        let opts = AudioMixOptions {
            master_gain_db: self.song.master_gain_db.unwrap_or_default(),
            ..Default::default()
        };
        let mut mixer = AudioMixer::new(
            resolved.as_ref(),
            Some(&bank),
            SR,
            0..sample(self.duration),
            sample(self.duration),
            opts,
        );
        if !mixer.missing_files().is_empty() {
            return Err(format!(
                "Missing audio: {}",
                mixer.missing_files().join(", ")
            ));
        }
        let (mut l, mut r) = (
            Vec::with_capacity(span.len()),
            Vec::with_capacity(span.len()),
        );
        let (mut a, mut b) = ([0.; 4096], [0.; 4096]);
        // Warm effects and limiter from song start. Cutting the mixer at the range would add fades.
        for i in (0..span.end).step_by(4096) {
            check(stop)?;
            let n = 4096.min(sample(self.duration) - i);
            mixer.render(i, &mut a[..n], &mut b[..n]);
            let from = span.start.saturating_sub(i).min(n);
            let to = (span.end - i).min(n);
            l.extend_from_slice(&a[from..to]);
            r.extend_from_slice(&b[from..to]);
        }
        let labels = sections
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let start = sample(s.start).max(span.start);
                let end =
                    sample(sections.get(i + 1).map_or(self.duration, |s| s.start)).min(span.end);
                (start < end).then(|| (s.name.clone(), start - span.start..end - span.start))
            })
            .collect::<Vec<_>>();
        check(stop)?;
        let mut report = fframes::analyze_audio(&l, &r, SR, &labels);
        for s in &mut report.sections {
            s.start_seconds += range.start;
            s.end_seconds += range.start;
        }
        for s in &mut report.silent_ranges {
            s[0] += range.start;
            s[1] += range.start
        }
        let mut v = json!(report);
        let mut sum = [0.; 5];
        let mut stereo = [0.; 3];
        for ch in [&l, &r] {
            let profile = Profile::compute(ch, stop)?;
            for row in &profile.frames {
                for (total, p) in sum.iter_mut().zip(&row[1..]) {
                    *total += *p as f64
                }
            }
        }
        for (&x, &y) in l.iter().zip(&r) {
            let (x, y) = (x as f64, y as f64);
            stereo[0] += x * y;
            stereo[1] += x * x;
            stereo[2] += y * y
        }
        let denominator = (stereo[1] * stereo[2]).sqrt();
        let total = sum.iter().sum::<f64>();
        v["stereo_correlation"] =
            json!((denominator > 0.).then(|| (stereo[0] / denominator).clamp(-1., 1.)));
        v["band_fraction"] = json!((total > 0.).then(|| sum.map(|x| x / total)));
        v["band_edges_hz"] = json!(super::rhythm::EDGES);
        v["scope"] = json!({"start_seconds":range.start,"end_seconds":range.end,"track_ids":q.track_ids,"master_gain_db":opts.master_gain_db,"limiter_enabled":opts.limiter.is_some()});
        Ok(v)
    }
}
pub(super) fn check(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Relaxed) {
        Err("Analysis cancelled".into())
    } else {
        Ok(())
    }
}
#[derive(Default)]
pub(crate) struct Job {
    pub state: Value,
    pub show: bool,
    pending: Option<(Arc<AtomicBool>, mpsc::Receiver<Result<Value>>)>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}
impl Job {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn cancel(&mut self) {
        self.show = false;
        if let Some((stop, _)) = self.pending.take() {
            stop.store(true, Ordering::Relaxed);
            self.state["status"] = json!("cancelled");
        }
    }
    pub fn start(
        &mut self,
        kind: &str,
        run: impl FnOnce(&AtomicBool) -> Result<Value> + Send + 'static,
    ) -> Result<Value> {
        if self.busy() {
            return Err("Analysis is running. Wait or cancel first.".into());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("audio-report".into())
            .spawn(move || {
                let _ = tx.send(run(&flag));
            })
            .map_err(|e| e.to_string())?;
        self.pending = Some((stop, rx));
        self.state = json!({"status":"running","kind":kind});
        self.show = false;
        Ok(self.state.clone())
    }
    pub fn poll(&mut self) -> bool {
        let Some((_, rx)) = &self.pending else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return false,
            _ => Err("Analysis worker stopped".into()),
        };
        self.pending = None;
        match result {
            Ok(v) => {
                self.state["status"] = json!("complete");
                self.state["report"] = v
            }
            Err(e) => {
                self.state["status"] = json!("failed");
                self.state["error"] = json!(e)
            }
        }
        true
    }
}
pub fn display(state: &Value) -> (&'static str, String) {
    if state["status"] == "running" {
        return (
            "Analyzing audio…",
            "Playback and editing can continue.".into(),
        );
    }
    if let Some(e) = state["error"].as_str() {
        return ("Analysis", e.into());
    }
    let r = &state["report"];
    if let Some(a) = r["accent"].as_array() {
        let chars = ['·', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
        let bars = a
            .chunks(16)
            .enumerate()
            .map(|(i, line)| {
                format!(
                    "{:03}   {}",
                    i * 16 + 1,
                    line.chunks(4)
                        .map(|part| part
                            .iter()
                            .map(|x| chars[(x.as_f64().unwrap_or_default() * 8.).ceil() as usize])
                            .collect::<String>())
                        .collect::<Vec<_>>()
                        .join("  ")
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        return (
            "Rhythm Grid",
            format!(
                "{} BPM   ·   1/{}   ·   {:.0}% active\n{} of {} steps   ·   quiet to loud\n\n{}",
                r["bpm"],
                r["subdivision"],
                100. * r["density"].as_f64().unwrap_or_default(),
                a.len(),
                r["total_steps"],
                bars
            ),
        );
    }
    let val = |x: &Value| x.as_f64().map_or("—".to_string(), |n| format!("{n:.2}"));
    let mut text = format!(
        "{}–{} s   ·   Master limiter on\n{} LUFS integrated   ·   {} LU range\n{} LUFS momentary max   ·   {} short-term max\n{} dBTP   ·   {} dBFS sample peak\n{} clipped samples   ·   {} silent ranges\nStereo correlation   {}",
        val(&r["scope"]["start_seconds"]),
        val(&r["scope"]["end_seconds"]),
        val(&r["integrated_lufs"]),
        val(&r["loudness_range_lu"]),
        val(&r["max_momentary_lufs"]),
        val(&r["max_short_term_lufs"]),
        val(&r["true_peak_dbtp"]),
        val(&r["sample_peak_dbfs"]),
        r["clipped_samples"],
        r["silent_ranges"].as_array().map_or(0, Vec::len),
        val(&r["stereo_correlation"])
    );
    if let Some(b) = r["band_fraction"].as_array() {
        text.push_str("\n\n");
        for (label, v) in ["Sub", "Bass", "Low mid", "Mid", "High"].iter().zip(b) {
            text.push_str(&format!(
                "{label} {:.1}%   ",
                v.as_f64().unwrap_or_default() * 100.
            ))
        }
    }
    if let Some(sections) = r["sections"].as_array() {
        for s in sections.iter().take(16) {
            text.push_str(&format!(
                "\n{}    {} LUFS     {} dBTP",
                s["name"].as_str().unwrap_or_default(),
                val(&s["integrated_lufs"]),
                val(&s["true_peak_dbtp"])
            ))
        }
    }
    ("Mix Analysis", text)
}
