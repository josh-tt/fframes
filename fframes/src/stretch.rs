//! Offline transforms. Only the adapter knows about the vendor and its latency.
use lru::LruCache;
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::sync::{Arc, LazyLock};

pub(crate) type Buffer = Arc<Vec<Vec<f32>>>;
struct Request<'a> {
    channels: &'a [Vec<f32>],
    rate: usize,
    frames: usize,
    cents: f64,
}
trait Engine {
    const VERSION: &'static str;
    fn render(req: &Request<'_>) -> Result<Vec<Vec<f32>>, String>;
}
struct Signalsmith;
impl Engine for Signalsmith {
    const VERSION: &'static str = "signalsmith-stretch-0.1.3-default-v1";
    fn render(r: &Request<'_>) -> Result<Vec<Vec<f32>>, String> {
        let count = r.channels.len();
        let mut engine = signalsmith_stretch::Stretch::preset_default(count as u32, r.rate as u32);
        engine.set_transpose_factor_semitones((r.cents / 100.) as f32, None);
        // exact() seeks by the input latency and folds the output tail. Pad short
        // clips proportionally, then crop, preserving the requested time ratio.
        let len = r.channels[0].len();
        let scale = (engine.input_latency() + 1)
            .div_ceil(len)
            .max((2 * engine.output_latency() + 1).div_ceil(r.frames))
            .max(1);
        if len.max(r.frames).saturating_mul(scale) > r.rate * 600 + 1 {
            return Err("Stretch request exceeds the preparation budget".into());
        }
        let mut input = vec![0.; len * count * scale];
        for (i, c) in r.channels.iter().enumerate() {
            for (dst, src) in input[i..].iter_mut().step_by(count).zip(c) {
                *dst = *src;
            }
        }
        let mut out = vec![0.; r.frames * count * scale];
        if !engine.exact(&input, &mut out) || out.iter().any(|x| !x.is_finite()) {
            return Err("Could not stretch the requested source range".into());
        }
        Ok((0..count)
            .map(|i| {
                out[i..]
                    .iter()
                    .step_by(count)
                    .take(r.frames)
                    .copied()
                    .collect()
            })
            .collect())
    }
}
struct Cache {
    entries: LruCache<[u8; 32], Buffer>,
    bytes: usize,
}
static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(|| {
    Mutex::new(Cache {
        entries: LruCache::unbounded(),
        bytes: 0,
    })
});
const LIMIT: usize = 128 * 1024 * 1024;
pub(crate) fn prepare(
    channels: &[Vec<f32>],
    rate: usize,
    frames: usize,
    cents: f64,
) -> Result<Buffer, String> {
    cached::<Signalsmith>(&Request {
        channels,
        rate,
        frames,
        cents,
    })
}
fn cached<E: Engine>(r: &Request<'_>) -> Result<Buffer, String> {
    let mut hash = Sha256::new();
    hash.update(E::VERSION);
    hash.update(r.rate.to_le_bytes());
    hash.update(r.frames.to_le_bytes());
    hash.update(r.cents.to_le_bytes());
    hash.update(r.channels.len().to_le_bytes());
    for channel in r.channels {
        hash.update(bytemuck::cast_slice(channel));
    }
    let key = hash.finalize().into();
    if let Some(buf) = CACHE.lock().entries.get(&key) {
        return Ok(buf.clone());
    }
    let output = Arc::new(E::render(r)?);
    let size = r.frames * r.channels.len() * 4;
    if size <= LIMIT {
        let mut cache = CACHE.lock();
        if let Some(buf) = cache.entries.get(&key) {
            return Ok(buf.clone());
        }
        while cache.bytes + size > LIMIT {
            let Some((_, old)) = cache.entries.pop_lru() else {
                break;
            };
            cache.bytes -= old.len() * old[0].len() * 4;
        }
        cache.entries.put(key, output.clone());
        cache.bytes += size;
    }
    Ok(output)
}

#[test]
fn exact_length_independent_pitch_and_reuse() {
    let input: Vec<f32> = (0..46080)
        .map(|i| (i as f32 * 440. * std::f32::consts::TAU / 48000.).sin())
        .collect();
    let channels = [input.clone(), input];
    for cents in [0., 1200.] {
        let buffer = prepare(&channels, 48000, 48000, cents).unwrap();
        assert!(Arc::ptr_eq(
            &buffer,
            &prepare(&channels, 48000, 48000, cents).unwrap()
        ));
        for c in buffer.iter() {
            assert_eq!(c.len(), 48000);
            let count = c[6000..42000]
                .windows(2)
                .filter(|w| w[0] < 0. && w[1] >= 0.)
                .count();
            assert!(count.abs_diff(if cents == 0. { 330 } else { 660 }) < 3);
        }
    }
}

/// Runs the isolated stereo pitch processor used by the Sample Editor worker.
/// The stream header reports latency in frames. Each packet contains a frame
/// count, a semitone offset, then interleaved little-endian stereo floats.
/// Process one bounded stereo buffer at 48 kHz for the offline Time Stretch effect.
#[doc(hidden)]
pub fn time_stretch_worker() -> std::io::Result<()> {
    use std::io::{Error, ErrorKind, Read, Write};
    let mut input = std::io::stdin().lock();
    let mut header = [0; 8];
    input.read_exact(&mut header)?;
    let frames = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
    let target = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
    if !(1..=48000 * 90).contains(&frames) || !(1..=48000 * 90).contains(&target) {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; frames * 8];
    input.read_exact(&mut bytes)?;
    let channels: Vec<Vec<f32>> = (0..2)
        .map(|ch| {
            bytes
                .chunks_exact(4)
                .skip(ch)
                .step_by(2)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect()
        })
        .collect();
    let audio = Signalsmith::render(&Request {
        channels: &channels,
        rate: 48000,
        frames: target,
        cents: 0.,
    })
    .map_err(Error::other)?;
    bytes.clear();
    for i in 0..target {
        for ch in &audio {
            bytes.extend_from_slice(&ch[i].to_le_bytes());
        }
    }
    std::io::stdout().lock().write_all(&bytes)
}

#[doc(hidden)]
pub fn pitch_worker() -> std::io::Result<()> {
    use std::io::{Read, Write};
    let (mut input, mut output) = (std::io::stdin().lock(), std::io::stdout().lock());
    let mut engine = signalsmith_stretch::Stretch::preset_default(2, 48000);
    output.write_all(&((engine.input_latency() + engine.output_latency()) as u32).to_le_bytes())?;
    output.flush()?;
    let mut hdr = [0; 8];
    loop {
        match input.read_exact(&mut hdr) {
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            other => other?,
        }
        let n = u32::from_le_bytes(hdr[..4].try_into().unwrap()) as usize;
        let pitch = f32::from_le_bytes(hdr[4..].try_into().unwrap());
        if !(1..=8192).contains(&n) || !(-24.0..=24.0).contains(&pitch) {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let mut bytes = vec![0; n * 8];
        input.read_exact(&mut bytes)?;
        let data = bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect::<Vec<_>>();
        let mut out = vec![0.; n * 2];
        engine.set_transpose_factor_semitones(pitch, None);
        engine.process(&data, &mut out);
        for (b, s) in bytes.chunks_exact_mut(4).zip(out) {
            b.copy_from_slice(&s.to_le_bytes());
        }
        output.write_all(&bytes)?;
        output.flush()?;
    }
}
