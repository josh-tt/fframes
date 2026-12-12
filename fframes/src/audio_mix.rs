//! The audio mixer: places every track of the resolved audio map on the output timeline
//! with sample accuracy and mixes them to stereo.
//!
//! - tracks start and end at their exact sample, also in the middle of an encoder frame,
//! - each track has gain, pan, fades, a file offset and range-driven ducking (`TrackMix`),
//! - a Kaiser-windowed sinc resamples sources at other sample rates and plays them at their
//!   `rate`,
//! - a track with effects (`Effect`) is rendered with its effects once, when the mixer is
//!   built, and is then read from that buffer,
//! - the mixer sums overlapping tracks linearly and runs the sum through a lookahead peak
//!   limiter, so loud overlaps neither intermodulate nor clip.
use crate::{
    AudioData, AudioTimelineSamples, AudioTimelineUnit, Ducking, Effect, MediaProvider,
    ResolvedAudioMap, TrackMix,
};
use std::collections::VecDeque;
use std::ops::Range;

/// Master bus settings.
#[derive(Debug, Clone, Copy)]
pub struct AudioMixOptions {
    pub master_gain_db: f32,
    /// Peak limiter on the master bus. `None` sums without any protection against clipping.
    pub limiter: Option<LimiterOptions>,
    /// 5 ms fades wherever a track or the rendered range cuts into a sound, so cuts do not
    /// click.
    pub declick: bool,
}

impl Default for AudioMixOptions {
    fn default() -> Self {
        Self {
            master_gain_db: 0.,
            limiter: Some(LimiterOptions::default()),
            declick: true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LimiterOptions {
    /// Maximum sample level in dBFS.
    pub ceiling_db: f32,
    /// The limiter starts reducing the level this long before a peak.
    pub lookahead_ms: f32,
    /// Time constant of the level coming back after a peak.
    pub release_ms: f32,
}

impl Default for LimiterOptions {
    fn default() -> Self {
        Self {
            ceiling_db: -1.,
            lookahead_ms: 5.,
            release_ms: 80.,
        }
    }
}

fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.)
}

const DECLICK_SECONDS: f64 = 0.005;

/// Modified Bessel function of the first kind, order 0 (for the Kaiser window).
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.;
    let mut term = 1.;
    let half = x / 2.;
    for k in 1..50 {
        term *= (half / f64::from(k)) * (half / f64::from(k));
        sum += term;
        if term < sum * 1e-12 {
            break;
        }
    }
    sum
}

/// Polyphase table of a Kaiser-windowed sinc low-pass. When downsampling the cutoff drops to
/// the output Nyquist so nothing above it aliases.
struct SincResampler {
    half: usize,
    phases: usize,
    table: Vec<f32>,
}

impl SincResampler {
    const ZERO_CROSSINGS: f64 = 8.;
    const PHASES: usize = 256;
    const KAISER_BETA: f64 = 8.6;

    fn new(source_rate: f64, output_rate: f64) -> Self {
        let cutoff = (output_rate / source_rate).min(1.) * 0.95;
        let half = (Self::ZERO_CROSSINGS / cutoff).ceil() as usize;
        let taps = 2 * half;
        let phases = Self::PHASES;
        let norm = bessel_i0(Self::KAISER_BETA);
        let mut table = Vec::with_capacity((phases + 1) * taps);

        for p in 0..=phases {
            let frac = p as f64 / phases as f64;
            let row_start = table.len();
            for j in 0..taps {
                // Distance between the interpolated position and source sample `floor + k`.
                let k = j as f64 - half as f64 + 1.;
                let d = k - frac;
                let v = d / half as f64;
                let window = if v.abs() < 1. {
                    bessel_i0(Self::KAISER_BETA * (1. - v * v).sqrt()) / norm
                } else {
                    0.
                };
                let x = cutoff * d;
                let sinc = if x.abs() < 1e-12 {
                    1.
                } else {
                    (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
                };
                table.push((cutoff * sinc * window) as f32);
            }
            // Unity DC gain for every phase.
            let sum: f32 = table[row_start..].iter().sum();
            if sum.abs() > 1e-9 {
                table[row_start..].iter_mut().for_each(|c| *c /= sum);
            }
        }

        Self {
            half,
            phases,
            table,
        }
    }

    /// Value of `samples` at the fractional position `t`.
    fn sample(&self, samples: &[f32], t: f64) -> f32 {
        if t >= samples.len() as f64 + self.half as f64 {
            return 0.;
        }
        let base = t.floor();
        let frac = t - base;
        let base = base as isize;
        let p = frac * self.phases as f64;
        let p0 = (p.floor() as usize).min(self.phases - 1);
        let w = (p - p0 as f64) as f32;
        let taps = 2 * self.half;
        let row0 = &self.table[p0 * taps..(p0 + 1) * taps];
        let row1 = &self.table[(p0 + 1) * taps..(p0 + 2) * taps];

        let mut acc = 0.;
        for j in 0..taps {
            let index = base + j as isize - self.half as isize + 1;
            if index >= 0 && (index as usize) < samples.len() {
                let coef = row0[j] + (row1[j] - row0[j]) * w;
                acc += samples[index as usize] * coef;
            }
        }
        acc
    }
}

/// Lookahead brickwall limiter (linked stereo). The gain is the sliding minimum of the gain
/// each sample needs, released exponentially and smoothed by a moving average as long as the
/// lookahead, so it reaches the required gain exactly at the (delayed) peak.
struct Limiter {
    ceiling: f64,
    lookahead: usize,
    beta: f64,
    delay: VecDeque<(f32, f32)>,
    min_window: VecDeque<(u64, f64)>,
    released: f64,
    boxcar: Vec<f64>,
    boxcar_sum: f64,
    n: u64,
}

impl Limiter {
    fn new(options: LimiterOptions, sample_rate: usize) -> Self {
        let lookahead = ((f64::from(options.lookahead_ms) / 1000. * sample_rate as f64).round()
            as usize)
            .max(1);
        let release = (f64::from(options.release_ms) / 1000.).max(1e-4);
        let mut limiter = Self {
            ceiling: 10f64.powf(f64::from(options.ceiling_db) / 20.),
            lookahead,
            beta: 1. - (-1. / (release * sample_rate as f64)).exp(),
            delay: VecDeque::with_capacity(lookahead),
            min_window: VecDeque::new(),
            released: 1.,
            boxcar: vec![1.; lookahead],
            boxcar_sum: lookahead as f64,
            n: 0,
        };
        limiter.reset();
        limiter
    }

    /// Output samples lag the input by this many samples.
    fn latency(&self) -> usize {
        self.lookahead - 1
    }

    fn reset(&mut self) {
        self.delay.clear();
        for _ in 0..self.latency() {
            self.delay.push_back((0., 0.));
        }
        self.min_window.clear();
        self.released = 1.;
        self.boxcar.iter_mut().for_each(|g| *g = 1.);
        self.boxcar_sum = self.lookahead as f64;
        self.n = 0;
    }

    fn process(&mut self, left: f32, right: f32) -> (f32, f32) {
        let peak = f64::from(left.abs().max(right.abs()));
        let required = if peak > self.ceiling {
            self.ceiling / peak
        } else {
            1.
        };

        while self.min_window.back().is_some_and(|(_, g)| *g >= required) {
            self.min_window.pop_back();
        }
        self.min_window.push_back((self.n, required));
        while self
            .min_window
            .front()
            .is_some_and(|(i, _)| *i + self.lookahead as u64 <= self.n)
        {
            self.min_window.pop_front();
        }
        let hold = self.min_window.front().map_or(1., |(_, g)| *g);

        self.released = if hold < self.released {
            hold
        } else {
            self.released + (hold - self.released) * self.beta
        };

        let slot = (self.n % self.lookahead as u64) as usize;
        self.boxcar_sum += self.released - self.boxcar[slot];
        self.boxcar[slot] = self.released;
        if self.n.is_multiple_of(1_000_000) {
            // Kill floating point drift of the running sum.
            self.boxcar_sum = self.boxcar.iter().sum();
        }
        let gain = (self.boxcar_sum / self.lookahead as f64) as f32;
        self.n += 1;

        self.delay.push_back((left, right));
        let (dl, dr) = self.delay.pop_front().unwrap_or((0., 0.));
        let ceiling = self.ceiling as f32;
        (
            (dl * gain).clamp(-ceiling, ceiling),
            (dr * gain).clamp(-ceiling, ceiling),
        )
    }
}

/// Value of `channel` at the source position `position`.
fn read_sample(resampler: Option<&SincResampler>, channel: &[f32], position: f64) -> f32 {
    match resampler {
        None => channel
            .get(position.round() as usize)
            .copied()
            .unwrap_or(0.),
        Some(resampler) => resampler.sample(channel, position),
    }
}

/// An immutable replacement prepared independently of the active mixer.
pub struct PreparedSourceSwap<'m>(PreparedTrack<'m>);

struct PreparedTrack<'m> {
    muted: bool,
    bus: Option<String>,
    region_id: Option<String>,
    file: String,
    source: &'m crate::media::PreloadedAudioData<'m>,
    /// The track after its effects, one or two channels from `range.start` at the output
    /// rate. `None` for a track without effects, which is read from the file.
    processed: Option<std::sync::Arc<Vec<Vec<f32>>>>,
    /// Gain in dB that `Effect::NormalizeLufs` applied.
    normalize_db: f32,
    /// Output samples.
    range: Range<usize>,
    /// Position in the file (source samples) at `range.start`.
    source_start: f64,
    /// Source samples per output sample.
    ratio: f64,
    resampler: Option<std::sync::Arc<SincResampler>>,
    gain: f32,
    /// Mono: equal-power pan gains; stereo: balance attenuation per side.
    pan: (f32, f32),
    mix: TrackMix,
    fade_in: f64,
    fade_out: f64,
    declick_in: bool,
    declick_out: bool,
    /// Voice ranges (output samples) this track is ducked under, merged.
    duck_under: Vec<Range<f64>>,
}

