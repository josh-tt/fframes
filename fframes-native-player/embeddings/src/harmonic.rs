//! JIT-MPE S, seed 1. See jit/LICENSE for the upstream frontend and weights.
use super::{Encoder, Result, Session, Tensor};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::VecDeque, path::Path};
pub const REV: &str = "jit-s1-08bbd5ac-v2";
const MODEL: &[u8] = include_bytes!("../jit/s1.onnx");
const HASH: &str = "7256e666bbd8930b534e56ba158394a817d43c60580e580a2eeeb9cf3d3e8b6c";
pub fn path(p: &Path) -> std::path::PathBuf {
    p.join("harmonic").join(format!("{REV}.onnx"))
}
pub fn verify(p: &Path) -> Result<()> {
    if format!("{:x}", Sha256::digest(std::fs::read(path(p))?)) != HASH {
        return Err("Repair the harmonic model".into());
    }
    Ok(())
}
pub fn install(p: &Path) -> Result<()> {
    use std::io::Write;
    let dest = path(p);
    let dir = dest.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    f.write_all(MODEL)?;
    f.persist(dest)?;
    verify(p)
}
const HOP: usize = 882;
const LONG: usize = 15053;
const SHORT: usize = 3763;
const BLOCK: usize = 32;
const MEMORY: usize = 107632;
fn hz(m: f64) -> f64 {
    440. * 2f64.powf((m - 69.) / 12.)
}
struct Spectrum {
    window: Vec<f32>,
    bands: Vec<Vec<(usize, f32)>>,
    buf: Vec<f32>,
    mag: Vec<f32>,
}
impl Spectrum {
    fn new(n: usize, fall: usize) -> Self {
        use std::f64::consts::PI;
        let size = n.next_power_of_two();
        let df = 44100. / size as f64;
        let rise = n - fall;
        let w: Vec<_> = (0..n)
            .map(|i| {
                if i < rise {
                    1. - (PI * (i as f64 + 0.5) / rise as f64).cos()
                } else {
                    1. + (PI * ((i - rise) as f64 + 0.5) / fall as f64).cos()
                }
            })
            .collect();
        let sum: f64 = w.iter().sum();
        let bands = (0..300)
            .map(|k| {
                let m = 21. + (k as f64 - 1.) / 3.;
                let (a, b, c) = (hz(m - 1. / 3.) / df, hz(m) / df, hz(m + 1. / 3.) / df);
                if c - a <= 2. {
                    return vec![
                        (b as usize, (1. - b.fract()) as f32),
                        (b as usize + 1, b.fract() as f32),
                    ];
                }
                let tri: Vec<_> = (a.ceil() as usize..=c as usize)
                    .map(|i| (i, ((i as f64 - a) / (b - a)).min((c - i as f64) / (c - b))))
                    .collect();
                let total: f64 = tri.iter().map(|x| x.1).sum();
                tri.into_iter()
                    .map(|(i, v)| (i, (v / total) as f32))
                    .collect()
            })
            .collect();
        Self {
            window: w.into_iter().map(|v| (v / sum) as f32).collect(),
            bands,
            buf: vec![0.; size],
            mag: vec![0.; size / 2],
        }
    }
    fn run(&mut self, pcm: &[f32], out: &mut Vec<f32>) {
        self.buf.fill(0.);
        for ((b, w), s) in self.buf.iter_mut().zip(&self.window).zip(pcm) {
            *b = *s * w;
        }
        let fft: &[_] = if self.buf.len() == 4096 {
            microfft::real::rfft_4096(self.buf.as_mut_slice().try_into().unwrap())
        } else {
            microfft::real::rfft_16384(self.buf.as_mut_slice().try_into().unwrap())
        };
        for (v, c) in self.mag.iter_mut().zip(fft) {
            *v = c.norm_sqr().sqrt()
        }
        out.extend(
            self.bands
                .iter()
                .map(|b| (10000. * b.iter().map(|&(i, w)| w * self.mag[i]).sum::<f32>()).ln_1p()),
        );
    }
}
fn fine(mag: &[f32], note: u8) -> i8 {
    let df = 44100. / 16384.;
    let mut weight = 0.;
    let mut weighted = 0.;
    for h in 1..=4 {
        let f = hz(note as f64) * h as f64;
        let width = (f * (2f64.powf(0.05) - 1.)).max(df);
        let first = (((f - width) / df).round() as usize).max(1);
        let last = ((f + width) / df).round() as usize;
        let i = (first..=last).fold(first, |i, j| if mag[j] > mag[i] { j } else { i });
        if mag[i] < mag[i - 1] || mag[i] < mag[i + 1] {
            continue;
        }
        let power = |j: usize| ((mag[j] as f64).powi(2) + 1e-30).ln();
        let (a, b, c) = (power(i - 1), power(i), power(i + 1));
        let curv = a - 2. * b + c;
        let delta = if curv < 0. { 0.5 * (a - c) / curv } else { 0. };
        let peak = (0.5 * (b - 0.25 * (a - c) * delta)).exp();
        if peak >= 1.12e-5 {
            weight += peak;
            weighted += 1200. * (((i as f64 + delta) * df) / f).log2() * peak
        }
    }
    if weight == 0. {
        0
    } else {
        (((weighted / weight + 50.) / 20.).floor().clamp(0., 4.) as i8 - 2) * 20
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pitch {
    pub midi: u8,
    pub cents: i8,
    pub strength: u8,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Frame {
    pub tick: u32,
    pub pitches: Vec<Pitch>,
}
struct Row {
    tick: u32,
    mag: Vec<f32>,
    fallback: Vec<f32>,
    silent: bool,
}
impl Row {
    fn emit(self, delayed: Option<&[f32]>, sink: &mut impl FnMut(Frame)) {
        if self.silent {
            return;
        }
        let mut pitches = vec![];
        for i in 0..88 {
            let v = delayed.map_or(self.fallback[i], |d| d[i * 2 + 1]);
            if v >= 0. {
                let midi = i as u8 + 21;
                pitches.push(Pitch {
                    midi,
                    cents: fine(&self.mag, midi),
                    strength: (255. / (1. + (-v).exp())).round() as u8,
                })
            }
        }
        if !pitches.is_empty() {
            sink(Frame {
                tick: self.tick,
                pitches,
            })
        }
    }
}
pub struct Detector {
    session: Session,
    short: Spectrum,
    long: Spectrum,
}
impl Detector {
    pub fn open(p: &Path) -> Result<Self> {
        verify(p)?;
        let mut s = None;
        Encoder::session(&mut s, &path(p), true)?;
        Ok(Self {
            session: s.unwrap(),
            short: Spectrum::new(SHORT, 441),
            long: Spectrum::new(LONG, 882),
        })
    }
    /// A stream owns the convolution history and GRU state of exactly one file.
    pub fn stream(&mut self) -> Stream<'_> {
        Stream {
            net: self,
            pcm: vec![0.; LONG],
            memory: vec![0.; MEMORY],
            tick: 0,
            pending: VecDeque::new(),
        }
    }
}
pub struct Stream<'a> {
    net: &'a mut Detector,
    pcm: Vec<f32>,
    memory: Vec<f32>,
    tick: u32,
    pending: VecDeque<Row>,
}
impl Stream<'_> {
    pub fn push(&mut self, pcm: &[f32], mut sink: impl FnMut(Frame)) -> Result<()> {
        for chunk in pcm.chunks(BLOCK * HOP) {
            self.pcm.extend_from_slice(chunk);
            if self.pcm.len() >= LONG + BLOCK * HOP {
                self.block(BLOCK, &mut sink)?
            }
        }
        Ok(())
    }
    pub fn finish(mut self, mut sink: impl FnMut(Frame)) -> Result<()> {
        let n = (self.pcm.len() - LONG) / HOP;
        if n > 0 {
            self.block(n, &mut sink)?
        }
        for row in self.pending {
            row.emit(None, &mut sink)
        }
        Ok(())
    }
    fn block(&mut self, n: usize, sink: &mut impl FnMut(Frame)) -> Result<()> {
        let mut x = Vec::with_capacity(BLOCK * 600);
        let mut rows = vec![];
        for i in 1..=n {
            let end = LONG + i * HOP;
            let short = &self.pcm[end - SHORT..end];
            let mean = short.iter().map(|&s| s as f64).sum::<f64>() / SHORT as f64;
            let silent = short
                .iter()
                .map(|&s| (s as f64 - mean).powi(2))
                .sum::<f64>()
                < 2.511886431509582e-10 * SHORT as f64;
            self.net.short.run(short, &mut x);
            self.net.long.run(&self.pcm[end - LONG..end], &mut x);
            self.tick += 1;
            rows.push(Row {
                tick: self.tick,
                silent,
                mag: self.net.long.mag.clone(),
                fallback: Vec::new(),
            });
        }
        x.resize(BLOCK * 600, 0.);
        let out=self.net.session.run(ort::inputs!["features"=>Tensor::from_array(([1,BLOCK,2,300],x))?,"memory"=>Tensor::from_array(([MEMORY],std::mem::take(&mut self.memory)))?])?;
        self.memory = out["next"].try_extract_tensor::<f32>()?.1.to_vec();
        for (mut row, v) in rows.into_iter().zip(
            out["logits"]
                .try_extract_tensor::<f32>()?
                .1
                .chunks_exact(176),
        ) {
            row.fallback = v.iter().step_by(2).copied().collect();
            self.pending.push_back(row);
            if self.pending.len() > 8 {
                self.pending.pop_front().unwrap().emit(Some(v), sink)
            }
        }
        self.pcm.drain(..n * HOP);
        Ok(())
    }
}
