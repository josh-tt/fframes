//! Explicit non-destructive audio jobs. Processing never writes into a project.
pub(crate) mod plugins;
use super::{
    Workspace,
    document::{Result, id},
    library::Source,
};
use fframes::media::PreloadedAudioData;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
};
const SR: u32 = 48000;
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub library: Option<String>,
    pub asset: Option<String>,
    pub region: Option<String>,
    pub slice: Option<usize>,
    pub start: Option<f64>,
    pub end: Option<f64>,
}
#[derive(Debug, Copy, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
#[repr(i32)]
pub enum Method {
    Hpss,
    Sines,
    Transients,
    Nmf,
    NmfCross,
    AudioTransport,
    NmfFilter,
    NmfMorph,
}
fn rank() -> usize {
    3
}
fn iters() -> usize {
    30
}
fn interp() -> f64 {
    0.5
}
fn threshold() -> f32 {
    0.12
}
fn gap() -> f64 {
    0.035
}
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub method: Method,
    pub input: Input,
    pub other: Option<Input>,
    #[serde(default = "rank")]
    pub components: usize,
    #[serde(default = "iters")]
    pub iterations: usize,
    #[serde(default)]
    pub seed: u16,
    #[serde(default = "interp")]
    pub interpolation: f64,
    pub gains_db: Option<Vec<f32>>,
    #[serde(default = "threshold")]
    pub event_threshold: f32,
    #[serde(default = "gap")]
    pub min_gap_seconds: f64,
}
#[derive(Debug)]
struct Resolved {
    path: PathBuf,
    start: f64,
    end: Option<f64>,
    stamp: super::FileStamp,
}
impl Workspace {
    pub(crate) fn editor_source_label(&self, i: &Input) -> Result<String> {
        let source = self.audio_input(i)?;
        let name = source
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        Ok(if let Some(s) = &i.library {
            let s = Source::parse(s)?;
            format!(
                "Libraries › {} › {}",
                self.catalog.get(&s.library)?.name,
                s.path
            )
        } else {
            format!("Project Media › {name}")
        })
    }
    fn audio_input(&self, i: &Input) -> Result<Resolved> {
        let (mut start, mut end) = (0., None);
        let song = self.song()?;
        let path = match (&i.library, &i.asset, &i.region) {
            (Some(k), None, None) => {
                let s = Source::parse(k)?;
                let p = self.catalog.indexed_path(&s)?;
                if let Some(n) = i.slice {
                    let stamp = self
                        .catalog
                        .get(&s.library)?
                        .file_stamps
                        .as_ref()
                        .and_then(|m| m.get(&s.path))
                        .copied();
                    if stamp.is_none() || stamp != super::inspection_stamp(&p) {
                        return Err("Refresh this library before using its hit boundaries".into());
                    }
                    let a = self.library_sample_analysis(&s)?;
                    let v = &a["audio_file_analysis"]["slices"][n];
                    if a["audio_file_analysis_status"] != "ready" {
                        return Err("Hit analysis is not ready".into());
                    }
                    start = v["start_seconds"].as_f64().ok_or("Unknown hit")?;
                    end = Some(v["end_seconds"].as_f64().ok_or("Missing hit end")?)
                }
                p
            }
            (None, a, r) if a.is_some() != r.is_some() && i.slice.is_none() => {
                let key = if let Some(r) = r {
                    let r = song
                        .doc
                        .arrangement
                        .tracks
                        .iter()
                        .flat_map(|t| &t.regions)
                        .find(|x| x.id == *r)
                        .ok_or("Unknown region")?;
                    start = r.mix.offset as f64;
                    end = Some(start + r.duration * r.mix.rate as f64);
                    &r.sample
                } else {
                    a.as_ref().unwrap()
                };
                let a = song
                    .doc
                    .assets
                    .iter()
                    .find(|x| x.id == *key)
                    .ok_or("Unknown asset")?;
                let root = song.path.parent().unwrap();
                let path = root
                    .join(&a.path)
                    .canonicalize()
                    .map_err(|_| "Project sample is offline")?;
                if !path.starts_with(root) {
                    return Err("Invalid project sample path".into());
                }
                path
            }
            _ => return Err("Choose one library source, project asset or region".into()),
        };
        if i.start.is_some() || i.end.is_some() {
            if i.slice.is_some() || i.region.is_some() {
                return Err("Hit and region bounds are already defined".into());
            }
            start = i.start.unwrap_or(0.);
            end = i.end
        }
        if !start.is_finite()
            || start < 0.
            || end.is_some_and(|e| !e.is_finite() || e <= start || e - start > 60.)
        {
            return Err("Choose a positive interval up to 60 seconds".into());
        }
        let stamp = super::inspection_stamp(&path).ok_or("Source is offline")?;
        Ok(Resolved {
            path,
            start,
            end,
            stamp,
        })
    }
    pub(crate) fn start_processing(&mut self, q: Request) -> Result<Value> {
        if self.processing.busy() {
            return Err("An audio job is running".into());
        }
        let a = self.audio_input(&q.input)?;
        let b = q.other.as_ref().map(|i| self.audio_input(i)).transpose()?;
        q.validate(b.is_some())?;
        self.processing.start(q, a, b)
    }
}
impl Request {
    fn labels(&self) -> Vec<String> {
        match self.method {
            Method::Hpss => vec!["harmonic".into(), "percussive".into()],
            Method::Sines => vec!["sines".into(), "residual".into()],
            Method::Transients => vec!["attack".into(), "body".into()],
            Method::Nmf | Method::NmfFilter => (1..=self.components)
                .map(|i| format!("component-{i}"))
                .collect(),
            _ => vec!["hybrid".into()],
        }
    }
    fn validate(&self, b: bool) -> Result<()> {
        if !(2..=8).contains(&self.components)
            || !(1..=100).contains(&self.iterations)
            || !(0.0..=1.0).contains(&self.interpolation)
            || !(0.0..=1.0).contains(&self.event_threshold)
            || !(0.005..=1.).contains(&self.min_gap_seconds)
        {
            return Err("Invalid processing parameters".into());
        }
        if matches!(
            self.method,
            Method::AudioTransport | Method::NmfCross | Method::NmfFilter | Method::NmfMorph
        ) && !b
        {
            return Err("Choose a second sound".into());
        }
        if b && matches!(self.method, Method::Sines | Method::Hpss) {
            return Err("This method takes one source".into());
        }
        if self.gains_db.as_ref().is_some_and(|v| {
            v.len() != self.labels().len() || v.iter().any(|g| !(-120.0..=24.).contains(g))
        }) {
            return Err("Provide one gain (-120 to +24 dB) per component".into());
        }
        Ok(())
    }
}
fn decode(r: &Resolved) -> Result<Vec<Vec<f32>>> {
    let start = (r.start * SR as f64).round() as usize;
    let end = r
        .end
        .map(|s| (s * SR as f64).round() as usize)
        .unwrap_or(start.saturating_add(60 * SR as usize + 1));
    let a = PreloadedAudioData::decode_stereo_interval(SR, &r.path, start..end)
        .map_err(|e| format!("Decode failed: {e:?}"))?;
    if super::inspection_stamp(&r.path) != Some(r.stamp) {
        return Err("Source changed during processing".into());
    }
    if a.samples.is_empty() || a.samples.len() > 60 * SR as usize {
        return Err("Choose a nonempty source or a range up to 60 seconds".into());
    }
    let mut c = vec![a.samples.into_owned()];
    if let Some(v) = a.right {
        c.push(v.into_owned())
    }
    Ok(c)
}
unsafe extern "C" {
    fn ff_audio_job(
        op: i32,
        x: *const f32,
        n: i32,
        y: *const f32,
        ny: i32,
        sr: i32,
        rank: i32,
        iterations: i32,
        seed: i32,
        mix: f64,
        out: *mut f32,
        acts: *mut f32,
        acap: i32,
        bases: *mut f32,
        bmode: i32,
        error: *mut i8,
    ) -> bool;
}
fn process(
    q: &Request,
    x: &[f32],
    y: Option<&[f32]>,
    bases: &mut [f32],
    fixed: bool,
) -> Result<(Vec<Vec<f32>>, Vec<Vec<f32>>)> {
    let n = x.len();
    let count = q.labels().len();
    let hops = n / 256 + 1;
    let mut out = vec![0.; n * count];
    let mut acts = vec![0.; hops * count];
    let mut error = [0i8; 256];
    let y = y.unwrap_or_default();
    if !unsafe {
        ff_audio_job(
            q.method as i32,
            x.as_ptr(),
            n as i32,
            if y.is_empty() {
                std::ptr::null()
            } else {
                y.as_ptr()
            },
            y.len() as i32,
            SR as i32,
            q.components as i32,
            q.iterations as i32,
            q.seed as i32,
            q.interpolation,
            out.as_mut_ptr(),
            acts.as_mut_ptr(),
            hops as i32,
            bases.as_mut_ptr(),
            if fixed { 2 } else { 0 },
            error.as_mut_ptr(),
        )
    } {
        return Err(unsafe { std::ffi::CStr::from_ptr(error.as_ptr()) }
            .to_string_lossy()
            .into_owned());
    }
    if out.iter().chain(&acts).any(|x| !x.is_finite()) {
        return Err("Nonfinite processing result".into());
    }
    Ok((
        out.chunks(n).map(<[_]>::to_vec).collect(),
        acts.chunks(hops).map(<[_]>::to_vec).collect(),
    ))
}
#[derive(Debug, Serialize)]
pub(crate) struct Event {
    pub time: f64,
    pub strength: f32,
}
fn events(v: &[f32], q: &Request) -> Vec<Event> {
    let max = v.iter().copied().fold(0., f32::max);
    let mut out = Vec::<Event>::new();
    if max <= 1e-8 {
        return out;
    }
    for (i, &x) in v.iter().enumerate() {
        if x <= 0.
            || x < max * q.event_threshold
            || i > 0 && v[i - 1] >= x
            || v.get(i + 1).is_some_and(|n| *n > x)
        {
            continue;
        }
        let e = Event {
            time: i as f64 * 256. / SR as f64,
            strength: x / max,
        };
        if let Some(last) = out.last_mut()
            && e.time - last.time < q.min_gap_seconds
        {
            if e.strength > last.strength {
                *last = e
            }
        } else {
            out.push(e)
        }
    }
    out
}
fn wav(path: &Path, channels: &[Vec<f32>]) -> Result<()> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    write_float_wav(
        file,
        &channels.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        SR,
    )
}