/// The reverse of the same forward sample sequence, including any silence past EOF.
fn source_position(offset: f64, ratio: f64, length: usize, index: usize, reverse: bool) -> f64 {
    offset + (if reverse { length - 1 - index } else { index }) as f64 * ratio
}
fn region_pan(pan: f32, stereo: bool) -> (f32, f32) {
    let pan = pan.clamp(-1., 1.);
    if pan.abs() < 1e-6 {
        (1., 1.)
    } else if stereo {
        // Balance: attenuate the opposite side.
        let attenuation = (pan.abs() * std::f32::consts::FRAC_PI_2).cos();
        if pan > 0. {
            (attenuation, 1.)
        } else {
            (1., attenuation)
        }
    } else {
        // Equal power, compensated to unity at the center.
        let x = f32::midpoint(pan, 1.) * std::f32::consts::FRAC_PI_2;
        (
            (std::f32::consts::SQRT_2 * x.cos()).min(1.),
            (std::f32::consts::SQRT_2 * x.sin()).min(1.),
        )
    }
}

impl PreparedTrack<'_> {
    fn audible(&self) -> bool {
        !self.muted && !self.mix.muted
    }
    /// Left sample and right sample (`None` for mono) at output sample `n`.
    fn frame(&self, n: usize) -> (f32, Option<f32>) {
        if let Some(channels) = &self.processed {
            let i = n - self.range.start;
            return (channels[0][i], channels.get(1).map(|right| right[i]));
        }
        let position = source_position(
            self.source_start,
            self.ratio,
            self.range.len(),
            n - self.range.start,
            self.mix.reverse,
        );
        let resampler = self.resampler.as_deref();
        (
            read_sample(resampler, self.source.samples.as_ref(), position),
            self.source
                .right
                .as_deref()
                .map(|right| read_sample(resampler, right, position)),
        )
    }

    fn envelope(&self, n: usize, sample_rate: f64) -> f32 {
        let from_start = (n - self.range.start) as f64;
        let to_end = (self.range.end - n) as f64;
        let mut gain = self.gain;

        if self.fade_in > 0. && from_start < self.fade_in {
            gain *= self.mix.fade_curve.gain((from_start / self.fade_in) as f32);
        } else if self.declick_in && from_start < DECLICK_SECONDS * sample_rate {
            gain *= (from_start / (DECLICK_SECONDS * sample_rate)) as f32;
        }

        if self.fade_out > 0. && to_end <= self.fade_out {
            gain *= self
                .mix
                .fade_curve
                .gain(((to_end - 1.) / self.fade_out) as f32);
        } else if self.declick_out && to_end <= DECLICK_SECONDS * sample_rate {
            gain *= ((to_end - 1.) / (DECLICK_SECONDS * sample_rate)).max(0.) as f32;
        }

        if let Some(ducking) = self.mix.duck {
            gain *= db_to_gain(duck_db(&self.duck_under, &ducking, n as f64, sample_rate));
        }

        gain
    }
}

/// Attenuation of a ducked track at output sample `n`.
fn duck_db(voices: &[Range<f64>], ducking: &Ducking, n: f64, sample_rate: f64) -> f32 {
    let attack = f64::from(ducking.attack) * sample_rate;
    let hold = f64::from(ducking.hold) * sample_rate;
    let release = f64::from(ducking.release) * sample_rate;
    let raised_cosine = |t: f64| (1. - (t.clamp(0., 1.) * std::f64::consts::PI).cos()) * 0.5;

    let mut depth: f64 = 0.;
    for voice in voices {
        let down_from = voice.start - attack;
        let up_from = voice.end + hold;
        if n < down_from || n >= up_from + release {
            continue;
        }
        let amount = if n < voice.start {
            if attack > 0. {
                raised_cosine((n - down_from) / attack)
            } else {
                1.
            }
        } else if n < up_from {
            1.
        } else {
            1. - raised_cosine((n - up_from) / release.max(1.))
        };
        depth = depth.max(amount);
    }
    ducking.depth_db * depth as f32
}

#[derive(Clone, Copy)]
struct StereoLevel {
    from: [f32; 2],
    to: [f32; 2],
    remaining: usize,
    length: usize,
}
impl StereoLevel {
    fn new(gain: f32, pan: f32) -> Self {
        let g = db_to_gain(gain);
        let atten = (pan.abs() * std::f32::consts::FRAC_PI_2).cos().max(0.);
        let v = [
            if pan > 0. { g * atten } else { g },
            if pan < 0. { g * atten } else { g },
        ];
        Self {
            from: v,
            to: v,
            remaining: 0,
            length: 1,
        }
    }
    fn at(self, n: usize) -> [f32; 2] {
        if n >= self.remaining {
            return self.to;
        }
        let f = 1. - (self.remaining - n) as f32 / self.length as f32;
        std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * f)
    }
    fn update(&mut self, target: Self, length: usize) {
        if self.to != target.to {
            self.from = self.at(0);
            self.to = target.to;
            self.length = length.max(1);
            self.remaining = self.length;
        }
    }
}

/// Mixes the resolved audio map block by block. Blocks are expected in order (the limiter is
/// stateful); jumping elsewhere resets the limiter.
pub struct AudioMixer<'m> {
    tracks: Vec<PreparedTrack<'m>>,
    sample_rate: usize,
    bus_levels: std::collections::HashMap<String, StereoLevel>,
    bus_scratch: (Vec<f32>, Vec<f32>),
    master_gain: StereoLevel,
    limiter: Option<Limiter>,
    /// The next raw sample the limiter expects.
    next_raw: Option<usize>,
    output_range: Range<usize>,
    total_samples: usize,
    declick: bool,
    missing: Vec<String>,
}

impl<'m> AudioMixer<'m> {
    /// `output_range` is the part of the timeline being rendered (in samples at
    /// `sample_rate`), `total_samples` the length of the whole video.
    pub fn new(
        audio_map: Option<&ResolvedAudioMap<AudioTimelineSamples>>,
        media: Option<&'m dyn MediaProvider<'m>>,
        sample_rate: usize,
        output_range: Range<usize>,
        total_samples: usize,
        options: AudioMixOptions,
    ) -> Self {
        Self::new_rescaled(
            audio_map,
            sample_rate,
            media,
            sample_rate,
            output_range,
            total_samples,
            options,
        )
    }

    /// Like `new` for an audio map resolved at `map_sample_rate` while the output runs at
    /// `sample_rate`, e.g. when the encoder does not support the requested rate (Opus is
    /// 48 kHz only). `output_range` and `total_samples` are at `sample_rate`.
    pub fn new_rescaled(
        audio_map: Option<&ResolvedAudioMap<AudioTimelineSamples>>,
        map_sample_rate: usize,
        media: Option<&'m dyn MediaProvider<'m>>,
        sample_rate: usize,
        output_range: Range<usize>,
        total_samples: usize,
        options: AudioMixOptions,
    ) -> Self {
        let mut missing = Vec::new();
        let resolved = audio_map.map_or_default(super::audio_map::ResolvedAudioMap::tracks);
        let rate = sample_rate as f64;
        let rescale = sample_rate as f64 / map_sample_rate.max(1) as f64;
        let to_output = |sample: usize| (sample as f64 * rescale).round() as usize;

        let voices: Vec<Range<f64>> = resolved
            .iter()
            .filter(|t| {
                t.mix.voice
                    && !t.muted
                    && !t.mix.muted
                    && matches!(
                        media.and_then(|m| m.resolve_audio(&t.file)),
                        Some(AudioData::Preloaded(_))
                    )
            })
            .map(|t| {
                to_output(t.range.start.as_usize()) as f64..to_output(t.range.end.as_usize()) as f64
            })
            .collect();

        let mut tracks = Vec::new();
        let mut tables = std::collections::HashMap::new();
        for track in resolved {
            let audio = match media.and_then(|m| m.resolve_audio(&track.file)) {
                Some(AudioData::Preloaded(data)) => data,
                Some(AudioData::Lazy) => continue,
                None => {
                    crate::diagnostics::report_missing_media(
                        crate::diagnostics::MediaKind::Audio,
                        &track.file,
                    );
                    missing.push(track.file.clone());
                    continue;
                }
            };

            let range =
                to_output(track.range.start.as_usize())..to_output(track.range.end.as_usize());
            if range.is_empty() || audio.sample_rate == 0 {
                continue;
            }

            let source_rate = f64::from(audio.sample_rate);
            let stretch = track
                .mix
                .timing
                .pitch_cents
                .filter(|pitch| *pitch != 0. || track.mix.rate != 1.);
            let speed = if stretch.is_some() {
                1.
            } else {
                f64::from(track.mix.rate)
            };
            let ratio = source_rate / rate * speed;
            let source_start = f64::from(track.mix.offset) * source_rate;
            let natural_end =
                range.start as f64 + (audio.samples.len() as f64 - source_start) / ratio;
            #[expect(
                clippy::float_cmp,
                reason = "1.0 means the file is read sample by sample"
            )]
            let resampler = (ratio != 1.).then(|| {
                tables
                    .entry((audio.sample_rate, (speed as f32).to_bits()))
                    .or_insert_with(|| {
                        std::sync::Arc::new(SincResampler::new(source_rate * speed, rate))
                    })
                    .clone()
            });

