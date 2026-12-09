//! Local semantic audio and language embeddings for the native player.
pub mod harmonic;
pub mod pack;
pub mod storage;
pub mod tags;

use ort::{session::Session, value::Tensor};
use std::path::Path;
use tokenizers::{Tokenizer, TruncationParams};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub const DIM: usize = 512;
pub const SAMPLE_RATE: usize = 48000;
const WINDOW: usize = SAMPLE_RATE * 10;

pub fn normalize(mut v: Vec<f32>) -> Result<Vec<f32>> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if v.len() != DIM || !norm.is_finite() || norm <= 0. {
        return Err("Invalid semantic embedding".into());
    }
    for x in &mut v {
        *x /= norm;
    }
    Ok(v)
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| x * y)
        .sum::<f32>()
        .clamp(-1., 1.)
}

pub fn combined(a: &[f32], b: &[f32]) -> Result<Vec<f32>> {
    normalize(a.iter().zip(b).map(|(x, y)| x + y).collect())
}

fn environment() -> Result<&'static ort::environment::Environment> {
    static ENVIRONMENT: std::sync::OnceLock<
        std::result::Result<ort::environment::Environment, String>,
    > = std::sync::OnceLock::new();
    ENVIRONMENT
        .get_or_init(|| {
            ort::init()
                .with_telemetry(false)
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|e| e.clone().into())
}

/// Create on a background worker. Each encoder loads on its first use.
pub struct Encoder {
    dir: std::path::PathBuf,
    audio: Option<Session>,
    indexing: bool,
    text: Option<Session>,
    tokenizer: Option<Tokenizer>,
}

impl Encoder {
    pub fn open(prefs: &Path) -> Result<Self> {
        if !pack::installed(prefs) {
            return Err("Install the semantic model pack first".into());
        }
        Ok(Self {
            dir: pack::location(prefs),
            audio: None,
            indexing: false,
            text: None,
            tokenizer: None,
        })
    }
    /// Each background worker owns one serial CPU session. Keep the native thread
    /// budget under the player's control, including on machines with `CoreML`.
    pub fn for_indexing(prefs: &Path) -> Result<Self> {
        Ok(Self {
            indexing: true,
            ..Self::open(prefs)?
        })
    }
    fn session<'a>(
        slot: &'a mut Option<Session>,
        path: &Path,
        indexing: bool,
    ) -> Result<&'a mut Session> {
        if slot.is_none() {
            let mut builder = Session::builder(environment()?)?;
            if indexing {
                builder = builder
                    .with_auto_device(ort::session::builder::AutoDevicePolicy::PreferCPU)
                    .map_err(ort::Error::<()>::from)?;
            }
            *slot = Some(
                builder
                    // The optimized ARM CPU graph fails the published tone parity fixture.
                    .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Disable)
                    .map_err(ort::Error::<()>::from)?
                    .with_intra_threads(if indexing { 1 } else { 2 })
                    .map_err(ort::Error::<()>::from)?
                    .with_inter_threads(1)
                    .map_err(ort::Error::<()>::from)?
                    .commit_from_file(path)?,
            );
        }
        Ok(slot.as_mut().unwrap())
    }
    pub fn text(&mut self, text: &str) -> Result<Vec<f32>> {
        if text.trim().is_empty() {
            return Err("Enter a semantic description".into());
        }
        if self.tokenizer.is_none() {
            let mut tok = Tokenizer::from_file(self.dir.join("tokenizer.json"))?;
            tok.with_truncation(Some(TruncationParams {
                max_length: 77,
                ..Default::default()
            }))?;
            self.tokenizer = Some(tok);
        }
        let enc = self.tokenizer.as_ref().unwrap().encode(text, true)?;
        let ids = enc
            .get_ids()
            .iter()
            .map(|x| i64::from(*x))
            .collect::<Vec<_>>();
        let mask = enc
            .get_attention_mask()
            .iter()
            .map(|x| i64::from(*x))
            .collect::<Vec<_>>();
        let shape = [1, ids.len()];
        let sess = Self::session(&mut self.text, &self.dir.join("text.onnx"), self.indexing)?;
        let outputs=sess.run(ort::inputs!["input_ids"=>Tensor::from_array((shape,ids))?,"attention_mask"=>Tensor::from_array((shape,mask))?])?;
        normalize(outputs["embedding"].try_extract_tensor::<f32>()?.1.to_vec())
    }
    /// Input is downmixed mono PCM at 48 kHz, restricted to the source interval.
    pub fn audio(
        &mut self,
        pcm: &[f32],
        mut check: impl FnMut() -> Result<()>,
    ) -> Result<Vec<f32>> {
        if pcm.is_empty() {
            return Err("Empty audio interval".into());
        }
        let sess = Self::session(&mut self.audio, &self.dir.join("audio.onnx"), self.indexing)?;
        let mut total = vec![0.; DIM];
        for chunk in pcm.chunks(WINDOW) {
            check()?;
            let mut input = vec![0.; WINDOW];
            for dest in input.chunks_exact_mut(chunk.len()) {
                dest.copy_from_slice(chunk);
            }
            let outputs =
                sess.run(ort::inputs!["audio"=>Tensor::from_array(([1,WINDOW],input))?])?;
            let v = normalize(outputs["embedding"].try_extract_tensor::<f32>()?.1.to_vec())?;
            for (x, y) in total.iter_mut().zip(v) {
                *x += y;
            }
        }
        normalize(total)
    }
}

/// Backend contract for computing local, comparable audio and language vectors.
/// Implementations receive mono PCM at their declared rate and can yield between windows.
pub trait SemanticModel {
    fn revision(&self) -> &str;
    fn sample_rate(&self) -> usize;
    fn embed_audio(
        &mut self,
        pcm: &[f32],
        check: &mut dyn FnMut() -> Result<()>,
    ) -> Result<Vec<f32>>;
    fn embed_text(&mut self, description: &str) -> Result<Vec<f32>>;
}
impl SemanticModel for Encoder {
    fn revision(&self) -> &str {
        pack::REVISION
    }
    fn sample_rate(&self) -> usize {
        SAMPLE_RATE
    }
    fn embed_audio(
        &mut self,
        pcm: &[f32],
        check: &mut dyn FnMut() -> Result<()>,
    ) -> Result<Vec<f32>> {
        self.audio(pcm, check)
    }
    fn embed_text(&mut self, description: &str) -> Result<Vec<f32>> {
        self.text(description)
    }
}
#[cfg(test)]
mod scores {
    use super::*;
    #[test]
    fn cosine_retains_sign_and_equal_audio_text_weights() {
        let mut a = vec![0.; DIM];
        a[0] = 1.;
        let mut b = vec![0.; DIM];
        b[1] = 1.;
        assert_eq!(cosine(&a, &b), 0.);
        let mix = combined(&a, &b).unwrap();
        assert!((cosine(&mix, &a) - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5);
        assert_eq!(cosine(&mix, &a), cosine(&mix, &b));
        a[0] = -1.;
        let mut pos = a.clone();
        pos[0] = 1.;
        assert_eq!(cosine(&pos, &a), -1.);
        assert!(combined(&pos, &a).is_err());
    }
}
