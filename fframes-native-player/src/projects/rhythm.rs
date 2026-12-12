//! Tempo-independent, mono energy profiles. Spectra are accumulated only on the whole-file pass.
pub(super) mod feel;
use super::{
    FileStamp,
    document::Result,
    library::Source,
    measurements::{SR, Snapshot, check},
};
use fframes::MediaProvider;
use flucoma_rs::fourier::{Stft, WindowType};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
pub const EDGES: [usize; 6] = [0, 60, 160, 500, 4000, SR / 2];
const VERSION: i32 = 1;
const BLOCK: usize = 441;
const N: usize = 1024;
const H: usize = 256;
pub(super) struct Profile {
    pub frames: Vec<[f32; 6]>,
    samples: usize,
}
impl Profile {
    pub(super) fn envelope(&self) -> Vec<u8> {
        let peak = self.frames.iter().map(|f| f[0]).fold(0f32, f32::max);
        if peak > 1e-10 {
            self.frames
                .iter()
                .map(|f| ((f[0] / peak).sqrt() * 255.).round() as u8)
                .collect()
        } else {
            vec![]
        }
    }
    pub(super) fn seconds(&self) -> f64 {
        self.samples as f64 / SR as f64
    }
    pub fn new(x: &[f32]) -> Self {
        let frames = x
            .chunks(BLOCK)
            .map(|s| {
                let mut frame = [0.; 6];
                frame[0] =
                    (s.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / s.len() as f64) as f32;
                frame
            })
            .collect();
        Self {
            frames,
            samples: x.len(),
        }
    }
    pub fn spectrum(&mut self, start: usize, power: &[f64]) {
        let index = ((start + N / 2).min(self.samples - 1)) / BLOCK;
        let mut sums = [0.; 5];
        for (i, &p) in power.iter().enumerate() {
            let hz = i * SR / N;
            let k = EDGES[1..5].partition_point(|e| *e <= hz);
            sums[k] += p;
        }
        for (out, p) in self.frames[index][1..].iter_mut().zip(sums) {
            *out += p as f32
        }
    }
    pub fn finish(&mut self) {
        // Normalize band shares to the exact broadband energy in each interval.
        // The first Hann window is centered just after the first 10 ms bucket.
        if self.frames.len() > 1 {
            let first = self.frames[1];
            self.frames[0][1..].copy_from_slice(&first[1..]);
        }
        for f in &mut self.frames {
            let sum = f[1..].iter().sum::<f32>();
            if sum > 0. {
                let scale = f[0] / sum;
                for v in &mut f[1..] {
                    *v *= scale
                }
            }
        }
    }
    pub fn compute(x: &[f32], stop: &AtomicBool) -> Result<Self> {
        if x.is_empty() || x.iter().any(|a| !a.is_finite()) {
            return Err("Invalid audio".into());
        }
        let mut p = Self::new(x);
        let mut fft = Stft::new(N, N, H, WindowType::Hann)?;
        for i in (0..x.len()).step_by(H) {
            check(stop)?;
            // Stft receives complete independent Hann windows. Zero power adds
            // nothing, even when the neighboring windows overlap this one.
            if x[i..(i + N).min(x.len())].iter().all(|v| *v == 0.) {
                continue;
            }
            let mut buf = [0.; N];
            for (y, v) in buf.iter_mut().zip(&x[i..]) {
                *y = *v as f64
            }
            let mut m = fft.process_frame(&buf).magnitudes();
            for v in &mut m {
                *v *= *v
            }
            p.spectrum(i, &m)
        }
        p.finish();
        Ok(p)
    }
    pub fn from_path(path: &Path, stop: &AtomicBool) -> Result<Self> {
        let x = fframes::media::PreloadedAudioData::decode_raw_file_stereo(
            Some(SR as u32),
            &path.to_owned(),
        )
        .map_err(|e| format!("{e:?}"))?;
        let mut l = x.samples.into_owned();
        if let Some(r) = x.right {
            for (a, b) in l.iter_mut().zip(r.iter()) {
                *a = (*a + *b) * 0.5
            }
        }
        Self::compute(&l, stop)
    }
    fn grid(&self, q: &Grid, bpm: f64, origin: f64) -> Result<Value> {
        let div = q.subdivision.unwrap_or(16);
        if ![4, 8, 12, 16, 24, 32].contains(&div)
            || !(1.0..=1000.).contains(&bpm)
            || !origin.is_finite()
        {
            return Err("Expected 4, 8, 12, 16, 24 or 32 and valid BPM".into());
        }
        let step = 240. / bpm / div as f64;
        let duration = self.samples as f64 / SR as f64;
        let first = (-origin / step + 1e-9).floor();
        let count = (((duration - origin) / step - 1e-9).ceil() - first) as usize;
        let offset = q.offset.unwrap_or(0);
        if offset >= count {
            return Err("Grid offset out of range".into());
        }
        let mut energy = vec![[0f64; 6]; count];
        let mut peak = 0f64;
        for (i, row) in energy.iter_mut().enumerate() {
            let start = ((i as f64 + first) * step + origin).max(0.) * SR as f64;
            let end = (((i + 1) as f64 + first) * step + origin).min(duration) * SR as f64;
            for j in (start as usize / BLOCK)
                ..((end / BLOCK as f64).ceil() as usize).min(self.frames.len())
            {
                let overlap = end.min(((j + 1) * BLOCK) as f64) - start.max((j * BLOCK) as f64);
                for (v, p) in row.iter_mut().zip(self.frames[j]) {
                    *v += p as f64 * overlap / (end - start)
                }
            }
            peak = peak.max(row[0]);
        }
        let end = (offset + 128).min(count);
        let db = |v: f64| (v > 0.).then(|| (100. * v.log10()).round() / 10.);
        let part = &energy[offset..end];
        let mut out = json!({"bpm":bpm,"subdivision":div,"step_seconds":step,"offset":offset,"first_grid_line_seconds":origin+(first+offset as f64)*step,"total_steps":count,"next_offset":(end<count).then_some(end),"rms_dbfs":part.iter().map(|v|db(v[0])).collect::<Vec<_>>(),"accent":part.iter().map(|v|if peak>0.{(100.*(v[0]/peak).sqrt()).round()/100.}else{0.}).collect::<Vec<_>>(),"density":energy.iter().filter(|v|v[0]>0. && v[0]>=peak*0.01).count() as f64/count as f64,"density_threshold_db_relative":-20,"resolution_ms":10});
        out["feel"] = feel::estimate(&self.envelope(), bpm, origin);
        if q.bands {
            out["band_edges_hz"] = json!(EDGES);
            out["bands_dbfs"] = json!(
                part.iter()
                    .map(|v| v[1..].iter().copied().map(db).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            )
        }
        Ok(out)
    }
}
pub fn init(db: &Connection, library: bool) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS rhythm_profiles(library TEXT,path BLOB,stamp TEXT,version INTEGER,samples INTEGER,frames BLOB,PRIMARY KEY(library,path));")?;
    super::matching::rhythm::init(db)?;
    if library {
        db.execute_batch("CREATE TRIGGER IF NOT EXISTS retire_rhythm AFTER DELETE ON records BEGIN DELETE FROM rhythm_profiles WHERE library=OLD.library AND path=CAST(OLD.path AS BLOB); END;")?
    }
    Ok(())
}
pub(super) fn store(
    db: &Connection,
    lib: &str,
    key: &[u8],
    stamp: &str,
    p: &Profile,
) -> rusqlite::Result<()> {
    let bytes = p
        .frames
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect::<Vec<_>>();
    db.execute(
        "INSERT OR REPLACE INTO rhythm_profiles VALUES(?,?,?,?,?,?)",
        params![lib, key, stamp, VERSION, p.samples, bytes],
    )?;
    if !lib.is_empty() {
        super::matching::rhythm::index(db, lib, key, stamp, p)?;
    }
    Ok(())
}
/// Sum linear band energy from a short cached profile, without decoding audio.
pub(super) fn dominant_band(profile: &Profile) -> Option<[usize; 2]> {
    let mut sums = [0f64; 5];
    for frame in &profile.frames {
        for (sum, power) in sums.iter_mut().zip(&frame[1..]) {
            *sum += f64::from(*power);
        }
    }
    let (i, peak) = sums.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    (*peak > 0. && peak.is_finite()).then(|| [EDGES[i], EDGES[i + 1]])
}
pub(super) fn load(db: &Connection, lib: &str, key: &[u8], stamp: &str) -> Option<Profile> {
    let(n,bytes):(usize,Vec<u8>)=db.query_row("SELECT samples,frames FROM rhythm_profiles WHERE library=? AND path=? AND stamp=? AND version=?",params![lib,key,stamp,VERSION],|r|Ok((r.get(0)?,r.get(1)?))).ok()?;
    if n == 0 || n.div_ceil(BLOCK).checked_mul(24)? != bytes.len() {
        return None;
    }
    let frames = bytes
        .chunks_exact(24)
        .map(|b| {
            std::array::from_fn(|i| f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap()))
        })
        .collect();
    Some(Profile { samples: n, frames })
}
pub fn present(db: &Connection, lib: &str, key: &[u8], stamp: &str) -> Result<bool> {
    db.prepare_cached(
        "SELECT 1 FROM rhythm_profiles WHERE library=? AND path=? AND stamp=? AND version=?",
    )
    .and_then(|mut q| {
        q.query_row(params![lib, key, stamp, VERSION], |_| Ok(()))
            .optional()
    })
    .map(|v| v.is_some())
    .map_err(|e| e.to_string())
}
pub fn ensure(
    db: &Connection,
    lib: &str,
    key: &[u8],
    stamp: &str,
    path: &Path,
    stop: &AtomicBool,
) -> Result<()> {
    if present(db, lib, key, stamp)? {
        if !super::matching::rhythm::indexed(db, lib, key, stamp)?
            && let Some(p) = load(db, lib, key, stamp)
        {
            super::matching::rhythm::index(db, lib, key, stamp, &p).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let valid = || {
        path.canonicalize().ok().as_deref() == Some(path)
            && FileStamp::read(path).is_some_and(|s| json!(s).to_string() == stamp)
    };
    if !valid() {
        return Err("Source changed".into());
    }
    let profile = Profile::from_path(path, stop)?;
    if valid() {
        store(db, lib, key, stamp, &profile).map_err(|e| e.to_string())?
    }
    Ok(())
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Grid {
    pub source: Option<Source>,
    pub track_id: Option<String>,
    pub asset_id: Option<String>,
    pub region_id: Option<String>,
    pub bpm: Option<f64>,
    pub subdivision: Option<u32>,
    pub origin_seconds: Option<f64>,
    pub bands: bool,
    pub offset: Option<usize>,
}
pub(crate) struct Input {
    pub q: Grid,
    pub path: Option<PathBuf>,
    pub render: Option<PathBuf>,
    pub prefs: PathBuf,
    pub name: Option<String>,
    pub origin: Option<Source>,
    pub stamp: Option<String>,
}
impl Input {
    pub fn prepare(
        mut q: Grid,
        w: &super::Workspace,
        doc: &super::document::Document,
        cat: &super::library::Catalog,
    ) -> Result<Self> {
        if q.asset_id.is_some() as u8 + q.region_id.is_some() as u8 + q.source.is_some() as u8 != 1
        {
            return Err("Choose exactly one source, asset_id or region_id".into());
        }
        let a = q
            .asset_id
            .as_ref()
            .map(|id| {
                doc.assets
                    .iter()
                    .find(|a| a.id == *id)
                    .ok_or("Unknown project asset")
            })
            .transpose()?;
        let render = if let Some(a) = a {
            Some(super::document::checked_file(
                w.song()?.path.parent().ok_or("Missing project folder")?,
                a,
            )?)
        } else {
            None
        };
        let origin = q.source.clone().or_else(|| a?.origin.clone());
        let path = if let Some(s) = &q.source {
            Some(cat.indexed_path(s)?)
        } else {
            None
        };
        let mut stamp = None;
        if let Some(s) = &origin
            && let Ok(l) = cat.get(&s.library)
        {
            stamp = l
                .file_stamps
                .as_ref()
                .and_then(|m| m.get(&s.path))
                .map(|x| json!(x).to_string());
            if q.bpm.is_none() {
                let timing = w.rhythm_timing(s);
                q.origin_seconds = q.origin_seconds.or_else(|| timing["origin"].as_f64());
                q.bpm = timing["bpm"]
                    .as_f64()
                    .or_else(|| a.and_then(|asset| asset.loop_bpm))
                    .or_else(|| {
                        w.metadata
                            .get(l, &s.path)
                            .and_then(|r| {
                                r.audio_file_metadata
                                    .as_ref()?
                                    .tags
                                    .get("bpm")?
                                    .trim()
                                    .parse()
                                    .ok()
                            })
                            .or_else(|| {
                                w.enrichment
                                    .get(&s.library, &s.path)?
                                    .values()
                                    .find_map(|f| f.get("bpm")?.trim().parse().ok())
                            })
                    })
                    .or_else(|| super::library_filters::beat_count_bpm(w.metadata.get(l, &s.path)?))
                    .or_else(|| {
                        let seconds = w
                            .metadata
                            .get(l, &s.path)?
                            .audio_file_properties
                            .as_ref()?
                            .duration_seconds?;
                        super::matching::rhythm::loop_tempo(
                            &s.path,
                            seconds,
                            &Value::Null,
                            None,
                            true,
                        )
                        .ok()
                        .map(|x| x.0)
                    });
            }
        }
        q.bpm = q
            .bpm
            .or_else(|| a.and_then(|asset| asset.loop_bpm))
            .or_else(|| doc.arrangement.music.map(|m| m.bpm));
        Ok(Self {
            q,
            path,
            render,
            prefs: w.prefs.clone(),
            name: a.map(|a| a.name.clone()),
            origin,
            stamp,
        })
    }
    pub fn run(self, s: &Snapshot, stop: &AtomicBool) -> Result<Value> {
        let q = &self.q;
        let bank = s.provider();
        let mut hit = false;
        let (p, bpm, origin) = if let Some(id) = &q.region_id {
            let r = s
                .song
                .tracks
                .iter()
                .flat_map(|t| &t.regions)
                .find(|r| r.id == *id)
                .ok_or("Unknown region")?;
            let tempo = s.song.music.ok_or("Set a musical grid first")?.bpm;
            if r.duration > 1800. {
                return Err("Select a shorter region".into());
            }
            let (mut l, right) =
                fframes::AudioMixer::audition_region(r, &bank, SR).ok_or("Missing region media")?;
            for (v, w) in l.iter_mut().zip(right) {
                *v = (*v + w) * 0.5
            }
            l.resize((r.duration * SR as f64).round() as usize, 0.);
            (Profile::compute(&l, stop)?, tempo, -r.start)
        } else {
            let bpm = q
                .bpm
                .ok_or("Supply bpm for this sample, or analyze its placed region")?;
            let cached = (|| {
                if let Some(path) = self.render.as_ref() {
                    let db = Connection::open_with_flags(
                        self.prefs.join("project-render-analysis.sqlite"),
                        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                    )
                    .ok()?;
                    return load(
                        &db,
                        "",
                        path.as_os_str().as_encoded_bytes(),
                        &json!(FileStamp::read(path)?).to_string(),
                    );
                }
                let source = self.origin.as_ref()?;
                if json!(FileStamp::read(self.path.as_ref()?)?).to_string()
                    != *self.stamp.as_ref()?
                {
                    return None;
                }
                let db = Connection::open_with_flags(
                    self.prefs.join("audio-file-analysis.sqlite"),
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                )
                .ok()?;
                load(
                    &db,
                    &source.library,
                    source.path.as_bytes(),
                    self.stamp.as_ref()?,
                )
            })();
            let profile = if let Some(p) = cached {
                hit = true;
                p
            } else if let Some(path) = self
                .path
                .as_ref()
                .or_else(|| self.render.as_ref().filter(|p| p.is_file()))
            {
                // A portable project copy may differ from the library original. Cache
                // that file independently, using the same identity as applied renders.
                let before = FileStamp::read(path);
                let profile = Profile::from_path(path, stop)?;
                if self.render.is_some()
                    && let Some(stamp) = before
                    && FileStamp::read(path).as_ref() == Some(&stamp)
                    && let Ok(db) = Connection::open_with_flags(
                        self.prefs.join("project-render-analysis.sqlite"),
                        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
                    )
                {
                    let _ = store(
                        &db,
                        "",
                        path.as_os_str().as_encoded_bytes(),
                        &json!(stamp).to_string(),
                        &profile,
                    );
                }
                profile
            } else {
                let Some(fframes::AudioData::Preloaded(data)) =
                    bank.resolve_audio(self.name.as_deref().ok_or("Unknown source")?)
                else {
                    return Err("Relink missing media".into());
                };
                let mut x = data.samples.to_vec();
                if let Some(r) = &data.right {
                    for (v, w) in x.iter_mut().zip(r.iter()) {
                        *v = (*v + *w) * 0.5
                    }
                }
                let sr = data.sample_rate as usize;
                if sr != SR {
                    x = (0..(x.len() * SR / sr))
                        .map(|i| {
                            let t = i * sr;
                            let k = t / SR;
                            let f = (t % SR) as f32 / SR as f32;
                            x[k] * (1. - f) + x[(k + 1).min(x.len() - 1)] * f
                        })
                        .collect()
                }
                Profile::compute(&x, stop)?
            };
            (profile, bpm, q.origin_seconds.unwrap_or(0.))
        };
        if origin.abs() > 1e8 {
            return Err("Invalid origin".into());
        }
        let mut out = p.grid(q, bpm, origin)?;
        out["cached"] = json!(hit);
        out["region_id"] = json!(q.region_id);
        out["asset_id"] = json!(q.asset_id);
        out["source"] = json!(q.source);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grid_energy_cache_and_invalidation() {
        let x = (0..8 * SR)
            .map(|i| {
                if i % (SR / 2) < SR / 12 {
                    (i as f32 * std::f32::consts::TAU * 110. / SR as f32).sin() * 0.25
                } else {
                    0.
                }
            })
            .collect::<Vec<_>>();
        let p = Profile::compute(&x, &AtomicBool::new(false)).unwrap();
        let db = Connection::open_in_memory().unwrap();
        init(&db, false).unwrap();
        store(&db, "pack", b"kick", "v1", &p).unwrap();
        assert!(load(&db, "pack", b"kick", "v2").is_none());
        let p = load(&db, "pack", b"kick", "v1").unwrap();
        let q = Grid {
            bands: true,
            ..Default::default()
        };
        let y = p.grid(&q, 120., 0.).unwrap();
        assert_eq!(y["total_steps"], 64);
        assert_eq!(y["feel"]["label"], "unknown");
        for div in [12, 24] {
            let report = p
                .grid(
                    &Grid {
                        subdivision: Some(div),
                        ..Default::default()
                    },
                    120.,
                    0.,
                )
                .unwrap();
            assert_eq!(report["total_steps"], div * 4);
        }
        assert_eq!(y["density"], 0.25);
        assert!(
            y["bands_dbfs"][0][1].as_f64().unwrap()
                > y["bands_dbfs"][0][3].as_f64().unwrap_or(-200.)
        );
        assert_eq!(y["accent"][1], 0.);
        assert!(y["rms_dbfs"][1].is_null());
        assert_eq!(p.grid(&q, 60., 0.).unwrap()["total_steps"], 32);
        assert_eq!(p.grid(&q, 120., 0.0625).unwrap()["total_steps"], 65);
        assert!(Profile::compute(&x, &AtomicBool::new(true)).is_err());
    }
    #[test]
    fn backfill_preserves_records_and_resumes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap().join("hit.wav");
        let x = vec![0.2; 4410];
        std::fs::write(&path, fframes::encode_wav(&x, &x, SR, false)).unwrap();
        let sig = json!(FileStamp::read(&path).unwrap()).to_string();
        let file = dir.path().join("cache.db");
        let db = Connection::open(&file).unwrap();
        db.execute_batch("CREATE TABLE records(library TEXT,path TEXT,data TEXT);INSERT INTO records VALUES('a','hit','old');").unwrap();
        init(&db, true).unwrap();
        let run =
            |db: &Connection, stop| ensure(db, "a", b"hit", &sig, &path, &AtomicBool::new(stop));
        assert!(run(&db, true).is_err());
        drop(db);
        let db = Connection::open(file).unwrap();
        run(&db, false).unwrap();
        run(&db, true).unwrap();
        assert_eq!(load(&db, "a", b"hit", &sig).unwrap().frames.len(), 10);
        assert_eq!(
            db.query_row("SELECT data FROM records", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "old"
        );
        db.execute("DELETE FROM records", []).unwrap();
        assert!(!present(&db, "a", b"hit", &sig).unwrap());
    }
    #[test]
    #[ignore = "Set FFRAMES_RHYTHM_BENCH to a newline-separated fixture list"]
    fn rhythm_benchmark() {
        let files =
            std::fs::read_to_string(std::env::var("FFRAMES_RHYTHM_BENCH").unwrap()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let db = Connection::open(dir.path().join("profiles.sqlite")).unwrap();
        init(&db, false).unwrap();
        let mut elapsed = [0.; 4];
        let mut samples = 0;
        for (i, name) in files.lines().enumerate() {
            let path = Path::new(name);
            for phase in [i % 2, 1 - i % 2, 2, 3] {
                let now = std::time::Instant::now();
                match phase {
                    0 => {
                        super::super::file_analysis::measure(path).unwrap();
                    }
                    1 => {
                        let (_, p) = super::super::file_analysis::measure_profile(path).unwrap();
                        samples += p.samples;
                        store(&db, "fixture", name.as_bytes(), "1", &p).unwrap()
                    }
                    2 => {
                        Profile::from_path(path, &AtomicBool::new(false)).unwrap();
                    }
                    _ => {
                        load(&db, "fixture", name.as_bytes(), "1")
                            .unwrap()
                            .grid(&Grid::default(), 120., 0.)
                            .unwrap();
                    }
                }
                elapsed[phase] += now.elapsed().as_secs_f64();
            }
        }
        println!(
            "{} files, {:.2} audio seconds, baseline / integrated with store / backfill DSP / cached grid {:?} seconds, {} bytes",
            files.lines().count(),
            samples as f64 / SR as f64,
            elapsed,
            dir.path().join("profiles.sqlite").metadata().unwrap().len()
        )
    }
}