            let mut normalize_db = 0.;
            let processed = if stretch.is_some() || !track.mix.effects.is_empty() {
                let length = if stretch.is_some() {
                    let span = track
                        .mix
                        .timing
                        .source_seconds
                        .unwrap_or(range.len() as f64 * f64::from(track.mix.rate) / rate);
                    ((span * rate).round() as usize).max(1)
                } else {
                    range.len()
                };
                if stretch.is_some() && length.max(range.len()) > sample_rate * 600 + 1 {
                    missing.push(format!("Stretch range too long for {}", track.file));
                    continue;
                }
                let read = |channel: &[f32]| -> Vec<f32> {
                    (0..length)
                        .map(|i| {
                            let position =
                                source_position(source_start, ratio, length, i, track.mix.reverse);
                            read_sample(resampler.as_deref(), channel, position)
                        })
                        .collect()
                };
                let channels: Vec<Vec<f32>> = std::iter::once(audio.samples.as_ref())
                    .chain(audio.right.as_deref())
                    .map(read)
                    .collect();
                #[cfg(not(target_arch = "wasm32"))]
                let mut channels = if let Some(cents) = stretch {
                    match crate::stretch::prepare(&channels, sample_rate, range.len(), cents) {
                        Ok(buf) => buf,
                        Err(e) => {
                            missing.push(format!("Stretch failed for {}: {e}", track.file));
                            continue;
                        }
                    }
                } else {
                    std::sync::Arc::new(channels)
                };
                #[cfg(target_arch = "wasm32")]
                let mut channels = std::sync::Arc::new(channels);
                if !track.mix.effects.is_empty() {
                    normalize_db = crate::audio_effects::apply_effects(
                        &track.mix.effects,
                        sample_rate,
                        std::sync::Arc::make_mut(&mut channels),
                    );
                }
                Some(channels)
            } else {
                None
            };
            let stereo = processed
                .as_ref()
                .map_or(audio.is_stereo(), |channels| channels.len() == 2);

            let pan = region_pan(track.mix.pan, stereo);

            let duck_under = match track.mix.duck {
                Some(ducking) => merge_ranges(
                    voices
                        .iter()
                        // A voice track does not duck itself.
                        .filter(|v| {
                            !(track.mix.voice && **v == (range.start as f64..range.end as f64))
                        })
                        .cloned()
                        .collect(),
                    f64::from(ducking.merge_gap) * rate,
                ),
                None => Vec::new(),
            };

