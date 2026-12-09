use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use fframes::{
    AudioMixOptions, AudioMixer, AudioTimelineSamples, AudioTimelineUnit, FFramesContext,
    ResolvedAudioMap,
};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// Samples mixed per step, same order of magnitude as an encoder audio frame.
const CHUNK: usize = 1024;

pub(crate) struct AudioOutput {
    // Not `Send` on every platform, lives on the main thread.
    _stream: cpal::Stream,
    shared: Arc<Shared>,
    /// The write end of the sample ring, used by the feeder thread only.
    producer: Mutex<Producer<Sample>>,
    pub(crate) sample_rate: usize,
}

/// A mixed stereo sample, tagged with the playback it was mixed for.
#[derive(Clone, Copy)]
struct Sample {
    left: f32,
    right: f32,
    epoch: u64,
    position: u64,
}

struct Audition {
    left: Vec<f32>,
    right: Option<Vec<f32>>,
    position: f64,
    step: f64,
}
impl Audition {
    fn next(&mut self) -> Option<(f32, f32)> {
        let i = self.position as usize;
        if i >= self.left.len() {
            return None;
        }
        let fraction = (self.position - i as f64) as f32;
        let read = |s: &[f32]| {
            let a = s[i];
            a + (s.get(i + 1).copied().unwrap_or(a) - a) * fraction
        };
        let left = read(&self.left);
        self.position += self.step;
        Some((left, self.right.as_deref().map_or(left, read)))
    }
}
// Published once per device callback. No allocation or locking for the analyzer.
#[derive(Default)]
struct MixBands {
    low: [f32; 2],
    body: [f32; 2],
    envelope: [f32; 3],
}
impl MixBands {
    fn sample(&mut self, l: f32, r: f32, coeff: [f32; 2], energy: &mut [f32; 3]) {
        for (i, v) in [l, r].into_iter().enumerate() {
            self.low[i] += coeff[0] * (v - self.low[i]);
            self.body[i] += coeff[1] * (v - self.body[i]);
            for (sum, band) in
                energy
                    .iter_mut()
                    .zip([self.low[i], self.body[i] - self.low[i], v - self.body[i]])
            {
                *sum += band * band;
            }
        }
    }
    fn finish(&mut self, energy: [f32; 3], frames: usize, hz: f32) -> u64 {
        let decay = (-(frames as f32) / (0.12 * hz)).exp();
        let mut bits = 0;
        for (i, e) in energy.into_iter().enumerate() {
            let rms = (e / (2 * frames.max(1)) as f32).sqrt().min(1.);
            self.envelope[i] = rms.max(self.envelope[i] * decay);
            bits |= ((self.envelope[i] * 65535.).round() as u64) << (16 * i);
        }
        bits
    }
}
type RegionPeakBlock = (u64, Vec<(String, usize, usize, f32)>);
struct Shared {
    strings: AtomicBool,
    consumed_position: AtomicU64,
    peaks: Mutex<std::collections::VecDeque<RegionPeakBlock>>,
    visualize: AtomicBool,
    mix_bands: AtomicU64,
    audition: Mutex<Option<Audition>>,
    audition_active: AtomicBool,
    unfilled_frames: AtomicU64,
    control: Mutex<Control>,
    feeder_wakeup: Condvar,
    prepare_wakeup: Condvar,
    /// Read by the audio callback without a lock. Both change under `control`.
    playing: AtomicBool,
    /// Bumped on every seek. The callback discards samples of earlier epochs.
    epoch: AtomicU64,
    /// A late launch can keep samples from the immediately preceding epoch up to this boundary.
    previous_until: AtomicU64,
    /// How many mixed samples to keep queued (~100ms).
    target_len: usize,
}

#[derive(Clone, Copy)]
struct SampleLaunch {
    boundary: u64,
    destination: u64,
    cycle: Option<(u64, u64)>,
}

