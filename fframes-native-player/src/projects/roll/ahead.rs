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

// One shared decode budget and worker, even for a large selection.
const MAX_TRACKS: usize = 128;

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum RollRequest {
    Single(String, bool, Vec<String>),
    Group(Vec<String>, bool),
}

impl RollRequest {
    pub(crate) fn prepare(&self, batch: RollBatch) -> document::Result<PreparedRoll> {
        match self {
            Self::Single(id, entire, regions) => batch.input(id, *entire, regions)?.prepare(),
            Self::Group(ids, skip) => batch.prepare_tracks(ids, *skip),
        }
    }
}

pub(crate) struct NextRoll {
    session: String,
    request: RollRequest,
    skipped: Vec<String>,
    catalog: Weak<Catalog>,
    original: Vec<u8>,
    // Dropping the last owner cancels work at the next checkpoint.
    owner: Arc<()>,
    worker: thread::JoinHandle<Option<(PreparedRoll, Watch)>>,
    started: Instant,
}

impl NextRoll {
    pub(crate) fn start(
        job: RollBatch,
        request: RollRequest,
        result: &serde_json::Value,
    ) -> Option<Self> {
        let mut forecast = request.clone();
        let mut skipped = vec![];
        if let RollRequest::Group(ids, _) = &mut forecast {
            if ids.len() > MAX_TRACKS {
                return None;
            }
            skipped = result["skipped"]
                .as_array()?
                .iter()
                .map(|r| r["track_id"].as_str().map(String::from))
                .collect::<Option<Vec<_>>>()?;
            ids.retain(|id| !skipped.contains(id));
            if ids.is_empty() {
                return None;
            }
        }
        let owner = Arc::new(());
        let token = Arc::downgrade(&owner);
        let session = job.session.clone();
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
                let mut watch = Watch::new(token, started);
                // Any speculative error invalidates the whole prediction.
                let prepared = match forecast {
                    RollRequest::Single(id, entire, regions) => job
                        .input(&id, entire, &regions)
                        .ok()?
                        .prepare_inner(Some(&mut watch)),
                    RollRequest::Group(ids, _) => {
                        job.prepare_tracks_inner(&ids, false, Some(&mut watch))
                    }
                }
                .ok()?;
                watch.valid().then_some((prepared, watch))
            })
            .ok()?;
        Some(Self {
            session,
            request,
            skipped,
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
    pub(crate) fn claim(
        self,
        job: RollBatch,
        request: &RollRequest,
    ) -> document::Result<PreparedRoll> {
        if &self.request != request
            || self.session != job.session
            || self.original != job.original
            || !self.catalog.ptr_eq(&Arc::downgrade(&job.catalog))
        {
            drop(self);
            return request.prepare(job);
        }
        let Self { worker, owner, .. } = self;
        let hit = worker.join().ok().flatten().and_then(|(mut ready, watch)| {
            if ready.session != job.session || ready.original != job.original || !watch.valid() {
                return None;
            }
            // Never cache a failure. If any former skip is now eligible, rebuild
            // in the original order. Otherwise show the current reasons for review.
            let need = Arc::new(std::sync::OnceLock::new());
            if !self.skipped.is_empty() {
                if !matches!(request, RollRequest::Group(_, true)) {
                    return None;
                }
                let mut trial = job.clone();
                trial.missing = need.clone();
                let retry = trial.prepare_tracks(&self.skipped, true).ok()?;
                if !retry.result["tracks"].as_array()?.is_empty() {
                    return None;
                }
                ready.result["skipped"] = retry.result["skipped"].clone();
            }
            watch.stage(&job, &mut ready).ok()?;
            if let Some(n) = need.get() {
                let _ = job.missing.set(n.clone());
            }
            ready.prediction_catalog = Some(Arc::downgrade(&job.catalog));
            ready.result["prepared_ahead"] = json!(true);
            Some(ready)
        });
        drop(owner);
        if let Some(ready) = hit {
            Ok(ready)
        } else {
            request.prepare(job)
        }
    }
}

pub(super) struct Watch {
    token: Weak<()>,
    started: Instant,
    stamps: BTreeMap<PathBuf, Option<FileStamp>>,
    remaining: u64,
    decoded: Vec<(
        PathBuf,
        PathBuf,
        String,
        Option<fframes::AudioData<'static>>,
    )>,
}

impl Watch {
    fn new(token: Weak<()>, started: Instant) -> Self {
        Self {
            token,
            started,
            stamps: Default::default(),
            remaining: MAX_FRAMES,
            decoded: Vec::new(),
        }
    }
    pub(super) fn observe(&mut self, job: &RollInput) -> Option<()> {
        if self.cancellation()() {
            return None;
        }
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
                    self.stamps
                        .entry(path.clone())
                        .or_insert_with(|| FileStamp::read(&path));
                }
            }
        }
        if tags {
            let path = job.prefs.join("library-metadata-sources.json");
            self.stamps
                .entry(path.clone())
                .or_insert_with(|| FileStamp::read(&path));
        }
        let sources = job
            .selected
            .iter()
            .map(|(_, id)| id)
            .collect::<BTreeSet<_>>();
        if sources.len() > MAX_SOURCES {
            return None;
        }
        for id in sources {
            let asset = job.doc.assets.iter().find(|a| &a.id == id)?;
            let path = document::checked_file(&job.root, asset).ok()?;
            self.record(&path).ok()?;
        }
        Some(())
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
        // Beyond the shared PCM budget keep only the validated choice.
        let audio = if self.remaining > 0 {
            let (props, _) = fframes::media::audio_file_metadata::read_audio_file_metadata(&path)?;
            let frames =
                props.duration_seconds.unwrap_or_default() * f64::from(props.sample_rate_hz);
            if frames > 0. && frames <= self.remaining as f64 {
                self.preload(&path)?
            } else {
                None
            }
        } else {
            None
        };
        self.decoded.push((path, dest, name, audio));
        Ok(())
    }
    fn preload(
        &mut self,
        path: &std::path::Path,
    ) -> document::Result<Option<fframes::AudioData<'static>>> {
        let audio = document::decode(path)?;
        let fframes::AudioData::Preloaded(data) = &audio else {
            return Err("Cannot preload sample".into());
        };
        let Some(left) = self.remaining.checked_sub(data.samples.len() as u64) else {
            return Ok(None);
        };
        self.remaining = left;
        Ok(Some(audio))
    }
    fn valid(&self) -> bool {
        self.token.strong_count() > 0
            && self.started.elapsed() < LIFETIME
            && self
                .stamps
                .iter()
                .all(|(p, stamp)| FileStamp::read(p) == *stamp)
    }
    fn stage(mut self, job: &RollBatch, ready: &mut PreparedRoll) -> document::Result<()> {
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
            let tmp = stage_file(&path, &samples)?;
            let a = ready
                .doc
                .assets
                .iter_mut()
                .find(|a| a.name == name)
                .ok_or("Missing Roll asset")?;
            a.roll_sha256 = Some(crate::projects::cleanup::digest(tmp.path())?);
            let audio = match data {
                Some(data) => data,
                None => document::decode(tmp.path())?,
            };
            ready.staged.push((tmp, dest, name, audio));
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
        let input = |w: &Workspace| w.roll_batch().unwrap();
        let request = RollRequest::Single(track.clone(), true, vec![]);
        let predict = |w: &Workspace| {
            let next = NextRoll::start(input(w), request.clone(), &json!({})).unwrap();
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
        let ready = next.claim(input(&w), &request).unwrap();
        assert_eq!(ready.result["prepared_ahead"], true);
        w.finish_roll(ready).unwrap();
        assert_eq!(w.undo.len(), undo + 1);
        let next = predict(&w);
        let ready = next.claim(input(&w), &request).unwrap();
        assert_eq!(ready.result["prepared_ahead"], true);
        Arc::make_mut(&mut w.catalog);
        assert!(w.finish_roll(ready).is_err());
        let second = w.add_audio_tracks(1, None).unwrap().remove(0);
        w.place(&asset, &second, 0.).unwrap();
        let group = RollRequest::Group(vec![track.clone(), second.clone()], true);
        let forecast = |w: &Workspace, skipped: serde_json::Value| {
            let next =
                NextRoll::start(input(w), group.clone(), &json!({"skipped":skipped})).unwrap();
            while !next.worker.is_finished() {
                assert!(next.started.elapsed() < Duration::from_secs(5));
                thread::sleep(Duration::from_millis(5));
            }
            next
        };
        let before = snapshot();
        let revisions = w.undo.len();
        let next = forecast(&w, json!([]));
        assert_eq!(snapshot(), before);
        assert_eq!(w.undo.len(), revisions);
        let ready = next.claim(input(&w), &group).unwrap();
        assert_eq!(ready.result["prepared_ahead"], true);
        assert_eq!(ready.result["tracks"].as_array().unwrap().len(), 2);
        w.finish_roll(ready).unwrap();
        assert_eq!(w.undo.len(), revisions + 1);

        // A previously blocked track can now roll. Discard the partial
        // prediction and prepare both tracks in their requested order.
        let next = forecast(&w, json!([{"track_id":second}]));
        let fresh = next.claim(input(&w), &group).unwrap();
        assert_ne!(fresh.result["prepared_ahead"], true);
        assert_eq!(fresh.result["tracks"].as_array().unwrap().len(), 2);
        drop(fresh);
        let next = forecast(&w, json!([]));
        let reversed = RollRequest::Group(vec![second, track.clone()], true);
        let fresh = next.claim(input(&w), &reversed).unwrap();
        assert_ne!(fresh.result["prepared_ahead"], true);
        drop(fresh);

        let undo = w.undo.len();
        let next = predict(&w);
        for name in ["one.wav", "two.wav"] {
            write(pack.join(name), 5000);
        }
        let fresh = next.claim(input(&w), &request).unwrap();
        assert_ne!(fresh.result["prepared_ahead"], true);
        assert_eq!(w.undo.len(), undo);
    }
}