            let cut_start = track.mix.offset > 0.;
            let cut_end = (range.end as f64) < natural_end - 1.;
            tracks.push(PreparedTrack {
                muted: track.muted,
                bus: track.bus.as_ref().map(|b| b.0.clone()),
                region_id: track.region_id.clone(),
                file: track.file.clone(),
                source: audio,
                processed,
                normalize_db,
                source_start,
                ratio,
                resampler,
                gain: db_to_gain(track.mix.gain_db),
                pan,
                mix: track.mix.clone(),
                fade_in: f64::from(track.mix.fade_in) * rate,
                fade_out: f64::from(track.mix.fade_out) * rate,
                declick_in: options.declick
                    && if track.mix.reverse {
                        cut_end
                    } else {
                        cut_start
                    },
                declick_out: options.declick
                    && if track.mix.reverse {
                        cut_start
                    } else {
                        cut_end
                    },
                range,
                duck_under,
            });
        }

        let bus_levels = audio_map
            .into_iter()
            .flat_map(|m| m.0.iter())
            .filter_map(|t| t.bus.as_ref())
            .map(|(id, g, p)| (id.clone(), StereoLevel::new(*g, *p)))
            .collect();

        Self {
            bus_levels,
            bus_scratch: Default::default(),
            tracks,
            sample_rate,
            master_gain: StereoLevel::new(options.master_gain_db, 0.),
            limiter: options.limiter.map(|l| Limiter::new(l, sample_rate)),
            next_raw: None,
            output_range,
            total_samples,
            declick: options.declick,
            missing,
        }
    }

    /// Audio files of the map the media provider does not have.
    pub fn missing_files(&self) -> &[String] {
        &self.missing
    }

    /// Reposition prepared samples without decoding or filtering them again.
    pub fn move_regions(&mut self, positions: &[crate::RegionPosition]) {
        let positions: std::collections::HashMap<_, _> =
            positions.iter().map(|p| (p.id.as_str(), p.start)).collect();
        let mut moved_voice = false;
        for track in &mut self.tracks {
            if let Some(start) = track.region_id.as_deref().and_then(|id| positions.get(id)) {
                let start = (start * self.sample_rate as f64).round() as usize;
                track.range = start..start.saturating_add(track.range.len());
                moved_voice |= track.mix.voice;
            }
        }
        if moved_voice {
            self.refresh_ducking();
        }
        self.next_raw = None;
    }

    fn refresh_ducking(&mut self) {
        let voices: Vec<_> = self
            .tracks
            .iter()
            .filter(|t| t.mix.voice && t.audible())
            .map(|t| t.range.start as f64..t.range.end as f64)
            .collect();
        for track in &mut self.tracks {
            if let Some(duck) = track.mix.duck {
                let own = track.range.start as f64..track.range.end as f64;
                track.duck_under = merge_ranges(
                    voices
                        .iter()
                        .filter(|r| !track.mix.voice || **r != own)
                        .cloned()
                        .collect(),
                    f64::from(duck.merge_gap) * self.sample_rate as f64,
                );
            }
        }
    }

    /// Update prepared regions by stable ID. Simple moves and level changes reuse DSP buffers.
    pub fn update_regions(
        &mut self,
        edits: &std::collections::HashMap<String, crate::SampleRegion>,
        media: Option<&'m dyn MediaProvider<'m>>,
    ) {
        let mut rebuild = Vec::new();
        let mut unmatched: std::collections::BTreeSet<_> = edits.keys().collect();
        let mut indices = Vec::new();
        let mut refresh_ducking = false;
        for (index, track) in self.tracks.iter_mut().enumerate() {
            let Some(region) = track.region_id.as_ref().and_then(|id| edits.get(id)) else {
                continue;
            };
            unmatched.remove(&region.id);
            let at = |s: f64| (s * self.sample_rate as f64).round() as usize;
            let range = at(region.start)..at(region.start + region.duration);
            refresh_ducking |= track.mix.voice || region.mix.voice || region.mix.duck.is_some();
            // These controls run after preparation. All other DSP inputs must match.
            track.mix.pan = region.mix.pan;
            track.mix.fade_in = region.mix.fade_in;
            track.mix.fade_out = region.mix.fade_out;
            track.mix.fade_curve = region.mix.fade_curve;
            track.mix.gain_db = region.mix.gain_db;
            track.mix.muted = region.mix.muted;
            if track.file == region.sample
                && track.mix == region.mix
                && track.range.len() == range.len()
                && matches!(media.and_then(|m| m.resolve_audio(&track.file)),
                    Some(AudioData::Preloaded(source)) if std::ptr::eq(track.source,source))
            {
                let stereo = track
                    .processed
                    .as_ref()
                    .map_or(track.source.is_stereo(), |ch| ch.len() == 2);
                track.pan = region_pan(track.mix.pan, stereo);
                track.fade_in = f64::from(track.mix.fade_in) * self.sample_rate as f64;
                track.fade_out = f64::from(track.mix.fade_out) * self.sample_rate as f64;
                track.range = range;
                track.gain = db_to_gain(region.mix.gain_db);
            } else {
                indices.push(index);
                rebuild.push(crate::ResolvedAudioTrack {
                    bus: track.bus.as_ref().map(|id| (id.clone(), 0., 0.)),
                    muted: track.muted,
                    file: region.sample.clone(),
                    mix: region.mix.clone(),
                    region_id: Some(region.id.clone()),
                    range: AudioTimelineSamples::from_usize(range.start)
                        ..AudioTimelineSamples::from_usize(range.end),
                });
            }
        }
        // An offline placement has no prepared track until its source is repaired.
        for id in unmatched {
            let region = &edits[id];
            let at = |s: f64| {
                AudioTimelineSamples::from_usize((s * self.sample_rate as f64).round() as usize)
            };
            rebuild.push(crate::ResolvedAudioTrack {
                bus: None,
                muted: false,
                file: region.sample.clone(),
                mix: region.mix.clone(),
                region_id: Some(id.clone()),
                range: at(region.start)..at(region.start + region.duration),
            });
            refresh_ducking |= region.mix.voice || region.mix.duck.is_some();
        }
        if !rebuild.is_empty() {
            let prepared = Self::new(
                Some(&ResolvedAudioMap(rebuild)),
                media,
                self.sample_rate,
                self.output_range.clone(),
                self.total_samples,
                AudioMixOptions {
                    limiter: None,
                    declick: self.declick,
                    ..Default::default()
                },
            );
            let mut by_id: std::collections::BTreeMap<_, _> = prepared
                .tracks
                .into_iter()
                .map(|t| (t.region_id.clone(), t))
                .collect();
            let mut offline = std::collections::HashSet::new();
            for index in indices {
                if let Some(track) = by_id.remove(&self.tracks[index].region_id) {
                    self.tracks[index] = track;
                } else {
                    offline.insert(index);
                }
            }
            if !offline.is_empty() {
                let mut i = 0;
                self.tracks.retain(|_| {
                    let keep = !offline.contains(&i);
                    i += 1;
                    keep
                });
            }
            self.tracks.extend(by_id.into_values());
        }
        if refresh_ducking {
            self.refresh_ducking();
        }
        self.next_raw = None;
    }

    /// Prepare replacements on a worker. Decoding, resampling tables and region effects
    /// must all be ready before publishing anything to the playback feeder.
    pub fn prepare_source_swaps(
        regions: impl Iterator<Item = crate::SampleRegion>,
        media: Option<&'m dyn MediaProvider<'m>>,
        rate: usize,
        total: usize,
        declick: bool,
    ) -> std::collections::HashMap<String, PreparedSourceSwap<'m>> {
        let at = |s: f64| AudioTimelineSamples::from_usize((s * rate as f64).round() as usize);
        let tracks = regions
            .map(|r| crate::ResolvedAudioTrack {
                bus: None,
                muted: false,
                range: at(r.start)..at(r.start + r.duration),
                file: r.sample,
                mix: r.mix,
                region_id: Some(r.id),
            })
            .collect();
        Self::new(
            Some(&ResolvedAudioMap(tracks)),
            media,
            rate,
            0..total,
            total,
            AudioMixOptions {
                limiter: None,
                declick,
                ..Default::default()
            },
        )
        .tracks
        .into_iter()
        .map(|t| (t.region_id.clone().unwrap(), PreparedSourceSwap(t)))
        .collect()
    }

    /// Install ready sources while preserving the current hit and the limiter's queued signal.
    /// A discontinuity starts a new traversal, including when Cycle wraps inside a region.
    pub fn install_source_swaps(
        &mut self,
        ready: &mut std::collections::HashMap<String, PreparedSourceSwap<'m>>,
        position: usize,
        continuous: bool,
    ) {
        if ready.is_empty() {
            return;
        }
        let raw = self.next_raw.unwrap_or(position);
        let mut refresh = false;
        for track in &mut self.tracks {
            let Some(id) = &track.region_id else { continue };
            let sounding =
                continuous && track.range.start < raw.max(position) && position < track.range.end;
            if !sounding && let Some(PreparedSourceSwap(mut new)) = ready.remove(id) {
                new.bus.clone_from(&track.bus);
                new.muted = track.muted;
                // A later edit invalidates pending versions before publication.
                refresh |= track.mix.voice || new.mix.voice || new.mix.duck.is_some();
                new.duck_under = std::mem::take(&mut track.duck_under);
                *track = new;
            }
        }
        if refresh {
            self.refresh_ducking();
        }
    }

    /// Apply committed placement gains to prepared audio on the mixer thread.
    pub fn set_region_gains(&mut self, gains: &std::collections::HashMap<String, f32>) {
        for track in &mut self.tracks {
            if let Some(db) = track
                .region_id
                .as_ref()
                .and_then(|id| gains.get(id.as_str()))
            {
                track.mix.gain_db = *db;
                track.gain = db_to_gain(*db);
            }
        }
        self.next_raw = None;
    }

    /// Gate arrangement audio and voice triggers without rebuilding prepared clips.
    pub fn set_muted_regions(&mut self, muted: &std::collections::HashSet<String>) {
        let mut changed_voice = false;
        for track in &mut self.tracks {
            if let Some(id) = &track.region_id {
                let next = muted.contains(id);
                changed_voice |= track.mix.voice && next != track.muted;
                track.muted = next;
            }
        }
        if changed_voice {
            self.refresh_ducking();
        }
        self.next_raw = None;
    }

    pub fn update_mix(
        &mut self,
        levels: &[(String, f32, f32)],
        master: Option<f32>,
        owners: Option<&std::collections::HashMap<String, String>>,
    ) {
        let ramp = self.sample_rate / 200;
        if let Some(gain) = master {
            self.master_gain.update(StereoLevel::new(gain, 0.), ramp);
        }
        for (id, g, p) in levels {
            self.bus_levels
                .entry(id.clone())
                .or_insert(StereoLevel::new(0., 0.))
                .update(StereoLevel::new(*g, *p), ramp);
        }
        if let Some(owners) = owners {
            for t in &mut self.tracks {
                if let Some(id) = &t.region_id {
                    t.bus = owners.get(id).cloned();
                }
            }
            self.tracks.sort_by(|a, b| a.bus.cmp(&b.bus));
        }
    }

    pub fn sample_rate(&self) -> usize {
        self.sample_rate
    }

    /// Sums all tracks for `start..start + left.len()` without the master bus.
    fn mix_raw<const METER: bool>(
        &mut self,
        start: usize,
        left: &mut [f32],
        right: &mut [f32],
        tap: &mut impl FnMut(&str, usize, usize, f32),
    ) {
        left.fill(0.);
        right.fill(0.);
        let end = start + left.len();
        let rate = self.sample_rate as f64;

        let (scratch_l, scratch_r) = &mut self.bus_scratch;
        for group in self.tracks.chunk_by(|a, b| a.bus == b.bus) {
            let level = group[0]
                .bus
                .as_ref()
                .and_then(|id| self.bus_levels.get(id))
                .copied();
            let process = level.is_some_and(|v| v.remaining > 0 || v.to != [1., 1.]);
            let (out_l, out_r) = if process {
                scratch_l.resize(left.len(), 0.);
                scratch_r.resize(right.len(), 0.);
                scratch_l.fill(0.);
                scratch_r.fill(0.);
                (&mut scratch_l[..], &mut scratch_r[..])
            } else {
                (&mut *left, &mut *right)
            };
            for track in group {
                if !track.audible() {
                    continue;
                }
                let from = track.range.start.max(start);
                let to = track.range.end.min(end);
                if from >= to {
                    continue;
                }

                let mut peak = 0f32;
                for n in from..to {
                    let gain = track.envelope(n, rate);
                    if gain == 0. {
                        continue;
                    }

                    let i = n - start;
                    let (l, r) = track.frame(n);
                    let (l, r) = (l * gain * track.pan.0, r.unwrap_or(l) * gain * track.pan.1);
                    out_l[i] += l;
                    out_r[i] += r;
                    if METER {
                        let g = level.map_or([1., 1.], |f| f.at(i));
                        peak = peak.max((l * g[0]).abs()).max((r * g[1]).abs());
                    }
                }
                if METER
                    && peak > 0.
                    && let Some(id) = &track.region_id
                {
                    tap(id, from, to, peak);
                }
            }

            if process {
                let f = level.unwrap();
                for i in 0..left.len() {
                    let g = f.at(i);
                    left[i] += scratch_l[i] * g[0];
                    right[i] += scratch_r[i] * g[1];
                }
            }
        }
        for f in self.bus_levels.values_mut() {
            f.remaining = f.remaining.saturating_sub(left.len());
        }
        if self.master_gain.remaining > 0 || self.master_gain.to[0] != 1. {
            for i in 0..left.len() {
                let g = self.master_gain.at(i)[0];
                left[i] *= g;
                right[i] *= g;
            }
            self.master_gain.remaining = self.master_gain.remaining.saturating_sub(left.len());
        }
    }

    /// Fills `left`/`right` with the final mix of the timeline samples starting at `start`.
    pub fn render(&mut self, start: usize, left: &mut [f32], right: &mut [f32]) {
        self.render_inner::<false>(start, left, right, &mut |_, _, _, _| ());
    }

    /// Render once and report each contributing region's stereo peak before master processing.
    /// Sample bounds refer to the raw timeline, including the limiter lookahead.
    pub fn render_with_region_peaks(
        &mut self,
        start: usize,
        left: &mut [f32],
        right: &mut [f32],
        mut tap: impl FnMut(&str, usize, usize, f32),
    ) {
        self.render_inner::<true>(start, left, right, &mut tap);
    }
    fn render_inner<const METER: bool>(
        &mut self,
        start: usize,
        left: &mut [f32],
        right: &mut [f32],
        tap: &mut impl FnMut(&str, usize, usize, f32),
    ) {
        let len = left.len().min(right.len());
        let (left, right) = (&mut left[..len], &mut right[..len]);

        // The limiter is taken out while `mix_raw` borrows the mixer and put back after.
        if let Some(mut limiter) = self.limiter.take() {
            let latency = limiter.latency();
            let mut raw_l = vec![0.; len];
            let mut raw_r = vec![0.; len];

            // The limiter delays by `latency`, so it runs that far ahead of the output.
            if self.next_raw != Some(start + latency) {
                let mut prime_l = vec![0.; latency];
                let mut prime_r = vec![0.; latency];
                self.mix_raw::<METER>(start, &mut prime_l, &mut prime_r, tap);
                limiter.reset();
                for (l, r) in prime_l.into_iter().zip(prime_r) {
                    limiter.process(l, r);
                }
            }

            self.mix_raw::<METER>(start + latency, &mut raw_l, &mut raw_r, tap);
            for i in 0..len {
                let (l, r) = limiter.process(raw_l[i], raw_r[i]);
                left[i] = l;
                right[i] = r;
            }
            self.next_raw = Some(start + latency + len);
            self.limiter = Some(limiter);
        } else {
            self.mix_raw::<METER>(start, left, right, tap);
        }

        if self.declick {
            let edge = (DECLICK_SECONDS * self.sample_rate as f64) as usize;
            for i in 0..len {
                let n = start + i;
                let mut gain = 1.;
                if self.output_range.start > 0 && n < self.output_range.start + edge {
                    gain *= n.saturating_sub(self.output_range.start) as f32 / edge as f32;
                }
                if self.output_range.end < self.total_samples && n + edge >= self.output_range.end {
                    gain *= self.output_range.end.saturating_sub(n + 1) as f32 / edge as f32;
                }
                if gain < 1. {
                    left[i] *= gain;
                    right[i] *= gain;
                }
            }
        }
    }

    /// Render a single placement in isolation at the device rate for browser audition.
    /// Ignores track mute/solo and other placements, and retains the region's own processing.
    pub fn audition_region(
        region: &crate::SampleRegion,
        media: &'m dyn MediaProvider<'m>,
        rate: usize,
    ) -> Option<(Vec<f32>, Vec<f32>)> {
        let Some(AudioData::Preloaded(data)) = media.resolve_audio(&region.sample) else {
            return None;
        };
        // A long empty tail needs no audition buffer.
        let natural = ((data.duration_in_seconds() as f64 - region.mix.offset as f64)
            / region.mix.rate as f64)
            .max(0.);
        let length = (region.duration * rate as f64).round() as usize;
        let audible = ((natural * rate as f64).ceil() as usize).min(length);
        let map = ResolvedAudioMap(vec![crate::audio_map::ResolvedAudioTrack {
            bus: None,
            region_id: Some(region.id.clone()),
            file: region.sample.clone(),
            muted: false,
            range: AudioTimelineSamples(0)..AudioTimelineSamples(length),
            mix: region.mix.clone(),
        }]);
        let mut mixer = Self::new(
            Some(&map),
            Some(media),
            rate,
            0..if region.mix.reverse && audible > 0 {
                length
            } else {
                audible
            },
            length,
            AudioMixOptions {
                limiter: None,
                ..Default::default()
            },
        );
        Some(mixer.render_all())
    }

    /// Mixes the whole output range into two channel buffers.
    pub fn render_all(&mut self) -> (Vec<f32>, Vec<f32>) {
        let len = self.output_range.len();
        let mut left = vec![0.; len];
        let mut right = vec![0.; len];
        let block = 4096;
        let mut offset = 0;
        while offset < len {
            let n = block.min(len - offset);
            let start = self.output_range.start + offset;
            self.render(
                start,
                &mut left[offset..offset + n],
                &mut right[offset..offset + n],
            );
            offset += n;
        }
        (left, right)
    }

    /// The tracks audible at a timeline sample with their position in the file and level.
    pub fn active_tracks_at(&self, sample: usize) -> Vec<ActiveTrack> {
        let rate = self.sample_rate as f64;
        self.tracks
            .iter()
            .filter(|t| t.audible() && t.range.contains(&sample))
            .map(|t| {
                let position = source_position(
                    t.source_start,
                    t.ratio,
                    t.range.len(),
                    sample - t.range.start,
                    t.mix.reverse,
                );
                let source_rate = t.ratio * rate / f64::from(t.mix.rate);
                let gain = t.envelope(sample, rate);
                ActiveTrack {
                    file: t.file.clone(),
                    file_seconds: position / source_rate,
                    gain_db: if gain > 0. {
                        20. * gain.log10() + t.normalize_db
                    } else {
                        f32::NEG_INFINITY
                    },
                    voice: t.mix.voice,
                    ducked_db: t
                        .mix
                        .duck
                        .map_or(0., |d| duck_db(&t.duck_under, &d, sample as f64, rate)),
                    rate: t.mix.rate,
                    effects: t.mix.effects.clone(),
                }
            })
            .collect()
    }
}