pub(super) fn write_float_wav(file: impl Write, channels: &[&[f32]], rate: u32) -> Result<()> {
    let c = channels.len() as u16;
    let n = channels[0].len();
    if channels.iter().any(|ch| ch.len() != n) {
        return Err("Unequal channel lengths".into());
    }
    let size = u32::try_from(n)
        .ok()
        .and_then(|n| n.checked_mul(c as u32 * 4))
        .filter(|n| *n <= u32::MAX - 36)
        .ok_or("Audio exceeds the WAV size limit")?;
    let mut w = BufWriter::new(file);
    let mut head = Vec::new();
    head.extend(b"RIFF");
    head.extend((size + 36).to_le_bytes());
    head.extend(b"WAVEfmt ");
    head.extend(16u32.to_le_bytes());
    head.extend(3u16.to_le_bytes());
    head.extend(c.to_le_bytes());
    head.extend(rate.to_le_bytes());
    head.extend((rate * c as u32 * 4).to_le_bytes());
    head.extend((c * 4).to_le_bytes());
    head.extend(32u16.to_le_bytes());
    head.extend(b"data");
    head.extend(size.to_le_bytes());
    w.write_all(&head).map_err(|e| e.to_string())?;
    for i in 0..n {
        for ch in channels {
            w.write_all(&ch[i].to_le_bytes())
                .map_err(|e| e.to_string())?
        }
    }
    w.flush().map_err(|e| e.to_string())
}
#[derive(Debug)]
pub struct Product {
    pub dir: tempfile::TempDir,
    pub names: Vec<String>,
    pub events: Vec<Vec<Event>>,
    pub meta: Value,
}
impl Product {
    pub fn path(&self, i: usize) -> Result<PathBuf> {
        Ok(self.dir.path().join(format!(
            "{}.wav",
            self.names.get(i).ok_or("Unknown output")?
        )))
    }
}
fn execute(
    q: Request,
    a: Resolved,
    b: Option<Resolved>,
    cancel: &AtomicBool,
    progress: &AtomicUsize,
) -> Result<Product> {
    let check = || {
        if cancel.load(Ordering::Relaxed) {
            Err("Cancelled".to_string())
        } else {
            Ok(())
        }
    };
    check()?;
    let channels = decode(&a)?;
    let n = channels[0].len();
    let other = b.as_ref().map(decode).transpose()?;
    let mut bases = vec![0.; q.components * 513];
    let mut names = q.labels();
    let mut outs = vec![vec![]; names.len()];
    let mut env = vec![vec![0.; n / 256 + 1]; names.len()];
    if q.method == Method::NmfCross
        && other
            .as_ref()
            .is_some_and(|o| (o[0].len() / 256 + 1) * (n / 256 + 1) > 2_000_000)
    {
        return Err("Choose shorter cross-synthesis intervals (max 2 million frame pairs)".into());
    }
    if q.method == Method::AudioTransport && other.as_ref().is_some_and(|o| o[0].len() < n) {
        return Err(
            "AudioTransport needs a second sound at least as long as the target interval".into(),
        );
    }
    if matches!(q.method, Method::Nmf | Method::NmfFilter | Method::NmfMorph)
        && (n.max(other.as_ref().map_or(0, |v| v[0].len())) / 256 + 1) * 513 * q.components
            > 12_000_000
    {
        return Err(
            "Choose a shorter interval or fewer components (12 million spectral values per fit)"
                .into(),
        );
    }
    let filter_guide = if q.method == Method::NmfFilter {
        other.as_ref().filter(|o| o.len() == 2).map(|o| {
            o[0].iter()
                .zip(&o[1])
                .map(|(l, r)| (l + r) * 0.5)
                .collect::<Vec<_>>()
        })
    } else {
        None
    };
    let stereo_nmf = channels.len() == 2 && q.method == Method::Nmf;
    progress.store(10, Ordering::Relaxed);
    if stereo_nmf {
        let mid = channels[0]
            .iter()
            .zip(&channels[1])
            .map(|(a, b)| (a + b) * 0.5)
            .collect::<Vec<_>>();
        process(
            &q,
            &mid,
            other.as_ref().map(|o| o[0].as_slice()),
            &mut bases,
            false,
        )?;
    }
    for (i, x) in channels.iter().enumerate() {
        check()?;
        let y = filter_guide
            .as_deref()
            .or_else(|| other.as_ref().map(|o| o[i.min(o.len() - 1)].as_slice()));
        let y = if q.method == Method::AudioTransport {
            y.map(|s| &s[..n])
        } else {
            y
        };
        let (o, e) = process(&q, x, y, &mut bases, stereo_nmf)?;
        for (j, v) in o.into_iter().enumerate() {
            outs[j].push(v);
            for (a, b) in env[j].iter_mut().zip(&e[j]) {
                *a += *b / channels.len() as f32
            }
        }
        progress.store(15 + 60 * (i + 1) / channels.len(), Ordering::Relaxed)
    }
    if let Some(g) = &q.gains_db {
        let mut v = vec![vec![0.; n]; channels.len()];
        for (o, &db) in outs.iter().zip(g) {
            let gain = 10f32.powf(db / 20.);
            for (dst, src) in v.iter_mut().zip(o) {
                for (d, s) in dst.iter_mut().zip(src) {
                    *d += s * gain
                }
            }
        }
        outs.push(v);
        names.push("remix".into())
    }
    if q.method == Method::Transients
        && let Some(other) = &other
    {
        let mut v = outs[1].clone();
        for (i, ch) in v.iter_mut().enumerate() {
            for (dst, s) in ch.iter_mut().zip(&other[i.min(other.len() - 1)]) {
                *dst += *s
            }
        }
        outs.push(v);
        names.push("body-with-new-attack".into())
    }
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    for (name, v) in names.iter().zip(&outs) {
        check()?;
        wav(&dir.path().join(format!("{name}.wav")), v)?
    }
    check()?;
    let ev = if q.method == Method::Nmf {
        env.iter().map(|v| events(v, &q)).collect()
    } else {
        vec![]
    };
    let meta = json!({"request":q,"source_stamp":a.stamp,"other_stamp":b.as_ref().map(|r|r.stamp),"source_start":a.start,"source_end":a.start+n as f64/SR as f64,"other_start":b.as_ref().map(|r|r.start),"other_end":b.as_ref().zip(other.as_ref()).map(|(r,c)|r.start+c[0].len() as f64/SR as f64),"sample_rate":SR,"frames":n,"channels":channels.len(),"stereo_nmf_shared_bases":stereo_nmf,"backend":"FluCoMa core 0626d7a3438060965231f034eca07b981ec36fc4","outputs":names,"activation_hop_samples":256,"events":ev});
    Ok(Product {
        dir,
        names,
        events: ev,
        meta,
    })
}
#[derive(Debug, Default)]
pub struct Jobs {
    pub state: Value,
    pub product: Option<Product>,
    // Keep project-local handles alive across consecutive renders; dropping entries
    // also releases their temporary WAVs. Opening another project drops the cache.
    ready: std::collections::VecDeque<(Value, Product, bool)>,
    pub(crate) agent_access: bool,
    turn_previews: std::collections::BTreeMap<String, std::sync::Weak<()>>,
    rx: Option<mpsc::Receiver<Result<Product>>>,
    stop: Arc<AtomicBool>,
    progress: Arc<AtomicUsize>,
}
impl Jobs {
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }
    fn start(&mut self, q: Request, a: Resolved, b: Option<Resolved>) -> Result<Value> {
        self.worker(json!(q.method), json!(q.input), move |s, p| {
            execute(q, a, b, s, p)
        })
    }
    pub(crate) fn output(&self, key: &str) -> Result<&Product> {
        if self.state["id"] == key {
            self.product.as_ref()
        } else {
            self.ready
                .iter()
                .find(|(s, _, _)| s["id"] == key)
                .map(|(_, p, _)| p)
        }
        .ok_or("Preview is unavailable".into())
    }
    fn worker(
        &mut self,
        method: Value,
        input: Value,
        work: impl FnOnce(&AtomicBool, &AtomicUsize) -> Result<Product> + Send + 'static,
    ) -> Result<Value> {
        let (stop, prog) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicUsize::new(0)),
        );
        let (s, p) = (stop.clone(), prog.clone());
        let (tx, rx) = mpsc::channel();

        std::thread::Builder::new()
            .name("audio-processing".into())
            .spawn(move || {
                let _ = tx.send(work(&s, &p));
            })
            .map_err(|e| e.to_string())?;
        if let Some(old) = self.product.take() {
            self.ready.push_back((self.info(), old, self.agent_access));
            self.trim_previews();
        }
        self.agent_access = false;
        self.rx = Some(rx);
        self.stop = stop;
        self.progress = prog;
        self.state = json!({"id":id(),"method":method,"input":input,"status":"running"});
        Ok(self.info())
    }
    pub fn info(&self) -> Value {
        let mut v = self.state.clone();
        if !v.is_null() {
            if let Some((state, old, _)) = self.ready.back()
                && old.meta["recipe"].is_object()
                && v["method"] == "plugin"
            {
                v["previous_preview_id"] = state["id"].clone();
            }
            v["progress_percent"] = json!(self.progress.load(Ordering::Relaxed));
            if self.busy() && self.stop.load(Ordering::Relaxed) {
                v["status"] = json!("cancelling")
            }
        }
        v
    }
    pub(crate) fn preview_labels(&self) -> std::collections::BTreeMap<String, String> {
        self.ready
            .iter()
            .map(|(s, _, _)| s)
            .chain(std::iter::once(&self.state))
            .filter(|s| matches!(s["status"].as_str(), Some("ready" | "running")))
            .filter_map(|s| {
                Some((
                    s["id"].as_str()?.to_owned(),
                    s["result"]["plugin"]["name"]
                        .as_str()
                        .or(s["method"].as_str())?
                        .to_owned(),
                ))
            })
            .collect()
    }
    pub(crate) fn grant_for_turn(&mut self, lifetime: &Arc<()>) {
        self.agent_access = true;
        if let Some(id) = self.state["id"].as_str() {
            self.turn_previews
                .insert(id.to_owned(), Arc::downgrade(lifetime));
        }
    }
    fn trim_previews(&mut self) {
        if self.ready.len() <= 8 && self.turn_previews.is_empty() {
            return;
        }
        self.turn_previews
            .retain(|_, lease| lease.strong_count() != 0);
        let mut excess = self.ready.len().saturating_sub(8);
        self.ready.retain(|(state, _, _)| {
            if excess == 0 {
                return true;
            }
            excess -= 1;
            state["id"]
                .as_str()
                .is_some_and(|id| self.turn_previews.contains_key(id))
        });
    }
    pub(crate) fn granted(&self, key: &str) -> bool {
        (self.state["id"] == key && self.agent_access)
            || self
                .ready
                .iter()
                .any(|(s, _, grant)| s["id"] == key && *grant)
    }
    pub(crate) fn status(&self, key: &str) -> Result<Value> {
        if self.state["id"] == key {
            return Ok(self.info());
        }
        self.ready
            .iter()
            .find(|(s, _, _)| s["id"] == key)
            .map(|(s, _, _)| s.clone())
            .ok_or("Unknown or expired audio job in this project".into())
    }
    #[cfg(feature = "audio")]
    pub(crate) fn record_audition(&mut self, key: &str, output: Option<usize>) -> Result<Value> {
        if self.state["id"] == key {
            self.state["last_audition_output"] = json!(output);
            return Ok(self.info());
        }
        let (s, _, _) = self
            .ready
            .iter_mut()
            .find(|(s, _, _)| s["id"] == key)
            .ok_or("Unknown preview")?;
        s["last_audition_output"] = json!(output);
        Ok(s.clone())
    }
    pub fn verify(&self, key: &str) -> Result<()> {
        if self.state["id"] != key {
            return Err("Unknown audio job in this project".into());
        }
        Ok(())
    }
    pub fn poll(&mut self) -> bool {
        self.trim_previews();
        let Some(rx) = &self.rx else { return false };
        let r = match rx.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err("Audio worker stopped".into()),
        };
        self.rx = None;
        if self.stop.load(Ordering::Relaxed) {
            self.state["status"] = json!("cancelled")
        } else {
            match r {
                Ok(v) => {
                    self.state["status"] = json!("ready");
                    self.state["result"] = v.meta.clone();
                    self.product = Some(v);
                    self.progress.store(100, Ordering::Relaxed)
                }
                Err(e) => {
                    self.state["status"] = json!("failed");
                    self.state["error"] = json!(e)
                }
            }
        }
        true
    }
    pub fn cancel(&self, key: &str) -> Result<()> {
        self.verify(key)?;
        if !self.busy() {
            return Err("Job is no longer running".into());
        }
        self.stop.store(true, Ordering::Relaxed);
        Ok(())
    }
}
impl Drop for Jobs {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed)
    }
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Apply {
    Import {
        output: usize,
    },
    Place {
        output: usize,
        track: String,
        start: f64,
    },
    Replace {
        output: usize,
        region: String,
    },
    Groove {
        component: usize,
        track: String,
        asset: String,
        start: f64,
    },
}
impl Workspace {
    pub fn apply_audio(&mut self, key: &str, action: Apply) -> Result<Value> {
        let product = self.processing.output(key)?;
        let current = self.song()?;
        let mut doc = current.doc.clone();
        let (new_asset, result) =
            product.prepare_apply(key, action, &mut doc, |name| {
                match current.media.get(name)? {
                    fframes::AudioData::Preloaded(p) => Some(p.duration_in_seconds() as f64),
                    _ => None,
                }
            })?;
        let mut before = self.revision()?;
        if new_asset.is_some() {
            before.assets = Some(current.doc.assets.clone());
        }
        let song = self.current.as_mut().unwrap();
        if let Some((a, path)) = new_asset {
            let root = song.path.parent().unwrap();
            let samples = root.join("Samples");
            if samples.canonicalize().map_err(|e| e.to_string())? != samples {
                return Err("Invalid project Samples folder".into());
            }
            let data = super::document::decode(&path)?;
            let dest = root.join(&a.path);
            let staged = product.stage_patch(root, &a)?;
            super::document::copy_new(&path, &dest)?;
            let mut published = None;
            if let Some((tmp, p)) = staged {
                if let Err(e) = tmp.persist_noclobber(&p) {
                    let _ = std::fs::remove_file(&dest);
                    return Err(e.to_string());
                }
                published = Some(p);
            }

            if let Err(e) = song.save(doc) {
                if let Some(p) = published {
                    let _ = std::fs::remove_file(p);
                }
                let _ = std::fs::remove_file(dest);
                return Err(e);
            }
            song.media.insert(a.name, data);
            if let Some(cache) = &self.render_analysis {
                cache.schedule(dest);
            }
        } else {
            song.save(doc)?
        }
        self.undo.push(before);
        self.redo.clear();
        self.reload = true;
        Ok(result)
    }
}

