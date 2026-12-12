//! One disposable prediction. The worker never holds the workspace lock and never
//! creates project files. Only an explicit matching request can stage its audio.
use super::*;
use crate::projects::FileStamp;
use std::{
    sync::Weak,
    thread,
    time::{Duration, Instant},
};

const LIFETIME: Duration = Duration::from_secs(30);
const MAX_SOURCES: usize = 4;
const MAX_FRAMES: u64 = 48_000 * 60;

pub(crate) struct NextRoll {
    session: String,
    track: String,
    selected: Vec<(String, String)>,
    catalog: Weak<Catalog>,
    original: Vec<u8>,
    // Dropping the last owner cancels work at the next checkpoint.
    owner: Arc<()>,
    worker: thread::JoinHandle<Option<(PreparedRoll, Watch)>>,
    started: Instant,
}

impl NextRoll {
    pub(crate) fn start(job: RollInput) -> Option<Self> {
        if job
            .selected
            .iter()
            .map(|(_, id)| id)
            .collect::<BTreeSet<_>>()
            .len()
            > MAX_SOURCES
        {
            return None;
        }
        let owner = Arc::new(());
        let token = Arc::downgrade(&owner);
        let session = job.session.clone();
        let track = job.track.clone();
        let selected = job.selected.clone();
        let catalog = Arc::downgrade(&job.catalog);
        let original = job.original.clone();
        let started = Instant::now();
        let worker = thread::Builder::new()
            .name("roll-ahead".into())
            .spawn(move || {
                // A cancelled worker may still be inside a decoder. Don't overlap predictions.
                static SLOT: std::sync::Mutex<()> = std::sync::Mutex::new(());
                let _slot = SLOT.try_lock().ok()?;
                crate::projects::file_metadata::lower_priority();
                let mut watch = Watch::new(&job, token, started)?;
                let prepared = job.prepare_inner(Some(&mut watch)).ok()?;
                watch.valid().then_some((prepared, watch))
            })
            .ok()?;
        Some(Self {
            session,
            track,
            selected,
            catalog,
            original,
            owner,
            worker,
            started,
        })
    }

    pub(crate) fn current(&self, w: &Workspace) -> bool {
        self.started.elapsed() < LIFETIME
            && self.session == w.session
            && self.catalog.ptr_eq(&Arc::downgrade(&w.catalog))
            && w.current.as_ref().is_some_and(|s| s.bytes == self.original)
    }

    // Called on the foreground Roll worker, never the event loop. Reuse in-flight
    // work too. Speculative failures are cache misses, never visible edit failures.
    pub(crate) fn claim(self, job: RollInput) -> document::Result<PreparedRoll> {
        if self.track != job.track
            || self.selected != job.selected
            || !self.catalog.ptr_eq(&Arc::downgrade(&job.catalog))
        {
            drop(self);
            return job.prepare();
        }
        let Self { worker, owner, .. } = self;
        let hit = worker.join().ok().flatten().and_then(|(mut ready, watch)| {
            if ready.session != job.session || ready.original != job.original || !watch.valid() {
                return None;
            }
            watch.stage(&job, &mut ready).ok()?;
            ready.prediction_catalog = Some(Arc::downgrade(&job.catalog));
            ready.result["prepared_ahead"] = json!(true);
            Some(ready)
        });
        drop(owner);
        if let Some(ready) = hit {
            Ok(ready)
        } else {
            job.prepare()
        }
    }
}