/// A track playing at some moment, see `AudioMixer::active_tracks_at`.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ActiveTrack {
    pub file: String,
    /// Position inside the file.
    pub file_seconds: f64,
    /// Effective level (gain, `normalize_lufs`, fades and ducking) in dB.
    pub gain_db: f32,
    pub voice: bool,
    /// Current ducking attenuation (0 when not ducked).
    pub ducked_db: f32,
    /// Playback rate of the file.
    pub rate: f32,
    pub effects: Vec<Effect>,
}

fn merge_ranges(mut ranges: Vec<Range<f64>>, gap: f64) -> Vec<Range<f64>> {
    ranges.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut merged: Vec<Range<f64>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end + gap => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioMap, AudioTimestamp::*, AudioTrack, TimeBase};
    use std::borrow::Cow;
    use std::collections::HashMap;

    #[derive(Debug)]
    struct Media(HashMap<String, AudioData<'static>>);

    impl<'a> MediaProvider<'a> for Media {
        fn resolve_audio(&'a self, name: &str) -> Option<&'a AudioData<'a>> {
            self.0.get(name)
        }
        fn resolve_image(&'a self, _: &str) -> Option<&'a crate::media::ImageData<'a>> {
            None
        }
        fn resolve_subtitles(&'a self, _: &str) -> Option<&'a crate::media::Subtitles> {
            None
        }
        fn resolve_video(&'a self, _: &str) -> Option<&'a crate::media::VideoMedia> {
            None
        }
        fn populate_font_source(&'a self, _: &mut dyn crate::FontSource) {}
        fn populate_image_source(
            &'a self,
            _: &mut HashMap<String, std::sync::Arc<crate::usvgr::PreloadedImageData>>,
        ) {
        }
    }

    fn audio(samples: Vec<f32>, sample_rate: u32) -> AudioData<'static> {
        AudioData::Preloaded(crate::media::PreloadedAudioData {
            samples: Cow::Owned(samples),
            sample_rate,
            right: None,
        })
    }

    const RATE: usize = 44100;

    fn resolve(map: AudioMap, media: &Media) -> ResolvedAudioMap<AudioTimelineSamples> {
        map.resolve_with_scenes(
            None,
            &TimeBase {
                fps: 30,
                sample_rate: RATE,
            },
            |file| Ok(f64::from(media.0[file].duration_in_seconds())),
        )
        .unwrap()
        .unwrap()
    }

    fn no_master() -> AudioMixOptions {
        AudioMixOptions {
            limiter: None,
            declick: false,
            ..Default::default()
        }
    }

    #[test]
    fn track_balance_isolates_overlaps_and_live_ramp_matches_fresh_render() {
        let media = Media(HashMap::from([(
            "tone".into(),
            audio(vec![0.125; RATE], RATE as u32),
        )]));
        let map_at = |db, pan| {
            let mut a = AudioTrack::new("tone", Second(0.)..Eof);
            a.bus = Some(("drums", db, pan));
            let mut b = a.clone();
            b.bus = Some(("bass", 0., 0.));
            resolve(AudioMap::from([a.clone(), a, b]), &media)
        };
        let before = map_at(0., 0.);
        let after = map_at(-6., 1.);
        for limiter in [None, AudioMixOptions::default().limiter] {
            let opts = AudioMixOptions {
                limiter,
                ..no_master()
            };
            let mut live = AudioMixer::new(Some(&before), Some(&media), RATE, 0..RATE, RATE, opts);
            let mut fresh = AudioMixer::new(
                Some(&after),
                Some(&media),
                RATE,
                0..RATE,
                RATE,
                AudioMixOptions {
                    master_gain_db: -3.,
                    ..opts
                },
            );
            let (mut l, mut r) = ([0.; 1024], [0.; 1024]);
            live.render(0, &mut l, &mut r);
            let initial = l[900];
            live.update_mix(&[("drums".into(), -6., 1.)], Some(-3.), None);
            live.render(1024, &mut l, &mut r);
            assert!((l[0] - initial).abs() < 1e-4);
            assert!((l[900] - initial * db_to_gain(-3.) / 3.).abs() < 1e-5);
            assert!((r[900] - l[900] * (1. + 2. * db_to_gain(-6.))).abs() < 1e-5);
            let (mut a, mut b) = ([0.; 1024], [0.; 1024]);
            fresh.render(1024, &mut a, &mut b);
            assert_eq!((l[900], r[900]), (a[900], b[900]));
        }
    }

    #[test]
    fn live_roll_finishes_current_hit_and_retriggers_on_cycle() {
        let bank = crate::ProjectAudioBank::default();
        bank.insert("old".into(), audio(vec![0.5; RATE], RATE as u32));
        let region = |id: &str, start: f64, sample: &str| crate::SampleRegion {
            id: id.into(),
            start,
            duration: 0.25,
            sample: sample.into(),
            mix: Default::default(),
        };
        let project = crate::SampleArrangement {
            timing: Default::default(),
            master_gain_db: None,
            tracks: vec![crate::SampleLane {
                id: "t".into(),
                name: "t".into(),
                state: Default::default(),
                regions: vec![region("a", 0., "old"), region("b", 0.25, "old")],
            }],
            ..Default::default()
        };
        let map = project
            .append_to(AudioMap::none())
            .resolve_with_scenes(
                None,
                &TimeBase {
                    fps: 30,
                    sample_rate: RATE,
                },
                |_| Ok(1.),
            )
            .unwrap()
            .unwrap();
        let mut live = AudioMixer::new(Some(&map), Some(&bank), RATE, 0..RATE, RATE, no_master());
        let mut left = [0.; 128];
        let mut right = [0.; 128];
        live.render(0, &mut left, &mut right);
        assert!(left.iter().all(|s| *s == 0.5));
        bank.insert("new".into(), audio(vec![0.125; RATE], RATE as u32));
        let mut ready = AudioMixer::prepare_source_swaps(
            [region("a", 0., "new"), region("b", 0.25, "new")].into_iter(),
            Some(&bank),
            RATE,
            RATE,
            false,
        );
        live.install_source_swaps(&mut ready, 128, true);
        assert!(ready.contains_key("a") && !ready.contains_key("b"));
        live.render(128, &mut left, &mut right);
        assert!(left.iter().all(|s| *s == 0.5));
        live.render(RATE / 4, &mut left, &mut right);
        assert!(left.iter().all(|s| *s == 0.125));
        live.install_source_swaps(&mut ready, 0, false);
        assert!(ready.is_empty());
        live.render(0, &mut left, &mut right);
        assert!(left.iter().all(|s| *s == 0.125));
    }

    #[test]
    fn stretched_preview_seek_and_export_match() {
        let media = Media(HashMap::from([(
            "tone".into(),
            audio(
                (0..RATE).map(|i| (i as f32 * 0.1).sin() * 0.25).collect(),
                RATE as u32,
            ),
        )]));
        let mut region = crate::SampleRegion {
            id: "a".into(),
            start: 0.125,
            duration: 0.5,
            sample: "tone".into(),
            mix: Default::default(),
        };
        region.mix.offset = 0.2;
        region.set_stretch(true);
        region.resize_stretched(0.75, None).unwrap();
        region.mix.timing.pitch_cents = Some(300.);
        let preview = AudioMixer::audition_region(&region, &media, RATE).unwrap();
        let mut track = AudioTrack::new(
            "tone",
            crate::AudioTimestamp::ExactSecond(0.125)..crate::AudioTimestamp::ExactSecond(0.875),
        );
        track.mix = region.mix;
        let map = resolve(AudioMap::from([track]), &media);
        let mut mix = AudioMixer::new(
            Some(&map),
            Some(&media),
            RATE,
            0..RATE,
            RATE,
            AudioMixOptions {
                limiter: None,
                ..Default::default()
            },
        );
        let all = mix.render_all().0;
        let first = (0.125 * RATE as f64).round() as usize;
        assert_eq!(&all[first..first + preview.0.len()], preview.0.as_slice());
        let mut left = [0.; 128];
        let mut right = [0.; 128];
        mix.render(RATE / 2, &mut left, &mut right);
        assert_eq!(left, all[RATE / 2..RATE / 2 + 128]);
    }

    #[test]
    fn moving_a_processed_region_matches_reopening_the_project() {
        use crate::{SampleArrangement, SampleLane, SampleRegion};
        let media = Media(HashMap::from([
            ("kick".into(), audio(vec![0.5; 1200], RATE as u32)),
            ("other".into(), audio(vec![0.25; 1200], RATE as u32)),
        ]));
        let mix = AudioTrack::new("kick", Second(0.)..Eof)
            .lowpass(6000.)
            .offset(0.001)
            .fade_out(0.002)
            .mix;
        let lane = SampleLane {
            id: "drums".into(),
            name: "Drums".into(),
            state: Default::default(),
            regions: vec![
                SampleRegion {
                    id: "a".into(),
                    start: 0.01,
                    duration: 0.02,
                    sample: "kick".into(),
                    mix: mix.clone(),
                },
                SampleRegion {
                    id: "b".into(),
                    start: 0.08,
                    duration: 0.02,
                    sample: "other".into(),
                    mix,
                },
            ],
        };
        let mut project = SampleArrangement {
            timing: Default::default(),
            master_gain_db: None,
            sections: Vec::new(),
            music: None,
            tracks: vec![lane],
        };
        let map = resolve(project.append_to(AudioMap::none()), &media);
        let mut live = AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
        let before = live.render_all().0;
        let positions = project.move_selected(&["a".to_string()].into(), 0.03, 1.);
        live.move_regions(&positions);
        let moved = live.render_all().0;
        let fresh = resolve(project.append_to(AudioMap::none()), &media);
        let mut reopened =
            AudioMixer::new(Some(&fresh), Some(&media), RATE, 0..RATE, RATE, no_master());
        assert_eq!(moved, reopened.render_all().0);
        assert!(before[600] > 0.4 && moved[600] == 0.);
        assert!(moved[2000] > 0.4 && before[2000] == 0.);
        assert_eq!(&before[3500..], &moved[3500..]);
        project.adjust_selected_gain(&["a".into(), "b".into()].into(), -3.);
        live.set_region_gains(&HashMap::from([("a".into(), -3.), ("b".into(), -3.)]));
        let fresh = resolve(project.append_to(AudioMap::none()), &media);
        let mut reopened =
            AudioMixer::new(Some(&fresh), Some(&media), RATE, 0..RATE, RATE, no_master());
        let quieter = live.render_all().0;
        assert_eq!(quieter, reopened.render_all().0);
        assert!(quieter[2000] < moved[2000]);
        let hits = &mut project.tracks[0].regions;
        hits[0].sample = "other".into();
        hits[0].duration = 0.025;
        hits[0].mix.rate = 0.75;
        hits[0].mix.pan = 0.4;
        hits[0].mix.voice = true;
        hits[1].start = hits[0].start;
        hits[1].mix.duck = Some(Default::default());
        hits[1]
            .mix
            .effects
            .push(crate::Effect::Width { width: 1.5 });
        let edits = hits.iter().map(|r| (r.id.clone(), r.clone())).collect();
        live.update_regions(&edits, Some(&media));
        let fresh = resolve(project.append_to(AudioMap::none()), &media);
        let mut reopened =
            AudioMixer::new(Some(&fresh), Some(&media), RATE, 0..RATE, RATE, no_master());
        assert_eq!(live.render_all(), reopened.render_all());

        // Change post-effect controls, undo them and redo them. Each render must
        // agree sample-for-sample with a cold mixer, including the ducked track.
        let buffer = live.tracks[1].processed.clone().unwrap();
        let initial = project.tracks[0].regions[1].mix.clone();
        for changed in [true, false, true] {
            let hit = &mut project.tracks[0].regions[1];
            hit.mix = initial.clone();
            if changed {
                hit.mix.pan = -0.6;
                hit.mix.fade_in = 0.008;
                hit.mix.fade_out = 0.005;
                hit.mix.fade_curve = crate::FadeCurve::Linear;
            }
            live.update_regions(
                &HashMap::from([(hit.id.clone(), hit.clone())]),
                Some(&media),
            );
            assert!(std::sync::Arc::ptr_eq(
                &buffer,
                live.tracks[1].processed.as_ref().unwrap()
            ));
            let fresh = resolve(project.append_to(AudioMap::none()), &media);
            let mut cold =
                AudioMixer::new(Some(&fresh), Some(&media), RATE, 0..RATE, RATE, no_master());
            assert_eq!(live.render_all(), cold.render_all());
        }
    }

    #[test]
    fn region_audition_applies_region_processing_at_zero_and_leaves_missing_unavailable() {
        let media = Media(HashMap::from([(
            "wave".into(),
            audio(
                (0..24000)
                    .map(|i| ((i as f32) * 0.025).sin() * 0.5)
                    .collect(),
                RATE as u32,
            ),
        )]));
        let mut region = crate::SampleRegion {
            id: "test".into(),
            start: 43.01,
            duration: 0.125,
            sample: "wave".into(),
            mix: Default::default(),
        };
        region.mix.offset = 0.045;
        region.mix.rate = 1.5;
        region.mix.gain_db = -6.;
        region.mix.pan = -0.4;
        region.mix.fade_out = 0.02;
        let frames = (region.duration * RATE as f64).round() as usize;
        let audition = AudioMixer::audition_region(&region, &media, RATE).unwrap();
        assert_eq!(audition.0.len(), frames);
        assert!(audition.0.iter().any(|v| v.abs() > 0.05));
        assert_ne!(audition.0, audition.1);
        region.start = 0.;
        let song = crate::SampleArrangement {
            timing: Default::default(),
            master_gain_db: None,
            tracks: vec![crate::SampleLane {
                id: "t".into(),
                name: "T".into(),
                regions: vec![region.clone()],
                state: Default::default(),
            }],
            ..Default::default()
        };
        let map = resolve(song.append_to(AudioMap::none()), &media);
        let mut mixer = AudioMixer::new(
            Some(&map),
            Some(&media),
            RATE,
            0..frames,
            frames,
            AudioMixOptions {
                limiter: None,
                ..Default::default()
            },
        );
        assert_eq!(audition, mixer.render_all());
        region.sample = "missing".into();
        assert!(AudioMixer::audition_region(&region, &media, RATE).is_none());
    }
    #[test]
    fn missing_region_repair_and_undo_update_the_live_mix() {
        use crate::{SampleArrangement, SampleLane, SampleRegion};
        let media = Media(HashMap::from([(
            "good".into(),
            audio(vec![0.25; 1200], RATE as u32),
        )]));
        let mut region = SampleRegion {
            id: "hit".into(),
            start: 0.,
            duration: 0.025,
            sample: "offline".into(),
            mix: Default::default(),
        };
        let project = SampleArrangement {
            timing: Default::default(),
            master_gain_db: None,
            tracks: vec![SampleLane {
                id: "track".into(),
                name: "Track".into(),
                state: Default::default(),
                regions: vec![region.clone()],
            }],
            ..Default::default()
        };
        let map = resolve(project.append_to(AudioMap::none()), &media);
        let mut mixer = AudioMixer::new(Some(&map), Some(&media), RATE, 0..1200, 1200, no_master());
        assert!(mixer.render_all().0.iter().all(|v| *v == 0.));
        for (key, audible) in [("good", true), ("offline", false), ("good", true)] {
            region.sample = key.into();
            mixer.update_regions(
                &HashMap::from([(region.id.clone(), region.clone())]),
                Some(&media),
            );
            assert_eq!(mixer.render_all().0.iter().any(|v| v.abs() > 0.01), audible);
        }
    }

    #[test]
    fn region_meter_reports_processed_peaks_without_changing_output() {
        let media = Media(HashMap::from([(
            "pulse".into(),
            audio(vec![0.8; 1024], RATE as u32),
        )]));
        let mut t =
            AudioTrack::new("pulse", Second(0.)..ExactSecond(48. / RATE as f64)).gain_db(-6.);
        t.region_id = Some("pluck");
        let map = resolve(AudioMap::from([t]), &media);
        let make = || AudioMixer::new(Some(&map), Some(&media), RATE, 0..48, 48, no_master());
        let mut live = make();
        let expected = make().render_all();
        let (mut l, mut r) = (vec![0.; 48], vec![0.; 48]);
        let mut peaks = vec![];
        live.render_with_region_peaks(0, &mut l, &mut r, |id, a, b, v| {
            peaks.push((id.to_owned(), a, b, v))
        });
        assert_eq!(
            peaks,
            vec![("pluck".into(), 0, 48, l.iter().copied().fold(0., f32::max))]
        );
        assert_eq!((l.clone(), r.clone()), expected);
        live.set_muted_regions(&["pluck".into()].into());
        live.render_with_region_peaks(0, &mut l, &mut r, |_, _, _, _| {
            panic!("silent placement excited a string")
        });
    }

    #[test]
    fn reverse_reads_only_the_placed_interval_before_effects_and_obeys_track_mute() {
        let media = Media(HashMap::from([(
            "ramp".into(),
            audio((0..1024).map(|i| i as f32 / 1024.).collect(), RATE as u32),
        )]));
        for speed in [1., 1.5] {
            for effects in [vec![], vec![crate::Effect::Width { width: 0. }]] {
                let make = |reverse| {
                    let mut t = AudioTrack::new("ramp", Second(0.)..ExactSecond(48. / RATE as f64))
                        .offset(8. / RATE as f32)
                        .rate(speed);
                    t.region_id = Some("hit");
                    t.mix.reverse = reverse;
                    t.mix.effects = effects.clone();
                    resolve(AudioMap::from([t]), &media)
                };
                let forward = make(false);
                let reverse = make(true);
                let mixer =
                    |map| AudioMixer::new(Some(map), Some(&media), RATE, 0..48, 48, no_master());
                let (mut expected, _) = mixer(&forward).render_all();
                expected.reverse();
                let mut live = mixer(&reverse);
                assert_eq!(live.render_all().0, expected);
                assert!(
                    live.active_tracks_at(0)[0].file_seconds
                        > live.active_tracks_at(47)[0].file_seconds
                );
                live.set_muted_regions(&["hit".into()].into());
                assert_eq!(live.render_all().0, vec![0.; 48]);
                live.set_muted_regions(&Default::default());
                assert_eq!(live.render_all().0, expected);
            }
        }
    }
    #[test]
    fn individual_mutes_survive_track_gating_and_update_voice_ducking_live() {
        use crate::{SampleArrangement, SampleLane, SampleRegion};
        let media = Media(HashMap::from([(
            "sound".into(),
            audio(vec![0.25; RATE], RATE as u32),
        )]));
        let region = |id: &str| SampleRegion {
            id: id.into(),
            start: 0.,
            duration: 0.2,
            sample: "sound".into(),
            mix: Default::default(),
        };
        let mut voice = region("voice");
        voice.mix.voice = true;
        let mut bed = region("bed");
        bed.mix.duck = Some(Default::default());
        let mut project = SampleArrangement {
            timing: Default::default(),
            master_gain_db: None,
            tracks: vec![SampleLane {
                id: "track".into(),
                name: "Track".into(),
                state: Default::default(),
                regions: vec![voice, bed],
            }],
            ..Default::default()
        };
        let map = resolve(project.append_to(AudioMap::none()), &media);
        let mixer =
            |m| AudioMixer::new(Some(m), Some(&media), RATE, 0..RATE / 5, RATE, no_master());
        let mut live = mixer(&map);
        for (mute_track, mute_voice) in [
            (false, true),
            (true, true),
            (false, true),
            (true, false),
            (false, false),
        ] {
            let t = &mut project.tracks[0];
            t.state.muted = mute_track;
            t.regions[0].mix.muted = mute_voice;
            live.update_regions(
                &[(String::from("voice"), t.regions[0].clone())].into(),
                Some(&media),
            );
            live.set_muted_regions(&project.muted_regions());
            let samples = live.render_all();
            let saved = resolve(project.append_to(AudioMap::none()), &media);
            assert_eq!(
                samples,
                AudioMixer::new(
                    Some(&saved),
                    Some(&media),
                    RATE,
                    0..RATE / 5,
                    RATE,
                    no_master()
                )
                .render_all()
            );
            assert_eq!(
                live.active_tracks_at(100).len(),
                if mute_track {
                    0
                } else if mute_voice {
                    1
                } else {
                    2
                }
            );
            if mute_track {
                assert_eq!(samples.0[100], 0.);
            } else if mute_voice {
                assert_eq!(samples.0[100], 0.25);
            } else {
                assert!(samples.0[100] > 0.25 && samples.0[100] < 0.5);
            }
        }
    }
    #[test]
    fn track_solo_mute_and_lock_preserve_regions_and_live_export_parity() {
        use crate::{SampleArrangement, SampleLane, SampleRegion};
        let media = Media(HashMap::from([(
            "sample".into(),
            audio(vec![0.25; 1200], RATE as u32),
        )]));
        let lane = |id: &str| SampleLane {
            id: id.into(),
            name: id.into(),
            state: Default::default(),
            regions: vec![SampleRegion {
                id: id.into(),
                start: 0.,
                duration: 0.02,
                sample: "sample".into(),
                mix: Default::default(),
            }],
        };
        let mut project = SampleArrangement {
            timing: Default::default(),
            master_gain_db: None,
            sections: Vec::new(),
            music: None,
            tracks: vec![lane("a"), lane("b")],
        };
        let map = resolve(project.append_to(AudioMap::none()), &media);
        let mut live = AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
        for (solo_a, solo_b, mute_a, expected) in [
            (false, false, false, 0.5),
            (true, false, false, 0.25),
            (true, true, false, 0.5),
            (true, false, true, 0.),
            (false, false, true, 0.25),
        ] {
            project.tracks[0].state.solo = solo_a;
            project.tracks[1].state.solo = solo_b;
            project.tracks[0].state.muted = mute_a;
            live.set_muted_regions(&project.muted_regions());
            let map = resolve(project.append_to(AudioMap::none()), &media);
            let mut reopened =
                AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
            let pcm = live.render_all();
            assert_eq!(pcm.0[100], expected);
            assert_eq!(pcm, reopened.render_all());
        }
        project.tracks[1].state.locked = true;
        assert!(
            project
                .move_selected_across(&["a".into()].into(), 0.1, 1., 1)
                .is_empty()
        );
        let both = ["a".into(), "b".into()].into();
        assert!(project.move_selected(&both, 0.1, 1.).is_empty());
        assert!(project.adjust_selected_gain(&both, -1.).is_empty());
        assert_eq!(project.tracks[0].regions[0].mix.gain_db, 0.);
    }

    #[test]
    fn short_sounds_start_at_their_exact_sample() {
        // A click of 1000 samples at 0.51s: not frame aligned and in the middle of a 1024
        // sample encoder block. The old mixer dropped its beginning.
        let media = Media(HashMap::from([(
            "click".into(),
            audio(vec![0.5; 1000], RATE as u32),
        )]));
        let map = resolve(AudioMap::from([("click", Second(0.51)..Eof)]), &media);
        let start = (0.51 * RATE as f64).round() as usize;
        assert_eq!(map.tracks()[0].range.start.as_usize(), start);

        let mut mixer = AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
        let (left, right) = mixer.render_all();
        assert_eq!(left[start - 1], 0.);
        assert_eq!(left[start], 0.5);
        assert_eq!(right[start + 999], 0.5);
        assert_eq!(left[start + 1000], 0.);
        assert_eq!(left.iter().filter(|s| **s != 0.).count(), 1000);
    }

    #[test]
    fn overlapping_tracks_sum_linearly_and_the_limiter_catches_peaks() {
        let media = Media(HashMap::from([
            ("a".into(), audio(vec![0.6; RATE], RATE as u32)),
            ("b".into(), audio(vec![0.3; RATE], RATE as u32)),
        ]));
        let map = resolve(
            AudioMap::from([("a", Second(0.)..Eof), ("b", Second(0.)..Eof)]),
            &media,
        );

        let mut mixer = AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
        let (left, _) = mixer.render_all();
        assert!((left[100] - 0.9).abs() < 1e-6, "{}", left[100]);

        let loud = Media(HashMap::from([
            ("a".into(), audio(vec![0.9; RATE], RATE as u32)),
            ("b".into(), audio(vec![0.9; RATE], RATE as u32)),
        ]));
        let mut limited = AudioMixer::new(
            Some(&map),
            Some(&loud),
            RATE,
            0..RATE,
            RATE,
            AudioMixOptions::default(),
        );
        let (left, _) = limited.render_all();
        let ceiling = db_to_gain(-1.);
        assert!(left.iter().all(|s| s.abs() <= ceiling + 1e-6));
        assert!((left[RATE / 2] - ceiling).abs() < 1e-3);
    }

    #[test]
    fn gain_pan_fades_and_offset() {
        let ramp: Vec<f32> = (0..RATE).map(|i| i as f32 / RATE as f32).collect();
        let media = Media(HashMap::from([("ramp".into(), audio(ramp, RATE as u32))]));
        let map = resolve(
            AudioMap::from([AudioTrack::new("ramp", Second(0.)..Second(0.5))
                .offset(0.25)
                .gain_db(-6.0206)
                .pan(1.)]),
            &media,
        );
        let mut mixer = AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
        let (left, right) = mixer.render_all();

        // Offset: the first output sample is the file at 0.25s, at half the level.
        assert!((right[0] - 0.125).abs() < 1e-3, "{}", right[0]);
        // Hard right: nothing on the left.
        assert!(left.iter().all(|s| s.abs() < 1e-6));
        // Range end: silent after 0.5s.
        assert_eq!(right[RATE / 2 + 1], 0.);

        let media = Media(HashMap::from([(
            "tone".into(),
            audio(vec![1.; RATE], RATE as u32),
        )]));
        let map = resolve(
            AudioMap::from([AudioTrack::new("tone", Second(0.)..Eof)
                .fade_in(0.5)
                .fade_curve(crate::FadeCurve::Linear)]),
            &media,
        );
        let mut mixer = AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
        let (left, _) = mixer.render_all();
        assert!((left[RATE / 4] - 0.5).abs() < 1e-3);
        assert_eq!(left[RATE - 1], 1.);
    }

    #[test]
    fn ducking_follows_voice_ranges() {
        let media = Media(HashMap::from([
            ("music".into(), audio(vec![0.5; 4 * RATE], RATE as u32)),
            ("voice".into(), audio(vec![0.; RATE], RATE as u32)),
        ]));
        let map = resolve(
            AudioMap::from([
                AudioTrack::new("music", Second(0.)..Eof).duck_under_voice(),
                AudioTrack::new("voice", Second(1.)..Eof).voice(),
            ]),
            &media,
        );
        let mut mixer = AudioMixer::new(
            Some(&map),
            Some(&media),
            RATE,
            0..4 * RATE,
            4 * RATE,
            no_master(),
        );
        let (left, _) = mixer.render_all();

        assert!((left[RATE / 4] - 0.5).abs() < 1e-6, "before the attack");
        let ducked = 0.5 * db_to_gain(-12.);
        assert!(
            (left[RATE + RATE / 2] - ducked).abs() < 1e-4,
            "during the voice"
        );
        assert!(
            left[RATE - RATE / 10] < 0.5 && left[RATE - RATE / 10] > ducked,
            "attack"
        );
        // Voice ends at 2s, hold 0.3s, release 0.8s: back to full level at 3.1s.
        assert!(
            left[2 * RATE + RATE / 2] > ducked && left[2 * RATE + RATE / 2] < 0.5,
            "release"
        );
        assert!((left[3 * RATE + RATE / 5] - 0.5).abs() < 1e-6, "released");
    }

    #[test]
    fn resampling_keeps_a_tone_at_its_frequency_and_level() {
        let source_rate = 48000.;
        let tone: Vec<f32> = (0..48000)
            .map(|i| (2. * std::f64::consts::PI * 1000. * f64::from(i) / source_rate).sin() as f32)
            .collect();
        let media = Media(HashMap::from([("tone".into(), audio(tone, 48000))]));
        let map = resolve(AudioMap::from([("tone", Second(0.)..Eof)]), &media);
        let mut mixer = AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
        let (left, _) = mixer.render_all();

        for i in [1000usize, 20000, 40000] {
            let expected =
                (2. * std::f64::consts::PI * 1000. * i as f64 / RATE as f64).sin() as f32;
            assert!(
                (left[i] - expected).abs() < 2e-3,
                "{i}: {} vs {expected}",
                left[i]
            );
        }
    }

    #[test]
    fn maps_resolved_at_another_rate_are_rescaled() {
        let media = Media(HashMap::from([(
            "click".into(),
            audio(vec![0.5; 100], RATE as u32),
        )]));
        // Resolved at 44.1 kHz, mixed at 48 kHz: the click still starts at 0.5s.
        let map = resolve(AudioMap::from([("click", Second(0.5)..Eof)]), &media);
        let mut mixer = AudioMixer::new_rescaled(
            Some(&map),
            RATE,
            Some(&media),
            48000,
            0..48000,
            48000,
            no_master(),
        );
        let (left, _) = mixer.render_all();
        assert_eq!(left[23999], 0.);
        assert!(left[24000] > 0.4);
    }

    #[test]
    fn range_renders_start_in_the_middle_of_a_track() {
        let ramp: Vec<f32> = (0..RATE).map(|i| i as f32 / RATE as f32).collect();
        let media = Media(HashMap::from([("ramp".into(), audio(ramp, RATE as u32))]));
        let map = resolve(AudioMap::from([("ramp", Second(0.)..Eof)]), &media);
        let mut mixer = AudioMixer::new(
            Some(&map),
            Some(&media),
            RATE,
            RATE / 2..RATE,
            RATE,
            no_master(),
        );
        let (left, _) = mixer.render_all();
        assert_eq!(left.len(), RATE / 2);
        assert!((left[0] - 0.5).abs() < 1e-4);
    }

    /// FNV-1a over the bits of both channels.
    fn fingerprint(left: &[f32], right: &[f32]) -> u64 {
        left.iter()
            .chain(right)
            .fold(0xcbf2_9ce4_8422_2325, |hash, s| {
                (hash ^ u64::from(s.to_bits())).wrapping_mul(0x0100_0000_01b3)
            })
    }

    // libm `sin`, `exp` and `powf` can differ in the last bit on other platforms.
    #[test]
    #[cfg_attr(
        not(all(target_os = "linux", target_arch = "x86_64")),
        ignore = "the fingerprint is from x86_64 Linux"
    )]
    fn tracks_without_effects_mix_bit_identical_to_before_effects() {
        // The fingerprint is from the mixer before effects existed. The mix has resampling,
        // a stereo file, an offset, pan, fades, ducking, the limiter and a range render.
        let tone = |frequency: f64, rate: u32, seconds: f64| -> Vec<f32> {
            (0..(seconds * f64::from(rate)) as usize)
                .map(|i| {
                    (0.8 * (std::f64::consts::TAU * frequency * i as f64 / f64::from(rate)).sin())
                        as f32
                })
                .collect()
        };
        let stereo = AudioData::Preloaded(crate::media::PreloadedAudioData {
            samples: Cow::Owned(tone(220., 48000, 3.)),
            sample_rate: 48000,
            right: Some(Cow::Owned(tone(330., 48000, 3.))),
        });
        let media = Media(HashMap::from([
            ("music".into(), stereo),
            (
                "voice".into(),
                audio(tone(440., RATE as u32, 1.5), RATE as u32),
            ),
            ("hit".into(), audio(tone(90., 22050, 0.5), 22050)),
        ]));
        let map = resolve(
            AudioMap::from([
                AudioTrack::new("music", Second(0.)..Eof)
                    .offset(0.3)
                    .gain_db(-3.)
                    .fade_out(0.7)
                    .duck_under_voice(),
                AudioTrack::new("voice", Second(0.6)..Eof).voice().pan(-0.3),
                AudioTrack::new("hit", Second(1.234)..Second(1.6))
                    .fade_in(0.05)
                    .fade_curve(crate::FadeCurve::Exponential),
            ]),
            &media,
        );
        let mut mixer = AudioMixer::new(
            Some(&map),
            Some(&media),
            RATE,
            RATE / 3..3 * RATE,
            3 * RATE,
            AudioMixOptions::default(),
        );
        let (left, right) = mixer.render_all();
        assert_eq!(fingerprint(&left, &right), 9_847_675_520_623_648_258);
    }

    fn sine(frequency: f64, amplitude: f32, rate: usize, seconds: f64) -> Vec<f32> {
        (0..(seconds * rate as f64) as usize)
            .map(|i| {
                amplitude
                    * (std::f64::consts::TAU * frequency * i as f64 / rate as f64).sin() as f32
            })
            .collect()
    }

    #[test]
    fn normalize_lufs_reaches_the_target_after_the_effects_before_it() {
        let low = sine(60., 0.3, RATE, 4.);
        let mixed: Vec<f32> = sine(1000., 0.02, RATE, 4.)
            .iter()
            .zip(&low)
            .map(|(a, b)| a + b)
            .collect();
        let media = Media(HashMap::from([("take".into(), audio(mixed, RATE as u32))]));
        let measure = |track: AudioTrack| {
            let map = resolve(AudioMap::from([track]), &media);
            let mut mixer = AudioMixer::new(
                Some(&map),
                Some(&media),
                RATE,
                0..4 * RATE,
                4 * RATE,
                no_master(),
            );
            let (left, right) = mixer.render_all();
            crate::LoudnessAnalysis::new(&left, &right, RATE).integrated(0..left.len())
        };

        let take = || AudioTrack::new("take", Second(0.)..Eof);
        let lufs = measure(take().highpass(200.).normalize_lufs(-16.));
        assert!((lufs + 16.).abs() < 0.3, "{lufs}");
        let lufs = measure(take().normalize_lufs(-23.).gain_db(-2.));
        assert!((lufs + 25.).abs() < 0.3, "{lufs}");
    }

    #[test]
    fn rate_changes_pitch_and_length_together() {
        let media = Media(HashMap::from([(
            "tone".into(),
            audio(sine(1000., 0.5, 48000, 0.5), 48000),
        )]));
        let map = resolve(
            AudioMap::from([AudioTrack::new("tone", Second(0.)..Eof).rate(0.5)]),
            &media,
        );
        assert_eq!(map.tracks()[0].range.end.as_usize(), RATE);

        let mut mixer = AudioMixer::new(
            Some(&map),
            Some(&media),
            RATE,
            0..2 * RATE,
            2 * RATE,
            no_master(),
        );
        let (left, _) = mixer.render_all();
        let audible = left.iter().rposition(|s| s.abs() > 1e-3).unwrap_or(0);
        assert!(audible.abs_diff(RATE) < RATE / 100, "{audible}");
        // 500 Hz: 1000 sign changes in the second that plays.
        let crossings = left[..RATE]
            .windows(2)
            .filter(|w| (w[0] < 0.) != (w[1] < 0.))
            .count();
        assert!(crossings.abs_diff(1000) <= 2, "{crossings}");
    }

    #[test]
    fn effects_render_the_same_in_a_range_render() {
        let media = Media(HashMap::from([(
            "tone".into(),
            audio(sine(300., 0.8, 48000, 2.), 48000),
        )]));
        let map = resolve(
            AudioMap::from([AudioTrack::new("tone", Second(0.1)..Eof)
                .rate(1.5)
                .compress(crate::Compressor::default())
                .width(1.)
                .pan(0.4)]),
            &media,
        );
        let mut full = AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
        let (left, right) = full.render_all();
        assert_ne!(left, right, "width makes the mono file stereo");
        let mut part = AudioMixer::new(
            Some(&map),
            Some(&media),
            RATE,
            RATE / 2..RATE,
            RATE,
            no_master(),
        );
        let (part_left, part_right) = part.render_all();
        assert_eq!(part_left, left[RATE / 2..]);
        assert_eq!(part_right, right[RATE / 2..]);
    }
}