struct Control {
    cycle_enabled: bool,
    cycle_samples: Option<(u64, u64)>,
    /// Next position to mix, in samples since the start of the (possibly looped) playback.
    feed_position: u64,
    launch: Option<SampleLaunch>,
    launch_prefetched: bool,
    /// Refill behind stale samples without waiting for the callback to discard them.
    refill: usize,
    shutdown: bool,
    levels: std::collections::HashMap<String, (f32, f32)>,
    master: Option<f32>,
    owners: Option<std::collections::HashMap<String, String>>,
    muted: Option<std::collections::HashSet<String>>,
    swap_serial: u64,
    swaps: std::collections::HashMap<String, (u64, fframes::SampleRegion)>,
    swap_versions: std::collections::HashMap<String, u64>,
    edits: std::collections::HashMap<String, fframes::SampleRegion>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Control> {
        self.control
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn cycle_samples((start, end): (f64, f64), rate: usize) -> (u64, u64) {
    let start = (start * rate as f64).round() as u64;
    let end = (end * rate as f64).round() as u64;
    (start, end.max(start + 1))
}

/// Contiguous song samples up to the earliest launch, wrap, or song end.
fn sample_block(
    position: u64,
    total_samples: u64,
    cycle_enabled: bool,
    cycle_range: Option<(u64, u64)>,
    boundary: Option<u64>,
) -> (u64, usize) {
    let (start, end) = cycle_range
        .filter(|&(a, b)| a < b && a < total_samples)
        .unwrap_or((0, total_samples));
    let end = end.min(total_samples);
    let timeline_sample = if cycle_enabled {
        crate::scheduler::wrap_position(position, start, end)
    } else {
        position
    };
    // End the block at the wrap point, even when it falls inside a device buffer.
    let len = CHUNK
        .min((end - timeline_sample) as usize)
        .min(boundary.map_or(usize::MAX, |b| (b - position) as usize));

    (timeline_sample, len)
}

impl AudioOutput {
    pub(crate) fn new() -> Result<Self, String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no audio output device")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        let sample_rate = config.sample_rate() as usize;
        let channels = config.channels() as usize;
        let sample_format = config.sample_format();
        let target_len = sample_rate / 10;

        let shared = Arc::new(Shared {
            strings: AtomicBool::new(false),
            consumed_position: AtomicU64::new(u64::MAX),
            peaks: Default::default(),
            visualize: AtomicBool::new(false),
            mix_bands: AtomicU64::new(0),
            audition: Mutex::new(None),
            audition_active: AtomicBool::new(false),
            unfilled_frames: AtomicU64::new(0),
            control: Mutex::new(Control {
                cycle_enabled: false,
                cycle_samples: None,
                feed_position: 0,
                launch: None,
                launch_prefetched: false,
                refill: 0,
                shutdown: false,
                levels: Default::default(),
                master: None,
                owners: None,
                muted: None,
                swaps: Default::default(),
                swap_serial: 0,
                swap_versions: Default::default(),
                edits: Default::default(),
            }),
            feeder_wakeup: Condvar::new(),
            prepare_wakeup: Condvar::new(),
            playing: AtomicBool::new(false),
            epoch: AtomicU64::new(0),
            previous_until: AtomicU64::new(0),
            target_len,
        });
        // Room for the samples of the current playback plus the ones of the playback
        // before a seek, which the callback discards.
        let (producer, consumer) = RingBuffer::new(2 * target_len + CHUNK);

        let config = config.config();
        let stream = match sample_format {
            cpal::SampleFormat::F32 => {
                build_stream::<f32>(&device, config, channels, &shared, consumer)
            }
            cpal::SampleFormat::I16 => {
                build_stream::<i16>(&device, config, channels, &shared, consumer)
            }
            cpal::SampleFormat::U16 => {
                build_stream::<u16>(&device, config, channels, &shared, consumer)
            }
            cpal::SampleFormat::I32 => {
                build_stream::<i32>(&device, config, channels, &shared, consumer)
            }
            format => return Err(format!("unsupported sample format {format}")),
        }?;
        stream.play().map_err(|e| e.to_string())?;

        Ok(Self {
            _stream: stream,
            shared,
            producer: Mutex::new(producer),
            sample_rate,
        })
    }

    pub(crate) fn track_string_levels(
        &self,
        on: bool,
        owners: &std::collections::HashMap<String, usize>,
        levels: &mut [f32],
    ) {
        self.shared.strings.store(on, Ordering::Relaxed);
        levels.fill(0.);
        if !on || !self.shared.playing.load(Ordering::Acquire) {
            return;
        }
        let played = self.shared.consumed_position.load(Ordering::Relaxed);
        if played == u64::MAX {
            return;
        }
        let sample = played as usize;
        let epoch = self.shared.epoch.load(Ordering::Acquire);
        let blocks = self.shared.peaks.lock().unwrap();
        for (_, events) in blocks.iter().filter(|(e, _)| *e == epoch) {
            for (id, from, to, peak) in events {
                if *from > sample {
                    continue;
                }
                let age = sample.saturating_sub(*to) as f32 / self.sample_rate as f32;
                if age < 0.15
                    && let Some(v) = owners.get(id).and_then(|i| levels.get_mut(*i))
                {
                    *v = v.max(peak * (-age * 32.).exp());
                }
            }
        }
    }
    pub(crate) fn visualizer_levels(&self, on: bool) -> [f32; 3] {
        self.shared.visualize.store(on, Ordering::Relaxed);
        let v = self.shared.mix_bands.load(Ordering::Relaxed);
        std::array::from_fn(|i| ((v >> (16 * i)) & 65535) as f32 / 65535.)
    }
    /// Restarts the audio at `position` (in frames of the player position space).
    pub(crate) fn reset(
        &self,
        position: f64,
        fps: usize,
        playing: bool,
        cycle_enabled: bool,
        cycle_range: Option<(f64, f64)>,
    ) {
        let mut control = self.shared.lock();
        control.feed_position = (position * self.sample_rate as f64 / fps as f64).round() as u64;
        control.cycle_enabled = cycle_enabled;
        control.cycle_samples = cycle_range.map(|bounds| cycle_samples(bounds, self.sample_rate));
        control.launch = None;
        control.launch_prefetched = false;
        control.refill = self.shared.target_len;
        self.shared.previous_until.store(0, Ordering::Release);
        self.shared.epoch.fetch_add(1, Ordering::AcqRel);
        self.shared.playing.store(playing, Ordering::Release);
        drop(control);
        self.shared.feeder_wakeup.notify_all();
    }

    /// Program the feeder in its monotonic sample coordinates. Only invalidate
    /// prefetched audio if the requested change falls inside that lookahead.
    pub(crate) fn schedule_launch(
        &self,
        now: f64,
        launch: Option<&crate::studio::PendingSectionLaunch>,
        cycle: Option<(f64, f64)>,
        wrapping: bool,
        replacing: bool,
    ) {
        let sample = |s: f64| (s * self.sample_rate as f64).round() as u64;
        let mut c = self.shared.lock();
        let boundary = launch.map_or(u64::MAX, |l| sample(l.deadline));
        let rebase = (replacing && c.launch_prefetched) || (!replacing && c.launch.is_some());
        if rebase || c.feed_position > boundary {
            // Preserve the queued prefix when the new jump falls inside lookahead.
            // A replacement after a prior splice has two coordinate systems, so re-anchor.
            c.refill = self.shared.target_len;
            let cut = if rebase { 0 } else { boundary };
            self.shared.previous_until.store(cut, Ordering::Release);
            c.feed_position = if rebase { sample(now) } else { boundary };
            c.cycle_enabled = wrapping;
            c.cycle_samples = cycle
                .filter(|_| wrapping)
                .map(|r| cycle_samples(r, self.sample_rate));
            self.shared.epoch.fetch_add(1, Ordering::AcqRel);
        }
        c.launch_prefetched = false;
        c.launch = launch.map(|l| SampleLaunch {
            boundary,
            destination: sample(l.destination),
            cycle: cycle
                .filter(|&(_, end)| l.destination < end)
                .map(|r| cycle_samples(r, self.sample_rate)),
        });
        drop(c);
        self.shared.feeder_wakeup.notify_all();
    }

    pub(crate) fn swap_sources(&self, regions: impl Iterator<Item = fframes::SampleRegion>) {
        let mut control = self.shared.lock();
        control.swap_serial += 1;
        let serial = control.swap_serial;
        for r in regions {
            control.edits.remove(&r.id);
            control.swap_versions.insert(r.id.clone(), serial);
            control.swaps.insert(r.id.clone(), (serial, r));
        }
        drop(control);
        self.shared.prepare_wakeup.notify_all();
    }

    pub(crate) fn mix_levels(
        &self,
        levels: impl IntoIterator<Item = (String, (f32, f32))>,
        master: Option<f32>,
    ) {
        let mut c = self.shared.lock();
        c.levels.extend(levels);
        if master.is_some() {
            c.master = master;
        }
        drop(c);
        self.shared.feeder_wakeup.notify_all();
    }

    pub(crate) fn edit_regions(
        &self,
        regions: impl Iterator<Item = fframes::SampleRegion>,
        arrangement: &fframes::SampleArrangement,
    ) {
        let owners = arrangement
            .tracks
            .iter()
            .flat_map(|t| t.regions.iter().map(|r| (r.id.clone(), t.id.clone())))
            .collect();
        let muted = arrangement.muted_regions();
        let mut control = self.shared.lock();
        control.owners = Some(owners);
        control.master = arrangement.master_gain_db;
        control.levels.extend(
            arrangement
                .tracks
                .iter()
                .map(|t| (t.id.clone(), (t.state.gain_db, t.state.pan))),
        );
        control.muted = Some(muted);
        control.swap_serial += 1;
        let serial = control.swap_serial;
        for r in regions {
            if r.mix.timing.pitch_cents.is_some() {
                control.edits.remove(&r.id);
                control.swap_versions.insert(r.id.clone(), serial);
                control.swaps.insert(r.id.clone(), (serial, r));
                self.shared.prepare_wakeup.notify_all();
                continue;
            }
            control.swap_versions.remove(&r.id);
            control.swaps.remove(&r.id);
            control.edits.insert(r.id.clone(), r);
        }
        drop(control);
        self.shared.feeder_wakeup.notify_all();
    }

    pub(crate) fn audition(&self, data: Option<&fframes::media::PreloadedAudioData<'_>>) {
        let next = data.map(|s| Audition {
            left: s.samples.to_vec(),
            right: s.right.as_ref().map(|r| r.to_vec()),
            position: 0.,
            step: s.sample_rate as f64 / self.sample_rate as f64,
        });
        self.replace_audition(next);
    }
    pub(crate) fn audition_region<'m>(
        &self,
        region: &fframes::SampleRegion,
        media: &'m dyn fframes::MediaProvider<'m>,
    ) -> Result<(), String> {
        let (left, right) = AudioMixer::audition_region(region, media, self.sample_rate)
            .ok_or("Region source unavailable")?;
        self.replace_audition(Some(Audition {
            left,
            right: Some(right),
            position: 0.,
            step: 1.,
        }));
        Ok(())
    }
    fn replace_audition(&self, next: Option<Audition>) {
        let mut slot = self
            .shared
            .audition
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.shared
            .audition_active
            .store(next.is_some(), Ordering::Release);
        let old = std::mem::replace(&mut *slot, next);
        drop(slot);
        drop(old);
    }
    pub(crate) fn unfilled_frames(&self) -> u64 {
        self.shared.unfilled_frames.load(Ordering::Relaxed)
    }
    pub(crate) fn audition_active(&self) -> bool {
        self.shared.audition_active.load(Ordering::Acquire)
    }