impl Product {
    pub(crate) fn parse_apply(&self, mut v: Value) -> Result<Apply> {
        if matches!(v["action"].as_str(), Some("place" | "replace" | "import"))
            && v.get("output").is_none()
        {
            if self.names.len() != 1 {
                return Err(format!(
                    "Choose an output index (0 through {})",
                    self.names.len().saturating_sub(1)
                ));
            }
            v["output"] = json!(0);
        }
        serde_json::from_value(v).map_err(|e| e.to_string())
    }
    pub(super) fn prepare_apply(
        &self,
        key: &str,
        action: Apply,
        doc: &mut super::document::Document,
        asset_duration: impl Fn(&str) -> Option<f64>,
    ) -> Result<(Option<(super::document::Asset, PathBuf)>, Value)> {
        let product = self;
        let mut additions = vec![];
        let mut new_asset = None;
        let output = match &action {
            Apply::Groove { .. } => None,
            Apply::Import { output }
            | Apply::Replace { output, .. }
            | Apply::Place { output, .. } => Some(*output),
        };
        if let Some(i) = output {
            let path = product.path(i)?;
            let mut a = doc.asset(&format!(
                "{}.wav",
                product.meta["outputs"][i]
                    .as_str()
                    .unwrap_or(&product.names[i])
            ));
            let mut prov = product.meta.clone();
            prov.as_object_mut().unwrap().remove("events");
            prov["output"] = json!(i);
            prov["job_id"] = json!(key);
            if prov["recipe"].is_object() {
                prov["patch"] = json!(format!("PluginStates/{}.bin", a.id));
            }
            a.processing = Some(prov);
            doc.assets.push(a.clone());
            new_asset = Some((a, path))
        }
        let frames = product.meta["frames"]
            .as_u64()
            .ok_or("Missing result duration")?;
        let dur = frames as f64 / SR as f64;
        let asset = new_asset.as_ref().map(|p| p.0.id.clone());
        match action {
            Apply::Import { .. } => {}
            Apply::Replace { region, .. } => {
                let t = doc
                    .arrangement
                    .tracks
                    .iter_mut()
                    .find(|t| t.regions.iter().any(|r| r.id == region))
                    .ok_or("Unknown region")?;
                if t.state.locked {
                    return Err("Track is locked".into());
                }
                let r = t.regions.iter_mut().find(|r| r.id == region).unwrap();
                r.sample = asset.clone().unwrap();
                r.mix.offset = 0.;
                additions.push(r.id.clone());
            }
            Apply::Place {
                ref track, start, ..
            }
            | Apply::Groove {
                ref track, start, ..
            } => {
                let t = doc
                    .arrangement
                    .tracks
                    .iter_mut()
                    .find(|t| &t.id == &*track)
                    .ok_or("Unknown track")?;
                if t.state.locked || !start.is_finite() || start < 0. {
                    return Err("Track is locked or start is invalid".into());
                }
                let mut place = |key: &str, time: f64, length: f64, gain: f32| {
                    let rid = id();
                    t.regions.push(fframes::SampleRegion {
                        id: rid.clone(),
                        sample: key.into(),
                        start: time,
                        duration: length,
                        mix: fframes::TrackMix {
                            gain_db: gain,
                            ..Default::default()
                        },
                    });
                    doc.duration_seconds = doc.duration_seconds.max(time + length);
                    additions.push(rid);
                };
                if let Apply::Groove {
                    ref asset,
                    component,
                    ..
                } = action
                {
                    let hits = product
                        .events
                        .get(component)
                        .filter(|e| !e.is_empty())
                        .ok_or("No activation peaks for this component")?;
                    let a = doc
                        .assets
                        .iter()
                        .find(|a| &a.id == asset)
                        .ok_or("Unknown groove playback asset")?;
                    let length =
                        asset_duration(&a.name).ok_or("Groove playback sample is offline")?;
                    for h in hits {
                        place(
                            asset,
                            start + h.time,
                            length,
                            20. * h.strength.max(0.001).log10(),
                        )
                    }
                } else {
                    place(asset.as_ref().unwrap(), start, dur, 0.)
                }
            }
        }
        doc.validate()?;
        Ok((
            new_asset,
            json!({"asset":asset,"regions":additions,"job":key}),
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn active_turn_keeps_early_takes_until_its_draft_is_dropped() {
        let mut jobs = Jobs::default();
        let turn = Arc::new(());
        let mut ids = vec![];
        for _ in 0..12 {
            let state = jobs
                .worker(json!("plugin"), Value::Null, |_, _| {
                    Ok(Product {
                        dir: tempfile::tempdir().unwrap(),
                        names: vec!["render".into()],
                        events: vec![],
                        meta: json!({}),
                    })
                })
                .unwrap();
            jobs.grant_for_turn(&turn);
            while !jobs.poll() {
                std::thread::yield_now();
            }
            ids.push(state["id"].as_str().unwrap().to_owned());
        }
        for id in &ids {
            assert!(jobs.granted(id) && jobs.output(id).is_ok());
        }
        drop(turn);
        jobs.poll();
        for id in &ids[..3] {
            assert!(!jobs.granted(id) && jobs.output(id).is_err());
        }
        for id in &ids[3..] {
            assert!(jobs.granted(id) && jobs.output(id).is_ok());
        }
    }
    fn req(m: &str) -> Request {
        serde_json::from_value(json!({"method":m,"input":{"asset":"x"},"iterations":12})).unwrap()
    }
    #[test]
    fn separation_and_transformations_keep_extent_and_recover_audio() {
        let n = 24000;
        let x: Vec<_> = (0..n)
            .map(|i| {
                let t = i as f32 / SR as f32;
                0.2 * (t * 230. * std::f32::consts::TAU).sin()
                    + if i % 4000 < 24 { 0.5 } else { 0. }
            })
            .collect();
        for method in [
            "hpss",
            "sines",
            "transients",
            "nmf",
            "nmf_cross",
            "audio_transport",
            "nmf_filter",
            "nmf_morph",
        ] {
            let q = req(method);
            let mut basis = vec![0.; q.components * 513];
            let (o, e) = process(
                &q,
                &x,
                matches!(
                    method,
                    "nmf_cross" | "audio_transport" | "nmf_filter" | "nmf_morph"
                )
                .then_some(&x[..]),
                &mut basis,
                false,
            )
            .unwrap();
            assert!(
                o.iter()
                    .all(|ch| ch.len() == n && ch.iter().all(|x| x.is_finite()))
            );
            assert!(
                o.iter().flatten().any(|x| x.abs() > 0.005),
                "{method} silent"
            );
            if method == "nmf" {
                assert!(e.iter().any(|v| !events(v, &q).is_empty()));
            }
            if matches!(method, "hpss" | "sines" | "transients" | "nmf") {
                let error = x
                    .iter()
                    .enumerate()
                    .map(|(i, s)| (s - o.iter().map(|ch| ch[i]).sum::<f32>()).powi(2))
                    .sum::<f32>()
                    / x.iter().map(|v| v * v).sum::<f32>();
                assert!(error < 0.05, "{method} relative error {error}");
            }
        }
    }
    #[test]
    fn activation_events_keep_strength_and_reject_duplicate_peaks() {
        let q = req("nmf");
        let mut v = vec![0.; 40];
        v[2] = 0.9;
        v[4] = 1.;
        v[25] = 0.25;
        let ev = events(&v, &q);
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].time, 4. * 256. / 48000.);
        assert_eq!(ev[1].strength, 0.25);
    }
    #[test]
    fn stereo_job_is_temporary_and_arrangement_edits_reuse_the_same_audio() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let mut w = Workspace::new(base.join("prefs")).unwrap();
        w.open(super::super::document::new_project(&base.join("Song")).unwrap())
            .unwrap();
        let track = w.add_audio_tracks(1, Some("A".into())).unwrap().remove(0);
        let path = base.join("test.wav");
        let ch: Vec<_> = (0..24000).map(|i| (i as f32 * 0.06).sin() * 0.4).collect();
        wav(&path, &[ch.clone(), ch]).unwrap();
        let aid = w.import(&path, None).unwrap();
        let rid = w.place(&aid, &track, 1.).unwrap();
        let doc = w.song().unwrap().path.clone();
        let original = std::fs::read(&doc).unwrap();
        let q = || {
            serde_json::from_value::<Request>(json!({"method":"hpss","input":{"region":rid}}))
                .unwrap()
        };
        fn wait(w: &mut Workspace) {
            let start = std::time::Instant::now();
            while !w.processing.poll() {
                assert!(start.elapsed().as_secs() < 30);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        let key = w.start_processing(q()).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        w.processing.cancel(&key).unwrap();
        wait(&mut w);
        assert_eq!(w.processing.info()["status"], "cancelled");
        assert_eq!(std::fs::read(&doc).unwrap(), original);
        let key = w.start_processing(q()).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        wait(&mut w);
        let v = w.processing.info();
        assert_eq!(v["result"]["channels"], 2);
        assert_eq!(v["result"]["frames"], 24000);
        assert_eq!(std::fs::read(&doc).unwrap(), original);
        let apply = || Apply::Replace {
            output: 0,
            region: rid.clone(),
        };
        let mut rev = w.revision().unwrap();
        rev.arrangement
            .tracks
            .iter_mut()
            .find(|t| t.id == track)
            .unwrap()
            .state
            .locked = true;
        w.edit(rev).unwrap();
        let locked = std::fs::read(&doc).unwrap();
        assert!(w.apply_audio(&key, apply()).is_err());
        assert_eq!(std::fs::read(&doc).unwrap(), locked);
        w.replay(false).unwrap();
        let change = w.apply_audio(&key, apply()).unwrap();
        let new = change["asset"].as_str().unwrap();
        let sample = |w: &Workspace| {
            w.song()
                .unwrap()
                .doc
                .arrangement
                .tracks
                .iter()
                .flat_map(|t| &t.regions)
                .find(|r| r.id == rid)
                .unwrap()
                .sample
                .clone()
        };
        assert_eq!(sample(&w), new);
        w.replay(false).unwrap();
        assert_eq!(sample(&w), aid);
        w.replay(true).unwrap();
        assert_eq!(sample(&w), new);
        w.open(super::super::document::Loaded::open(&doc).unwrap())
            .unwrap();
        assert_eq!(sample(&w), new);
        assert!(w.processing.info().is_null());
        let a = w
            .song()
            .unwrap()
            .doc
            .assets
            .iter()
            .find(|a| a.id == new)
            .unwrap();
        assert!(a.processing.is_some());
        assert!(a.origin.is_none());
        let path = doc.parent().unwrap().join(&a.path);
        let cache = w.render_analysis.as_ref().unwrap();
        let start = std::time::Instant::now();
        loop {
            let v = cache.detail(&path).unwrap();
            if v["audio_file_analysis_status"] != "pending" {
                assert_eq!(v["audio_file_analysis_status"], "ready", "{v}");
                assert!(v["audio_file_analysis"]["families"]["pitch"].is_object());
                break;
            }
            assert!(start.elapsed().as_secs() < 15);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(w.catalog.libraries.is_empty());
        assert_eq!(w.search_pool(None, None, "", 0, 10).unwrap()["total"], 0);
        std::fs::remove_file(doc.parent().unwrap().join(&a.path)).unwrap();
        let saved = std::fs::read(&doc).unwrap();
        assert!(w.start_processing(q()).is_err());
        assert_eq!(std::fs::read(&doc).unwrap(), saved);
    }
    #[test]
    fn invalid_parameters_rejected() {
        let mut q = req("nmf_cross");
        assert!(q.validate(false).is_err());
        q.components = 0;
        assert!(q.validate(true).is_err());
    }
}
