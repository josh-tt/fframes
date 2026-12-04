//! On-demand jobs are keyed by source revision and parameters; the v4 cache stays independent.
use super::super::{
    document::Result, file_analysis::Descriptors, file_metadata::FileStamp, flucoma_clients,
    library::Source, matching::index,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
};
pub const SR: f64 = 44100.;
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Detector {
    #[default]
    Onset,
    Amplitude,
    Novelty,
    Transient,
    Gate,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct SliceSet {
    pub detector: Detector,
    pub sensitivity: i32,
}
impl SliceSet {
    pub fn validate(self) -> Result<()> {
        if !(-2..=2).contains(&self.sensitivity)
            || self.detector == Detector::Onset && self.sensitivity != 0
        {
            return Err("Sensitivity must be −2 through 2; default onsets use 0".into());
        }
        Ok(())
    }
    pub fn database(self, p: &Path) -> PathBuf {
        if self.detector == Detector::Onset {
            p.join("audio-file-analysis.sqlite")
        } else {
            p.join(format!(
                "slice-set-v2-{:?}-{}.sqlite",
                self.detector, self.sensitivity
            ))
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Request {
    pub set: SliceSet,
    pub channel: Option<String>,
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub page: usize,
    pub component: usize,
    pub waveform_only: bool,
}
struct Task {
    source: Source,
    path: PathBuf,
    prefs: PathBuf,
    stamp: FileStamp,
    req: Request,
    stop: Arc<AtomicBool>,
    progress: Arc<AtomicUsize>,
    reply: mpsc::Sender<Result<Value>>,
}
#[derive(Debug, Default)]
pub(crate) struct Jobs {
    tx: Option<mpsc::SyncSender<Task>>,
    current: Option<(
        Arc<AtomicBool>,
        Arc<AtomicUsize>,
        mpsc::Receiver<Result<Value>>,
    )>,
    pub state: Value,
}
impl Jobs {
    pub fn stop(&mut self) {
        if let Some((stop, _, _)) = self.current.take() {
            stop.store(true, Ordering::Relaxed);
            self.state = json!({"status":"cancelled"})
        }
    }
    pub fn busy(&self) -> bool {
        self.current.is_some()
    }
    pub fn poll(&mut self) -> bool {
        let Some((_, progress, rx)) = &self.current else {
            return false;
        };
        match rx.try_recv() {
            Ok(r) => {
                self.state = match r {
                    Ok(v) => v,
                    Err(e) => json!({"status":"failed","error":e}),
                };
                self.current = None;
                true
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.current = None;
                self.state = json!({"status":"failed","error":"Worker disconnected"});
                true
            }
            Err(_) => {
                let n = progress.load(Ordering::Relaxed);
                if self.state["progress"] != n {
                    self.state["progress"] = json!(n);
                    true
                } else {
                    false
                }
            }
        }
    }
    pub fn submit(
        &mut self,
        source: Source,
        path: PathBuf,
        prefs: PathBuf,
        stamp: FileStamp,
        req: Request,
    ) -> Result<()> {
        req.set.validate()?;
        self.stop();
        if self.tx.is_none() {
            let (tx, rx) = mpsc::sync_channel::<Task>(2);
            std::thread::Builder::new()
                .name("library-inspection".into())
                .spawn(move || {
                    for t in rx {
                        let r = run(&t);
                        let _ = t.reply.send(r);
                    }
                })
                .map_err(err)?;
            self.tx = Some(tx)
        }
        let (stop, progress) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicUsize::new(0)),
        );
        let (tx, rx) = mpsc::channel();
        self.tx
            .as_ref()
            .unwrap()
            .try_send(Task {
                source,
                path,
                prefs,
                stamp,
                req: req.clone(),
                stop: stop.clone(),
                progress: progress.clone(),
                reply: tx,
            })
            .map_err(|_| "Inspection queue busy")?;
        self.current = Some((stop, progress, rx));
        self.state = json!({"status":"running","request":req});
        Ok(())
    }
}
impl Drop for Jobs {
    fn drop(&mut self) {
        self.stop()
    }
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn check(t: &Task) -> Result<()> {
    if t.stop.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}
fn run(t: &Task) -> Result<Value> {
    check(t)?;
    let req = &t.req;
    let db = Connection::open(t.prefs.join("library-detail-v2.sqlite")).map_err(err)?;
    db.execute_batch("PRAGMA journal_mode=WAL;CREATE TABLE IF NOT EXISTS details(library TEXT,path TEXT,stamp TEXT,request TEXT,value TEXT,PRIMARY KEY(library,path,request))").map_err(err)?;
    let sig = serde_json::to_string(&t.stamp).map_err(err)?;
    // A component changes only the plotted column. Persist each complete page once.
    let key = serde_json::to_string(&Request {
        component: 0,
        ..req.clone()
    })
    .map_err(err)?;
    let old: Option<String> = db
        .query_row(
            "SELECT value FROM details WHERE library=? AND path=? AND stamp=? AND request=?",
            params![t.source.library, t.source.path, sig, key],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?;
    if t.path.exists() && FileStamp::read(&t.path) != Some(t.stamp) {
        return Err("Source changed; refresh the library".into());
    }
    if let Some(x) = old {
        let mut v: Value = serde_json::from_str(&x).map_err(err)?;
        if req.component >= v["components"].as_u64().unwrap_or(1) as usize {
            return Err("Component outside channel".into());
        }
        v["request"] = json!(req);
        v["cached"] = json!(true);
        return Ok(v);
    }
    if FileStamp::read(&t.path) != Some(t.stamp) {
        return Err("Source changed or offline; refresh the library".into());
    }
    let data = fframes::media::PreloadedAudioData::decode_raw_file_stereo(Some(44100), &t.path)
        .map_err(|e| format!("{e:?}"))?;
    let mut pcm = data.samples.into_owned();
    if let Some(right) = data.right {
        for (l, r) in pcm.iter_mut().zip(right.iter()) {
            *l = (*l + *r) * 0.5
        }
    }
    if pcm.is_empty() {
        return Err("Empty source".into());
    }
    check(t)?;
    let at = |x: Option<f64>, default: usize| -> Result<usize> {
        match x {
            None => Ok(default),
            Some(v) if v.is_finite() && v >= 0. && (v * SR).round() <= pcm.len() as f64 => {
                Ok((v * SR).round() as usize)
            }
            _ => Err("Range outside source".into()),
        }
    };
    let a = at(req.start, 0)?;
    let b = at(req.end, pcm.len())?;
    if a >= b {
        return Err("Range must have an exclusive end after its start".into());
    }
    let mut v = if let Some(ch) = &req.channel {
        curve(t, ch, &pcm[a..b], a)?
    } else if req.set.detector != Detector::Onset {
        if a != 0 || b != pcm.len() {
            return Err("Detect hits over a whole file".into());
        }
        let ranges = segments(t, &pcm)?;
        let mut dsp = Descriptors::new(SR)?;
        let mut slices = Vec::new();
        for (i, (a, b)) in ranges.into_iter().enumerate() {
            check(t)?;
            t.progress.store(i, Ordering::Relaxed);
            slices.push(json!({"index":i,"start_seconds":a as f64/SR,"end_seconds":b as f64/SR,"families":dsp.summarize(&pcm[a..b])?}))
        }
        let data = json!({"families":dsp.summarize(&pcm)?,"slices":slices});
        check(t)?;
        if FileStamp::read(&t.path) != Some(t.stamp) {
            return Err("Source changed during analysis".into());
        }
        let setdb = Connection::open(req.set.database(&t.prefs)).map_err(err)?;
        setdb.execute_batch("PRAGMA journal_mode=WAL;CREATE TABLE IF NOT EXISTS records(library TEXT,path TEXT,stamp TEXT,version INTEGER,data TEXT,PRIMARY KEY(library,path));").map_err(err)?;
        index::init(&setdb).map_err(err)?;
        let tx = setdb.unchecked_transaction().map_err(err)?;
        tx.execute(
            "INSERT OR REPLACE INTO records VALUES(?,?,?,4,?)",
            params![
                t.source.library,
                t.source.path,
                sig,
                json!({"analysis":data}).to_string()
            ],
        )
        .map_err(err)?;
        index::store_rows(&tx, &t.source.library, &t.source.path, &sig, 4, &data).map_err(err)?;
        tx.commit().map_err(err)?;
        json!({"bounds":data["slices"].as_array().unwrap().iter().map(|s|json!([s["start_seconds"],s["end_seconds"]])).collect::<Vec<_>>()})
    } else {
        let bins = pcm[a..b]
            .chunks((b - a).div_ceil(256))
            .map(|c| c.iter().fold(0f32, |v, &x| v.max(x.abs())))
            .collect::<Vec<_>>();
        if req.waveform_only {
            json!({"waveform":bins})
        } else {
            json!({"waveform":bins,"families":Descriptors::new(SR)?.summarize(&pcm[a..b])?})
        }
    };
    check(t)?;
    if FileStamp::read(&t.path) != Some(t.stamp) {
        return Err("Source changed during analysis".into());
    }
    v["source"] = json!(t.source.spec());
    v["request"] = json!(req);
    v["status"] = json!("ready");
    v["cached"] = json!(false);
    v["range"] = json!([a as f64 / SR, b as f64 / SR]);
    db.execute(
        "INSERT OR REPLACE INTO details VALUES(?,?,?,?,?)",
        params![t.source.library, t.source.path, sig, key, v.to_string()],
    )
    .map_err(err)?;
    Ok(v)
}
fn segments(t: &Task, pcm: &[f32]) -> Result<Vec<(usize, usize)>> {
    use flucoma_rs::segmentation::AmpSlice;
    let s = t.req.set.sensitivity as f64;
    let mut starts = vec![];
    match t.req.set.detector {
        Detector::Onset => return Err("Use cached default hits".into()),
        Detector::Gate => {
            let gate = flucoma_clients::gate(pcm, -30. - s * 6.)?;
            let mut a = None;
            let mut out = vec![];
            for (i, &v) in gate.iter().enumerate() {
                if v > 0.5 {
                    a.get_or_insert(i);
                } else if let Some(lo) = a.take() {
                    out.push((lo, i))
                }
            }
            if let Some(lo) = a {
                out.push((lo, pcm.len()))
            }
            return Ok(out);
        }
        Detector::Amplitude => {
            let mut d = AmpSlice::new(-70., 85. / SR)?;
            for (i, &v) in pcm.iter().enumerate() {
                if i % 8192 == 0 {
                    check(t)?
                }
                if d.process_sample(
                    v as f64,
                    10. - s * 2.,
                    5. - s,
                    -70.,
                    10,
                    1000,
                    10,
                    1000,
                    85. / SR,
                    128,
                ) > 0.
                {
                    starts.push(i)
                }
            }
        }
        Detector::Novelty | Detector::Transient => {
            let v = flucoma_clients::spikes(
                pcm,
                2f64.powf(-s),
                t.req.set.detector == Detector::Novelty,
            )?;
            starts.extend(
                v.iter()
                    .enumerate()
                    .filter_map(|(i, &x)| (x > 0.).then_some(i)),
            );
        }
    }
    Ok(starts
        .iter()
        .enumerate()
        .map(|(i, &a)| (a, starts.get(i + 1).copied().unwrap_or(pcm.len())))
        .collect())
}
fn frame(x: &[f32], i: usize) -> [f64; 1024] {
    std::array::from_fn(|j| x.get(i + j).copied().unwrap_or(0.) as f64)
}
pub const CHANNELS: &[&str] = &[
    "envelope",
    "loudness",
    "pitch",
    "confidence",
    "centroid",
    "spread",
    "skewness",
    "kurtosis",
    "rolloff",
    "flatness",
    "crest",
    "mfcc",
    "chroma",
    "mel",
    "onset",
    "novelty",
    "sines",
    "hps",
    "cepstrum",
    "amplitude_change",
];
const PAGE: usize = 256;
fn curve(t: &Task, ch: &str, pcm: &[f32], start: usize) -> Result<Value> {
    use flucoma_rs::{
        analyzation::{
            CepstrumF0, Hps, Loudness, MelBands, Novelty, Onset, OnsetFunction, Sine, SortBy,
            YinFft,
        },
        fourier::{Stft, WindowType},
    };
    if !CHANNELS.contains(&ch) {
        return Err("Unknown curve channel".into());
    }
    let components = match ch {
        "mel" => 40,
        "mfcc" => 13,
        "chroma" => 12,
        "sines" => 16,
        _ => 1,
    };
    if t.req.component >= components {
        return Err("Component outside channel".into());
    }
    let cli = matches!(
        ch,
        "centroid"
            | "spread"
            | "skewness"
            | "kurtosis"
            | "rolloff"
            | "flatness"
            | "crest"
            | "mfcc"
            | "chroma"
    );
    let count = if cli {
        pcm.len() / 256 + 1
    } else {
        pcm.len().div_ceil(256)
    };
    let lo = t
        .req
        .page
        .checked_mul(PAGE)
        .filter(|i| *i < count)
        .ok_or("Page outside range")?;
    let hi = (lo + PAGE).min(count);
    let pre = lo.saturating_sub(4);
    let clients = if cli {
        Some(
            flucoma_clients::Clients::new(SR)?
                .frames(&pcm[pre * 256..pcm.len().min((hi + 4) * 256)])?,
        )
    } else {
        None
    };
    let mut fft = Stft::new(1024, 1024, 256, WindowType::Hann)?;
    let mut amplitude = flucoma_rs::analyzation::AmpFeature::new(-70., 85. / SR)?;
    let mut loud = Loudness::new(1024, SR)?;
    let mut yin = YinFft::new(513)?;
    let mut mel = MelBands::new(40, 513, 20., SR / 2., SR, 1024)?;
    let mut onset = Onset::new(1024, 1024, 5)?;
    let mut novelty = Novelty::new(3, 513, 1)?;
    let mut sine = Sine::new(1024, 1024)?;
    let mut hps = Hps::new(513)?;
    let mut cep = CepstrumF0::new(513)?;
    let mut out = vec![];
    let begin = if matches!(ch, "onset" | "novelty" | "loudness" | "amplitude_change") {
        0
    } else {
        lo
    };
    for j in begin..hi {
        check(t)?;
        let i = j * 256;
        let f = frame(pcm, i);
        let val = if let Some(v) = &clients {
            let row = &v[j - pre];
            match ch {
                "mfcc" => json!(row[..13]),
                "chroma" => json!(row[13..25]),
                _ => json!(
                    row[25
                        + [
                            "centroid", "spread", "skewness", "kurtosis", "rolloff", "flatness",
                            "crest"
                        ]
                        .iter()
                        .position(|&c| c == ch)
                        .unwrap()]
                ),
            }
        } else {
            match ch {
                "amplitude_change" => {
                    let mut first = 0.;
                    for (j, &x) in pcm[i..(i + 256).min(pcm.len())].iter().enumerate() {
                        let v =
                            amplitude.process_sample(x as f64, -70., 10, 1000, 10, 1000, 85. / SR);
                        if j == 0 {
                            first = v
                        }
                    }
                    json!(first)
                }
                "envelope" => json!(f.iter().fold(0f64, |a, &v| a.max(v.abs()))),
                "loudness" => json!(loud.process_frame(&f, true, false).loudness_db),
                "onset" => json!(onset.process_frame(&f, OnsetFunction::PowerSpectrum, 5, 0)),
                _ => {
                    let sp = fft.process_frame(&f);
                    let mut m = sp.magnitudes();
                    match ch {
                        "pitch" | "confidence" => {
                            let p = yin.process_frame(&m, 50., 2000., SR);
                            if ch == "confidence" {
                                json!(p.confidence)
                            } else {
                                json!((p.confidence >= 0.85).then_some(p.pitch_hz))
                            }
                        }
                        "mel" => {
                            for v in &mut m {
                                *v *= *v
                            }
                            json!(mel.process_frame(&m, false, false, false))
                        }
                        "novelty" => json!(novelty.process_frame(&m)),
                        "hps" => json!(hps.process_frame(&m, 5, 50., 2000., SR).pitch_hz),
                        "cepstrum" => json!(cep.process_frame(&m, 50., 2000., SR).pitch_hz),
                        "sines" => {
                            let (mut hz, mut db) = ([0.; 16], [0.; 16]);
                            let n = sine
                                .process_frame(
                                    &sp.bins,
                                    &mut hz,
                                    &mut db,
                                    SR,
                                    -60.,
                                    SortBy::Magnitude,
                                )
                                .min(16);
                            json!({"hz":hz[..n],"magnitudes":db[..n]})
                        }
                        _ => unreachable!(),
                    }
                }
            }
        };
        if j >= lo {
            out.push(val)
        }
    }
    let unit = match ch {
        "envelope" => "linear peak",
        "loudness" | "flatness" | "crest" | "amplitude_change" => "dB",
        "pitch" | "centroid" | "spread" | "rolloff" | "hps" | "cepstrum" => "Hz",
        "mel" => "linear power",
        "sines" => "Hz and dB",
        _ => "dimensionless",
    };
    let width = out
        .iter()
        .find_map(|v| v.as_array().map(Vec::len))
        .unwrap_or(1);
    let page_statistics = (0..width)
        .map(|i| {
            flucoma_clients::stats(
                out.iter()
                    .filter_map(|v| {
                        if v.is_array() {
                            v.get(i)?.as_f64()
                        } else {
                            v.as_f64()
                        }
                    })
                    .collect(),
            )
        })
        .collect::<Vec<_>>();
    Ok(
        json!({"page_statistics":page_statistics,"statistics_fields":["mean","standard_deviation","skewness","kurtosis","minimum","median","maximum"],"channel":ch,"components":components,"unit":unit,"first_frame_seconds":(start+lo*256) as f64/SR,"hop_seconds":256./SR,"window_samples":1024,"analysis_rate":SR,"page":t.req.page,"pages":count.div_ceil(PAGE),"values":out}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(dir: &Path, name: &str) -> Task {
        let path = dir.join(name);
        let n = 80000u32;
        let mut b = b"RIFF".to_vec();
        b.extend((36 + n * 2).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(44100u32.to_le_bytes());
        b.extend(88200u32.to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend((2 * n).to_le_bytes());
        for i in 0..n {
            let v = if i % 22050 < 11025 {
                ((i as f64 * 440. * std::f64::consts::TAU / SR).sin() * 10000.) as i16
            } else {
                0
            };
            b.extend(v.to_le_bytes())
        }
        std::fs::write(&path, b).unwrap();
        Task {
            source: Source {
                library: "fixture".into(),
                path: name.into(),
            },
            stamp: FileStamp::read(&path).unwrap(),
            path,
            prefs: dir.into(),
            req: Request::default(),
            stop: Arc::new(AtomicBool::new(false)),
            progress: Arc::new(AtomicUsize::new(0)),
            reply: mpsc::channel().0,
        }
    }
    #[test]
    fn curves_page_cache_and_source_revision() {
        let t = tempfile::tempdir().unwrap();
        let mut j = fixture(t.path(), "source.wav");
        j.req.channel = Some("mfcc".into());
        let first = run(&j).unwrap();
        assert_eq!(first["values"].as_array().unwrap().len(), 256);
        assert_eq!(first["page_statistics"].as_array().unwrap().len(), 13);
        j.req.page = 1;
        let second = run(&j).unwrap();
        assert_eq!(second["first_frame_seconds"], 256. * 256. / SR);
        assert_eq!(second["values"].as_array().unwrap().len(), 57);
        assert_eq!(run(&j).unwrap()["cached"], true);
        std::fs::write(&j.path, b"changed").unwrap();
        assert!(run(&j).is_err());
        std::fs::remove_file(&j.path).unwrap();
        assert_eq!(run(&j).unwrap()["cached"], true);
        j.stop.store(true, Ordering::Relaxed);
        assert!(run(&j).is_err());
    }
    #[test]
    fn named_sets_backfill_and_leave_default_index_untouched() {
        let d = tempfile::tempdir().unwrap();
        for file in ["first.wav", "second.wav"] {
            let mut t = fixture(d.path(), file);
            t.req.set.detector = Detector::Gate;
            let v = run(&t).unwrap();
            assert!(!v["bounds"].as_array().unwrap().is_empty());
            assert_eq!(run(&t).unwrap()["cached"], true);
        }
        let set = SliceSet {
            detector: Detector::Gate,
            sensitivity: 0,
        };
        let conn = Connection::open(set.database(d.path())).unwrap();
        assert_eq!(
            conn.query_row("select count(*) from match_files", [], |r| r
                .get::<_, usize>(0))
                .unwrap(),
            2
        );
        assert!(!SliceSet::default().database(d.path()).exists());
        assert_ne!(
            set.database(d.path()),
            SliceSet {
                sensitivity: 1,
                ..set
            }
            .database(d.path())
        );
    }
    #[test]
    fn exclusive_ranges_and_invalid_requests() {
        let d = tempfile::tempdir().unwrap();
        let mut t = fixture(d.path(), "hit.wav");
        t.req.start = Some(0.1f64);
        t.req.end = Some(0.2f64);
        let v = run(&t).unwrap();
        assert!(
            (v["families"]["timing"]["duration_seconds"]
                .as_f64()
                .unwrap()
                - 0.1)
                .abs()
                < 1e-10
        );
        t.req.end = t.req.start;
        assert!(run(&t).is_err());
        t.req.end = Some(0.2);
        t.req.channel = Some("sines".into());
        t.req.component = 16;
        assert!(run(&t).is_err());
        assert!(
            SliceSet {
                detector: Detector::Transient,
                sensitivity: 3
            }
            .validate()
            .is_err()
        );
    }
}