    pub(crate) fn shutdown(&self) {
        self.shared.lock().shutdown = true;
        self.shared.prepare_wakeup.notify_all();
        self.shared.feeder_wakeup.notify_all();
    }

    /// Mixes audio into the ring until `shutdown`. Runs on a scoped thread.
    pub(crate) fn run_feeder(
        &self,
        ctx: &FFramesContext<'_, '_>,
        audio_map: &ResolvedAudioMap<AudioTimelineSamples>,
        mix_options: AudioMixOptions,
    ) {
        let total_samples =
            AudioTimelineSamples::from_frames(ctx.duration_in_frames, &ctx.time_base)
                .as_usize()
                .max(1) as u64;
        // The same mixer as the encoder: what plays here is what gets rendered.
        let mut mixer = AudioMixer::new(
            Some(audio_map),
            ctx.media_source,
            self.sample_rate,
            0..total_samples as usize,
            total_samples as usize,
            mix_options,
        );
        for file in mixer.missing_files() {
            eprintln!("fframes player: audio \"{file}\" is not in the media provider");
        }
        let mut left = vec![0.; CHUNK];
        let mut right = vec![0.; CHUNK];
        let mut producer = self
            .producer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let capacity = producer.buffer().capacity();

        std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            scope.spawn(move || {
                loop {
                    let jobs = {
                        let mut c = self.shared.lock();
                        while !c.shutdown && c.swaps.is_empty() {
                            c = self
                                .shared
                                .prepare_wakeup
                                .wait(c)
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                        }
                        if c.shutdown {
                            return;
                        }
                        std::mem::take(&mut c.swaps)
                    };
                    let versions: std::collections::HashMap<_, _> =
                        jobs.iter().map(|(id, (v, _))| (id.clone(), *v)).collect();
                    let prepared = AudioMixer::prepare_source_swaps(
                        jobs.into_values().map(|(_, r)| r),
                        ctx.media_source,
                        self.sample_rate,
                        total_samples as usize,
                        mix_options.declick,
                    );
                    if tx.send((versions, prepared)).is_err() {
                        return;
                    }
                }
            });
            let mut waiting = std::collections::HashMap::new();
            let mut versions = std::collections::HashMap::new();
            let mut previous = None;
            loop {
                let (
                    position,
                    cycle_enabled,
                    cycle_range,
                    boundary,
                    epoch,
                    edits,
                    muted,
                    levels,
                    master,
                    owners,
                ) = {
                    let mut control = self.shared.lock();
                    loop {
                        if control.shutdown {
                            return;
                        }
                        if let Some(launch) = control.launch
                            && control.feed_position >= launch.boundary
                        {
                            control.feed_position = launch.destination;
                            control.cycle_samples = launch.cycle;
                            control.cycle_enabled = launch.cycle.is_some();
                            control.launch = None;
                            control.launch_prefetched = true;
                        }
                        let has_more =
                            control.cycle_enabled || control.feed_position < total_samples;
                        let queued = capacity - producer.slots();
                        if self.shared.playing.load(Ordering::Acquire)
                            && has_more
                            && producer.slots() >= CHUNK
                            && (queued < self.shared.target_len || control.refill > 0)
                        {
                            break;
                        }
                        control = self
                            .shared
                            .feeder_wakeup
                            .wait(control)
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                    }
                    (
                        control.feed_position,
                        control.cycle_enabled,
                        control.cycle_samples,
                        control.launch.map(|l| l.boundary),
                        self.shared.epoch.load(Ordering::Acquire),
                        std::mem::take(&mut control.edits),
                        control.muted.take(),
                        std::mem::take(&mut control.levels),
                        control.master.take(),
                        control.owners.take(),
                    )
                };

                for (v, batch) in rx.try_iter() {
                    versions.extend(v);
                    waiting.extend(batch);
                }
                if !waiting.is_empty() {
                    let c = self.shared.lock();
                    waiting.retain(|id, _| {
                        c.swap_versions
                            .get(id)
                            .is_some_and(|v| Some(v) == versions.get(id))
                    });
                }
                if !edits.is_empty() {
                    mixer.update_regions(&edits, ctx.media_source);
                }
                if !levels.is_empty() || master.is_some() || owners.is_some() {
                    mixer.update_mix(
                        &levels
                            .into_iter()
                            .map(|(id, (g, p))| (id, g, p))
                            .collect::<Vec<_>>(),
                        master,
                        owners.as_ref(),
                    );
                }
                if let Some(muted) = muted {
                    mixer.set_muted_regions(&muted);
                }
                let (timeline_sample, len) = sample_block(
                    position,
                    total_samples,
                    cycle_enabled,
                    cycle_range,
                    boundary,
                );

                let continuous = previous == Some((epoch, timeline_sample));
                mixer.install_source_swaps(&mut waiting, timeline_sample as usize, continuous);
                previous = Some((epoch, timeline_sample + len as u64));
                // The mixer keeps limiter state between consecutive chunks and resets it on seeks.
                if self.shared.strings.load(Ordering::Relaxed) {
                    let mut events = Vec::new();
                    mixer.render_with_region_peaks(
                        timeline_sample as usize,
                        &mut left[..len],
                        &mut right[..len],
                        |id, a, b, p| {
                            let base = timeline_sample as usize;
                            events.push((
                                id.to_owned(),
                                position as usize + (a - base),
                                position as usize + (b - base),
                                p,
                            ))
                        },
                    );
                    let mut history = self.shared.peaks.lock().unwrap();
                    if history.len() == 64 {
                        history.pop_front();
                    }
                    history.push_back((epoch, events));
                } else {
                    mixer.render(
                        timeline_sample as usize,
                        &mut left[..len],
                        &mut right[..len],
                    );
                }

                let mut control = self.shared.lock();
                // The wait above leaves at least a chunk of room in the ring.
                if self.shared.epoch.load(Ordering::Acquire) == epoch
                    && control.launch.map(|l| l.boundary) == boundary
                    && let Ok(chunk) = producer.write_chunk_uninit(len)
                {
                    let samples = left[..len].iter().zip(&right[..len]).enumerate().map(
                        |(i, (&left, &right))| Sample {
                            left,
                            right,
                            epoch,
                            position: position + i as u64,
                        },
                    );
                    let count = chunk.fill_from_iter(samples);
                    control.feed_position += count as u64;
                    control.refill = control.refill.saturating_sub(count);
                }
            }
        });
    }
}