pub(super) struct Watch {
    token: Weak<()>,
    started: Instant,
    stamps: BTreeMap<PathBuf, Option<FileStamp>>,
    remaining: u64,
    decoded: Vec<(PathBuf, PathBuf, String, fframes::AudioData<'static>)>,
}

impl Watch {
    fn new(job: &RollInput, token: Weak<()>, started: Instant) -> Option<Self> {
        let mut watch = Self {
            token,
            started,
            stamps: Default::default(),
            remaining: MAX_FRAMES,
            decoded: Vec::new(),
        };
        let pools = &job.doc.pools;
        let t = &job.track;
        let semantic = pools.semantic_roll.get(t);
        let rhythm = pools.rhythm_roll_tracks.contains(t);
        let tags = pools.tag_roll_tracks.contains(t);
        let derived = pools.track_name_roll_tracks.contains(t)
            || semantic
                .is_some_and(|s| s.same_type || s.same_subtype || !s.required_tags.is_empty());
        let clap = semantic.is_some_and(|s| s.amount() > 0);
        // Include WAL files so a background index update invalidates the prediction
        // even before SQLite checkpoints the database.
        for (used, db) in [
            (
                rhythm || pools.character_roll_tracks.contains(t) || derived,
                "audio-file-analysis.sqlite",
            ),
            (rhythm || tags, "audio-file-metadata.sqlite"),
            (derived, "audio-file-derived-tags.sqlite"),
            (clap || derived, "audio-file-embeddings.sqlite"),
        ] {
            if used {
                for suffix in ["", "-wal"] {
                    let path = job.prefs.join(format!("{db}{suffix}"));
                    watch.stamps.insert(path.clone(), FileStamp::read(&path));
                }
            }
        }
        if tags {
            let path = job.prefs.join("library-metadata-sources.json");
            watch.stamps.insert(path.clone(), FileStamp::read(&path));
        }
        for id in job
            .selected
            .iter()
            .map(|(_, id)| id)
            .collect::<BTreeSet<_>>()
        {
            let asset = job.doc.assets.iter().find(|a| &a.id == id)?;
            let path = document::checked_file(&job.root, asset).ok()?;
            watch.record(&path).ok()?;
        }
        Some(watch)
    }
    pub(super) fn record(&mut self, path: &std::path::Path) -> document::Result<()> {
        let stamp = FileStamp::read(path).ok_or("Missing Roll source")?;
        self.stamps.entry(path.to_owned()).or_insert(Some(stamp));
        Ok(())
    }
    pub(super) fn decode(
        &mut self,
        path: PathBuf,
        dest: PathBuf,
        name: String,
    ) -> document::Result<()> {
        let (props, _) = fframes::media::audio_file_metadata::read_audio_file_metadata(&path)?;
        let duration = props.duration_seconds.ok_or("Unknown sample length")?;
        let frames = duration * f64::from(props.sample_rate_hz);
        if !(frames > 0. && frames <= self.remaining as f64) {
            return Err("Roll exceeds prediction budget".into());
        }
        let audio = document::decode(&path)?;
        let fframes::AudioData::Preloaded(data) = &audio else {
            return Err("Cannot preload sample".into());
        };
        self.remaining = self
            .remaining
            .checked_sub(data.samples.len() as u64)
            .ok_or("Roll exceeds prediction budget")?;
        self.decoded.push((path, dest, name, audio));
        Ok(())
    }
    fn valid(&self) -> bool {
        self.token.strong_count() > 0
            && self.started.elapsed() < LIFETIME
            && self
                .stamps
                .iter()
                .all(|(p, stamp)| FileStamp::read(p) == *stamp)
    }
    fn stage(mut self, job: &RollInput, ready: &mut PreparedRoll) -> document::Result<()> {
        let samples = job.root.join("Samples");
        if samples.canonicalize().ok().as_ref() != Some(&samples) {
            return Err("Invalid Samples folder".into());
        }
        for src in &ready.chosen {
            let path = job.catalog.indexed_path(src)?;
            if !crate::projects::semantic::check_current(&job.catalog, src, &path) {
                return Err("Library file changed".into());
            }
        }
        for (path, dest, name, data) in self.decoded.drain(..) {
            ready
                .staged
                .push((stage_file(&path, &samples)?, dest, name, data));
        }
        if !self.valid() {
            return Err("Stale prediction".into());
        }
        Ok(())
    }
    pub(super) fn has(&self, name: &str) -> bool {
        self.decoded.iter().any(|(_, _, key, _)| key == name)
    }
    pub(super) fn cancellation(&self) -> impl Fn() -> bool + use<> {
        let token = self.token.clone();
        let started = self.started;
        move || token.strong_count() == 0 || started.elapsed() >= LIFETIME
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prediction_is_read_only_single_use_and_revalidated() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let pack = root.join("Pack");
        fs::create_dir(&pack).unwrap();
        let write = |path: PathBuf, len| {
            let x = vec![0.1; len];
            fs::write(path, fframes::encode_wav(&x, &x, 44100, false)).unwrap();
        };
        write(root.join("start.wav"), 2000);
        for name in ["one.wav", "two.wav"] {
            write(pack.join(name), if name == "one.wav" { 4000 } else { 4500 });
        }
        let mut w = Workspace::new(root.join("prefs")).unwrap();
        w.open(document::new_project(&root.join("Song")).unwrap())
            .unwrap();
        let library = w.register_library(&pack).unwrap();
        w.set_pool(
            None,
            Some(vec![Source {
                library,
                path: String::new(),
            }]),
        )
        .unwrap();
        let track = w.song().unwrap().doc.arrangement.tracks[0].id.clone();
        let asset = w.import(&root.join("start.wav"), None).unwrap();
        w.place(&asset, &track, 0.).unwrap();
        let input = |w: &Workspace| w.roll_input(&track, true, &[]).unwrap();
        let predict = |w: &Workspace| {
            let next = NextRoll::start(input(w)).unwrap();
            while !next.worker.is_finished() {
                assert!(next.started.elapsed() < Duration::from_secs(5));
                thread::sleep(Duration::from_millis(5));
            }
            next
        };
        let snapshot = || {
            (
                fs::read(root.join("Song/Project.json")).unwrap(),
                fs::read_dir(root.join("Song/Samples")).unwrap().count(),
            )
        };
        let before = snapshot();
        let undo = w.undo.len();
        let next = predict(&w);
        assert_eq!(snapshot(), before);
        assert_eq!(w.undo.len(), undo);
        let ready = next.claim(input(&w)).unwrap();
        assert_eq!(ready.result["prepared_ahead"], true);
        w.finish_roll(ready).unwrap();
        assert_eq!(w.undo.len(), undo + 1);
        let next = predict(&w);
        let ready = next.claim(input(&w)).unwrap();
        assert_eq!(ready.result["prepared_ahead"], true);
        Arc::make_mut(&mut w.catalog);
        assert!(w.finish_roll(ready).is_err());
        let next = predict(&w);
        for name in ["one.wav", "two.wav"] {
            write(pack.join(name), 5000);
        }
        let fresh = next.claim(input(&w)).unwrap();
        assert_ne!(fresh.result["prepared_ahead"], true);
        assert_eq!(w.undo.len(), undo + 1);
    }
}
