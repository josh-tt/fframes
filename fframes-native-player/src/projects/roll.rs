//! Choose replacements once per source, stage their files, then publish one document revision.
use super::{
    Workspace, document,
    library::{Catalog, Source, TrackRollSource},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    sync::Arc,
};

pub(crate) struct RollInput {
    session: String,
    original: Vec<u8>,
    doc: document::Document,
    root: PathBuf,
    track: String,
    selected: Vec<(String, String)>,
    catalog: Arc<Catalog>,
    pool_origin: Option<&'static str>,
    exclusions: Vec<Source>,
    scopes: Vec<Source>,
    roll_source: TrackRollSource,
    media: Arc<fframes::ProjectAudioBank>,
}
pub(crate) struct PreparedRoll {
    session: String,
    original: Vec<u8>,
    doc: document::Document,
    scopes: Vec<Source>,
    roll_source: TrackRollSource,
    chosen: Vec<Source>,
    staged: Vec<(
        tempfile::NamedTempFile,
        PathBuf,
        String,
        fframes::AudioData<'static>,
    )>,
    result: Value,
}
impl Workspace {
    pub(crate) fn roll_input(
        &self,
        track: &str,
        entire: bool,
        regions: &[String],
    ) -> document::Result<RollInput> {
        if entire && !regions.is_empty() {
            return Err("Specify either the entire track or explicit region IDs".into());
        }
        if !entire && regions.is_empty() {
            return Err("Select regions on this track first".into());
        }
        let song = self.song()?;
        let lane = song
            .doc
            .arrangement
            .tracks
            .iter()
            .find(|t| t.id == track)
            .ok_or("Unknown track")?;
        if lane.state.locked {
            return Err("Track is locked".into());
        }
        let ids: BTreeSet<_> = regions.iter().collect();
        let selected: Vec<_> = lane
            .regions
            .iter()
            .filter(|r| entire || ids.contains(&r.id))
            .map(|r| (r.id.clone(), r.sample.clone()))
            .collect();
        if !entire && ids.len() != selected.len() {
            return Err("A region does not belong to this track".into());
        }
        if selected.is_empty() {
            return Err("No regions to roll".into());
        }
        let roll_source = self.track_roll_source(track)?;
        let (pool_origin, scopes, approved) = match roll_source {
            TrackRollSource::AssignedPool => {
                let (origin, scopes, approved) = self.resolved(Some(track), None)?;
                (Some(origin), scopes, approved)
            }
            TrackRollSource::OriginalLibraryFolder => (None, &[][..], true),
        };
        if !approved || (roll_source == TrackRollSource::AssignedPool && scopes.is_empty()) {
            return Err("Assign an approved library pool first".into());
        }
        Ok(RollInput {
            session: self.session.clone(),
            original: song.bytes.clone(),
            doc: song.doc.clone(),
            root: song.path.parent().unwrap().to_owned(),
            track: track.into(),
            selected,
            catalog: self.catalog.clone(),
            pool_origin,
            exclusions: self
                .exclusions(Some(track), roll_source != TrackRollSource::AssignedPool)?
                .to_vec(),
            scopes: scopes.to_vec(),
            roll_source,
            media: song.media.clone(),
        })
    }
    pub fn roll(
        &mut self,
        track: &str,
        entire: bool,
        regions: &[String],
    ) -> document::Result<Value> {
        let job = self.roll_input(track, entire, regions)?.prepare()?;
        self.finish_roll(job)
    }
}
impl RollInput {
    pub(crate) fn prepare(self) -> document::Result<PreparedRoll> {
        let Self {
            session,
            original: original_bytes,
            mut doc,
            root,
            track,
            selected,
            catalog,
            pool_origin,
            media,
            exclusions,
            scopes,
            roll_source,
        } = self;
        for s in &scopes {
            let l = catalog.get(&s.library)?;
            if !l.root.join(&s.path).is_dir() {
                return Err("Assigned library folder is offline".into());
            }
        }
        let mut candidates = vec![];
        for l in catalog
            .libraries
            .iter()
            .filter(|_| roll_source == TrackRollSource::AssignedPool)
        {
            for f in &l.files {
                if super::library::included(&scopes, &exclusions, &l.id, f) && catalog.owns(l, f) {
                    candidates.push(Source {
                        library: l.id.clone(),
                        path: f.clone(),
                    })
                }
            }
        }
        let samples = root.join("Samples");
        if samples.canonicalize().ok().as_ref() != Some(&samples) {
            return Err("Missing or invalid project Samples folder".into());
        }
        let mut staged = Vec::new();
        let mut chosen = vec![];
        let mut replacements = BTreeMap::new();
        for old in selected.iter().map(|(_, s)| s).collect::<BTreeSet<_>>() {
            let a = doc
                .assets
                .iter()
                .find(|a| a.id == *old)
                .ok_or("Missing original asset")?;
            let original = fs::read(document::checked_file(&root, a)?)
                .map_err(|e| format!("Original sample unavailable: {e}"))?;
            let siblings;
            let candidates = if roll_source == TrackRollSource::OriginalLibraryFolder {
                let origin = a
                    .origin
                    .as_ref()
                    .ok_or_else(|| format!("{} has no recorded library source folder", a.name))?;
                let library = catalog.get(&origin.library)?;
                let folder = origin
                    .path
                    .rsplit_once('/')
                    .map_or("", |(parent, _)| parent);
                if !super::library::safe(&origin.path) || !catalog.owns(library, &origin.path) {
                    return Err(format!(
                        "Source folder for {} is no longer owned by this library",
                        a.name
                    ));
                }
                let dir = library.root.join(folder);
                if !dir.is_dir() || dir.canonicalize().ok().as_ref() != Some(&dir) {
                    return Err(format!("Source folder for {} is offline or moved", a.name));
                }
                siblings = library
                    .files
                    .iter()
                    .filter(|f| {
                        f.rsplit_once('/').map_or("", |(p, _)| p) == folder
                            && catalog.owns(library, f)
                    })
                    .map(|f| Source {
                        library: library.id.clone(),
                        path: f.clone(),
                    })
                    .collect::<Vec<_>>();
                &siblings
            } else {
                &candidates
            };
            let mut choices = candidates
                .iter()
                .filter(|c| a.origin.as_ref() != Some(*c))
                .collect::<Vec<_>>();
            let (source, path) = loop {
                if choices.is_empty() {
                    return Err(format!("No alternative for {}", a.name));
                }
                let mut rand = [0; 8];
                getrandom::fill(&mut rand).map_err(|e| e.to_string())?;
                let n = (u64::from_le_bytes(rand) % choices.len() as u64) as usize;
                let source = choices.swap_remove(n);
                let Ok(path) = catalog.indexed_path(source) else {
                    continue;
                };
                if fs::metadata(&path).is_ok_and(|m| m.len() == original.len() as u64)
                    && fs::read(&path).is_ok_and(|b| b == original)
                {
                    continue;
                }
                break (source.clone(), path);
            };
            chosen.push(source.clone());
            let reuse = doc.assets.iter().find(|a| {
                a.origin.as_ref() == Some(&source)
                    && (media.get(&a.name).is_some()
                        || staged.iter().any(|(_, _, key, _)| key == &a.name))
                    && a.id != *old
            });
            let new = if let Some(a) = reuse {
                a.id.clone()
            } else {
                let mut a = doc.asset(
                    path.file_name()
                        .unwrap()
                        .to_str()
                        .ok_or("Invalid sample name")?,
                );
                a.origin = Some(source);
                let mut temp = tempfile::Builder::new()
                    .suffix(&format!(".{}", path.extension().unwrap().to_string_lossy()))
                    .tempfile_in(&samples)
                    .map_err(|e| e.to_string())?;
                let mut input = fs::File::open(&path).map_err(|e| e.to_string())?;
                std::io::copy(&mut input, &mut temp).map_err(|e| e.to_string())?;
                temp.as_file().sync_all().map_err(|e| e.to_string())?;
                let data = document::decode(temp.path())?;
                staged.push((temp, root.join(&a.path), a.name.clone(), data));
                let key = a.id.clone();
                doc.assets.push(a);
                key
            };
            replacements.insert(old.clone(), new);
        }
        let ids: BTreeSet<_> = selected.iter().map(|(id, _)| id).collect();
        let mut changes = vec![];
        for r in &mut doc
            .arrangement
            .tracks
            .iter_mut()
            .find(|t| t.id == track)
            .unwrap()
            .regions
        {
            if ids.contains(&r.id) {
                let new = &replacements[&r.sample];
                changes.push(json!({"region_id":r.id,"old_asset_id":r.sample,"new_asset_id":new}));
                r.sample = new.clone();
            }
        }
        Ok(PreparedRoll {
            session,
            original: original_bytes,
            doc,
            scopes,
            roll_source,
            chosen,
            staged,
            result: json!({"track_id":track,"roll_source":roll_source,"pool_origin":pool_origin,"changes":changes}),
        })
    }
}
impl Workspace {
    pub(crate) fn finish_roll(&mut self, prepared: PreparedRoll) -> document::Result<Value> {
        let PreparedRoll {
            session,
            original,
            doc,
            chosen,
            staged,
            result,
            scopes,
            roll_source,
        } = prepared;
        if self.session != session || self.song()?.bytes != original {
            return Err("Project changed while preparing Roll. Try again.".into());
        }
        if roll_source == TrackRollSource::AssignedPool {
            let (_, current, approved) = self.resolved(result["track_id"].as_str(), None)?;
            if !approved || current != scopes {
                return Err("Library assignment changed during Roll".into());
            }
        }
        for source in &chosen {
            self.catalog.indexed_path(source)?;
        }
        let mut before = self.revision()?;
        before.kind = super::RevisionKind::Sources;
        let song = self.current.as_mut().unwrap();
        let mut published: Vec<PathBuf> = vec![];
        let mut audio = vec![];
        let commit = (|| {
            for (tmp, dest, name, data) in staged {
                tmp.persist_noclobber(&dest).map_err(|e| e.to_string())?;
                published.push(dest);
                audio.push((name, data));
            }
            song.save(doc)
        })();
        if let Err(e) = commit {
            for p in published {
                let _ = fs::remove_file(p);
            }
            return Err(e);
        }
        for (name, data) in audio {
            song.media.insert(name, data);
        }
        self.undo.push(before);
        self.redo.clear();

        Ok(result)
    }
}