fn build_stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    channels: usize,
    shared: &Arc<Shared>,
    mut consumer: Consumer<Sample>,
) -> Result<cpal::Stream, String> {
    let shared = Arc::clone(shared);

    let hz = config.sample_rate as f32;
    let coeff = [180., 2500.].map(|f| 1. - (-std::f32::consts::TAU * f / hz).exp());
    let mut bands = MixBands::default();
    device
        .build_output_stream(
            config,
            // The callback never blocks: it reads the ring and two atomics.
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let epoch = shared.epoch.load(Ordering::Acquire);
                let playing = shared.playing.load(Ordering::Acquire);
                let cut = shared.previous_until.load(Ordering::Acquire);

                let mut audition = shared
                    .audition_active
                    .load(Ordering::Acquire)
                    .then(|| shared.audition.try_lock().ok())
                    .flatten();
                let analyze = playing && shared.visualize.load(Ordering::Relaxed);
                let mut energy = [0.; 3];
                let frames = data.len() / channels;
                let mut unfilled = 0;
                let mut consumed = u64::MAX;
                for frame in data.chunks_mut(channels) {
                    // Samples mixed before the last seek are discarded, also while paused.
                    while consumer.peek().is_ok_and(|sample| {
                        sample.epoch < epoch
                            && !(sample.epoch + 1 == epoch && sample.position < cut)
                    }) {
                        let _ = consumer.pop();
                    }
                    let (left, right) =
                        if playing && consumer.peek().is_ok_and(|s| s.epoch <= epoch) {
                            consumer.pop().map_or((0.0, 0.0), |sample| {
                                consumed = sample.position;
                                (sample.left, sample.right)
                            })
                        } else {
                            unfilled += u64::from(playing);
                            (0.0, 0.0)
                        };
                    if analyze {
                        bands.sample(left, right, coeff, &mut energy);
                    }
                    let (left, right) =
                        if let Some(a) = audition.as_deref_mut().and_then(Option::as_mut) {
                            if let Some((l, r)) = a.next() {
                                ((left + l).clamp(-1., 1.), (right + r).clamp(-1., 1.))
                            } else {
                                shared.audition_active.store(false, Ordering::Release);
                                (left, right)
                            }
                        } else {
                            (left, right)
                        };
                    match frame {
                        [mono] => *mono = T::from_sample(f32::midpoint(left, right)),
                        [l, r, rest @ ..] => {
                            *l = T::from_sample(left);
                            *r = T::from_sample(right);
                            // Surround outputs: stereo on the front pair only.
                            rest.fill(T::from_sample(0.0));
                        }
                        [] => {}
                    }
                }

                shared.consumed_position.store(consumed, Ordering::Relaxed);
                if analyze {
                    shared
                        .mix_bands
                        .store(bands.finish(energy, frames, hz), Ordering::Relaxed);
                } else {
                    bands = Default::default();
                    shared.mix_bands.store(0, Ordering::Relaxed);
                }
                if unfilled > 0 {
                    shared
                        .unfilled_frames
                        .fetch_add(unfilled, Ordering::Relaxed);
                }
                if playing && consumer.slots() < shared.target_len {
                    shared.feeder_wakeup.notify_one();
                }
            },
            |err| eprintln!("fframes player: audio stream error: {err}"),
            None,
        )
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod cycle_tests {
    use super::*;
    #[test]
    fn source_audition_preserves_stereo_and_resamples_at_original_speed() {
        let mut a = Audition {
            left: vec![0., 1.],
            right: Some(vec![1., 0.]),
            step: 0.5,
            position: 0.,
        };
        assert_eq!(a.next(), Some((0., 1.)));
        assert_eq!(a.next(), Some((0.5, 0.5)));
        assert_eq!(a.next(), Some((1., 0.)));
        assert_eq!(a.next(), Some((1., 0.)));
        assert_eq!(a.next(), None);
        a.position = 0.;
        a.right = None;
        assert_eq!(a.next(), Some((0., 0.)));
    }
    #[test]
    fn launch_blocks_end_at_exact_sample_even_across_wraps() {
        let cycle = Some((480, 6480));
        assert_eq!(
            sample_block(6200, 48000, true, cycle, Some(6500)),
            (6200, 280)
        );
        assert_eq!(
            sample_block(6480, 48000, true, cycle, Some(6500)),
            (480, 20)
        );
        assert_eq!(
            sample_block(6200, 48000, true, cycle, Some(6480)),
            (6200, 280)
        );
        assert_eq!(
            sample_block(27204, 48000, false, None, None),
            (27204, CHUNK)
        );
    }
    #[test]
    fn sixteenth_wraps_at_sample_boundaries_inside_device_blocks() {
        let (start, end) = cycle_samples((0.010, 0.135), 48000);
        assert_eq!((start, end), (480, 6480));
        let mut pos = start;
        let mut wraps = 0;
        while wraps < 1000 {
            let sample = crate::scheduler::wrap_position(pos, start, end);
            if sample == start {
                assert_eq!(pos - start, wraps * 6000);
                wraps += 1;
            }
            pos += (end - sample).min(CHUNK as u64);
        }
    }
}

#[cfg(test)]
mod visualizer_tests {
    use super::MixBands;

    #[test]
    fn measures_bands_including_opposite_polarities_and_silence() {
        let hz = 48000.;
        let coeff = [180., 2500.].map(|f| 1. - (-std::f32::consts::TAU * f / hz).exp());
        for (band, frequency) in [65., 750., 6500.].into_iter().enumerate() {
            let mut bands = MixBands::default();
            let mut energy = [0.; 3];
            for i in 0..4800 {
                let x = (std::f32::consts::TAU * frequency * i as f32 / hz).sin();
                bands.sample(x, -x, coeff, &mut energy);
            }
            assert_eq!(
                energy
                    .iter()
                    .enumerate()
                    .max_by(|a, b| a.1.total_cmp(b.1))
                    .unwrap()
                    .0,
                band
            );
            let loud = bands.finish(energy, 4800, hz);
            assert!(loud > 0);
            assert_eq!(bands.finish([0.; 3], 96000, hz), 0);
        }
    }
}
