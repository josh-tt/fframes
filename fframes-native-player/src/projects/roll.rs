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

mod ahead;
pub(crate) use ahead::{NextRoll, RollRequest};

fn stage_file(
    path: &std::path::Path,
    samples: &std::path::Path,
) -> document::Result<tempfile::NamedTempFile> {
    let mut temp = tempfile::Builder::new()
        .suffix(&format!(
            ".{}",
            path.extension()
                .ok_or("Missing sample extension")?
                .to_string_lossy()
        ))
        .tempfile_in(samples)
        .map_err(|e| e.to_string())?;
    let mut input = fs::File::open(path).map_err(|e| e.to_string())?;
    std::io::copy(&mut input, &mut temp).map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    Ok(temp)
}

pub(crate) struct RollInput {
    cache: super::roll_cache::Cache,
    pub(crate) missing: Arc<std::sync::OnceLock<super::roll_analysis::Need>>,
    session: String,
    original: Vec<u8>,
    doc: document::Document,
    root: PathBuf,
    track: String,
    selected: Vec<(String, String)>,
    catalog: Arc<Catalog>,
    names: super::derived_features::Names,
    pool_origin: Option<&'static str>,
    exclusions: Vec<Source>,
    scopes: Vec<Source>,
    roll_source: TrackRollSource,
    prefs: PathBuf,
    pending: BTreeMap<String, PathBuf>,
    media: Arc<fframes::ProjectAudioBank>,
}
pub(crate) struct PreparedRoll {
    prediction_catalog: Option<std::sync::Weak<Catalog>>,
    session: String,
    original: Vec<u8>,
    pub(super) doc: document::Document,
    checks: Vec<(String, Vec<Source>)>,
    pub(super) chosen: Vec<Source>,
    pub(super) staged: Vec<(
        tempfile::NamedTempFile,
        PathBuf,
        String,
        fframes::AudioData<'static>,
    )>,
    pub(super) result: Value,
}
impl Workspace {
    pub(crate) fn roll_batch(&self) -> document::Result<RollBatch> {
        let song = self.song()?;
        Ok(RollBatch {
            cache: self.roll_cache.clone(),
            session: self.session.clone(),
            original: song.bytes.clone(),
            doc: song.doc.clone(),
            root: song.path.parent().unwrap().into(),
            catalog: self.catalog.clone(),
            names: self.analysis.names.clone(),
            media: song.media.clone(),
            prefs: self.prefs.clone(),
            pending: Default::default(),
            missing: Default::default(),
        })
    }
    pub(crate) fn roll_input(
        &self,
        track: &str,
        entire: bool,
        regions: &[String],
    ) -> document::Result<RollInput> {
        self.roll_batch()?.input(track, entire, regions)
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
pub(crate) fn populated_roll_tracks(
    song: &fframes::SampleArrangement,
    tracks: Vec<String>,
    include_blocked: bool,
) -> document::Result<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut result = vec![];
    for id in tracks {
        if !seen.insert(id.clone()) {
            return Err(format!("Duplicate track {id}"));
        }
        let t = song
            .tracks
            .iter()
            .find(|t| t.id == id)
            .ok_or_else(|| format!("Unknown track {id}"))?;
        if include_blocked {
            result.push(id);
            continue;
        }
        if t.regions.is_empty() {
            continue;
        }
        if t.state.locked {
            return Err(format!("Track {} is locked", t.name));
        }
        result.push(id);
    }
    if result.is_empty() {
        return Err("No regions to roll".into());
    }
    Ok(result)
}

// A failed track drops its temporary files and its private document copy.
// Only successful tracks advance the staged document, which is published once.
#[derive(Clone)]
pub(crate) struct RollBatch {
    pub(super) cache: super::roll_cache::Cache,
    pub(crate) missing: Arc<std::sync::OnceLock<super::roll_analysis::Need>>,
    pub(super) session: String,
    pub(super) original: Vec<u8>,
    pub(super) doc: document::Document,
    pub(super) root: PathBuf,
    pub(super) catalog: Arc<Catalog>,
    pub(super) names: super::derived_features::Names,
    pub(super) media: Arc<fframes::ProjectAudioBank>,
    pub(super) prefs: PathBuf,
    pub(super) pending: BTreeMap<String, PathBuf>,
}
impl RollBatch {
    pub(crate) fn prepare_tracks(
        self,
        tracks: &[String],
        skip: bool,
    ) -> document::Result<PreparedRoll> {
        self.prepare_tracks_inner(tracks, skip, None)
    }

    fn prepare_tracks_inner(
        mut self,
        tracks: &[String],
        skip: bool,
        mut watch: Option<&mut ahead::Watch>,
    ) -> document::Result<PreparedRoll> {
        let original = std::mem::take(&mut self.original);
        let mut results = vec![];
        let mut changes = vec![];
        let mut skipped = vec![];
        let mut staged = vec![];
        let mut chosen = vec![];
        let mut checks = vec![];
        for id in tracks {
            let (index, lane) = self
                .doc
                .arrangement
                .tracks
                .iter()
                .enumerate()
                .find(|(_, t)| t.id == *id)
                .ok_or("Unknown track")?;
            let need = Arc::new(std::sync::OnceLock::new());
            let mut trial = self.clone();
            trial.missing = need.clone();
            let input = trial.input(id, true, &[]);
            let mut next = match input.and_then(|job| job.prepare_inner(watch.as_deref_mut())) {
                Ok(v) => v,
                Err(error) => {
                    let mut reason = error.clone();
                    if let Some(n) = need.get() {
                        let sample = self
                            .doc
                            .assets
                            .iter()
                            .find(|a| a.id == n.asset)
                            .map(|a| a.name.as_str())
                            .unwrap_or(&n.asset);
                        reason = format!("{} analysis missing for {}", n.filter.label(), sample);
                        let _ = self.missing.set(n.clone());
                    }
                    if !skip {
                        return Err(format!("{} — {error}", lane.name));
                    }
                    skipped.push(json!({"track_id":id,"track_number":index+1,"name":lane.name,"reason":reason}));
                    continue;
                }
            };
            for (tmp, _, name, _) in &next.staged {
                let asset = next
                    .doc
                    .assets
                    .iter()
                    .find(|a| a.name == *name)
                    .ok_or("Missing staged Roll asset")?;
                self.pending.insert(asset.id.clone(), tmp.path().to_owned());
            }
            self.doc = next.doc;
            staged.extend(next.staged);
            chosen.extend(next.chosen);
            checks.extend(next.checks);
            if let Some(rows) = next.result["changes"].as_array_mut() {
                changes.append(rows);
            }
            next.result.as_object_mut().unwrap().remove("changes");
            results.push(next.result);
        }
        Ok(PreparedRoll {
            prediction_catalog: None,
            session: self.session,
            original,
            doc: self.doc,
            checks,
            chosen,
            staged,
            result: json!({"tracks":results,"changes":changes,"skipped":skipped}),
        })
    }
    pub(crate) fn input(
        self,
        track: &str,
        entire: bool,
        regions: &[String],
    ) -> document::Result<RollInput> {
        let Self {
            cache,
            session,
            original,
            doc,
            root,
            catalog,
            names,
            media,
            prefs,
            pending,
            missing,
        } = self;
        if entire && !regions.is_empty() {
            return Err("Specify either the entire track or explicit region IDs".into());
        }
        if !entire && regions.is_empty() {
            return Err("Select regions on this track first".into());
        }

        let lane = doc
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
        let roll_source = doc
            .pools
            .track_roll_sources
            .get(track)
            .copied()
            .unwrap_or_default();
        let (pool_origin, scopes, exclusions) = match roll_source {
            TrackRollSource::AssignedPool => {
                let (mode, inc, approved) = catalog.pool_rules(&doc.pools, Some(track));
                if !approved || inc.is_empty() {
                    return Err("Assign an approved library pool first".into());
                }
                let a = doc.pools.tracks.get(track).unwrap_or(&doc.pools.song);
                (Some(mode), inc.to_vec(), a.exclusions.clone())
            }
            TrackRollSource::OriginalLibraryFolder => (None, vec![], vec![]),
        };
        Ok(RollInput {
            cache,
            missing,
            session,
            original,
            doc,
            root,
            track: track.into(),
            selected,
            catalog,
            names,
            pool_origin,
            scopes,
            exclusions,
            roll_source,
            media,
            prefs,
            pending,
        })
    }
}
impl PreparedRoll {
    pub(crate) fn report(&self) -> &Value {
        &self.result
    }
}
impl RollInput {
    pub(crate) fn prepare(self) -> document::Result<PreparedRoll> {
        self.prepare_inner(None)
    }
    fn prepare_inner(self, mut watch: Option<&mut ahead::Watch>) -> document::Result<PreparedRoll> {
        if let Some(w) = watch.as_deref_mut() {
            w.observe(&self).ok_or("Roll prediction unavailable")?;
        }
        let cancel = watch.as_ref().map(|w| w.cancellation());
        let cancelled = || cancel.as_ref().is_some_and(|check| check());
        let check = || {
            if cancelled() {
                Err("Prediction cancelled".to_string())
            } else {
                Ok(())
            }
        };
        check()?;
        let Self {
            session,
            cache,
            missing,
            original: original_bytes,
            mut doc,
            root,
            track,
            selected,
            catalog,
            names,
            pool_origin,
            media,
            prefs,
            pending,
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
        let track_name = doc
            .arrangement
            .tracks
            .iter()
            .find(|t| t.id == track)
            .ok_or("Unknown track")?
            .name
            .clone();
        let name_filter = doc
            .pools
            .track_name_roll_tracks
            .contains(&track)
            .then(|| super::roll_filters::TrackName::new(&track_name, &prefs, &catalog))
            .transpose()?;
        let mut candidates = vec![];
        for l in catalog
            .libraries
            .iter()
            .filter(|_| roll_source == TrackRollSource::AssignedPool)
        {
            for f in &l.files {
                check()?;
                if super::library::included(&scopes, &exclusions, &l.id, f) && catalog.owns(l, f) {
                    candidates.push(Source {
                        library: l.id.clone(),
                        path: f.clone(),
                    })
                }
            }
        }
        if let Some(filter) = &name_filter {
            candidates.retain(|s| !cancelled() && filter.matches(&catalog, s));
            check()?;
        }
        let samples = root.join("Samples");
        if samples.canonicalize().ok().as_ref() != Some(&samples) {
            return Err("Missing or invalid project Samples folder".into());
        }
        let tags = doc
            .pools
            .tag_roll_tracks
            .contains(&track)
            .then(|| super::roll_filters::Tags::open(&prefs))
            .transpose()?;
        let mut staged = Vec::new();
        let mut chosen = vec![];
        let mut tempos = BTreeMap::new();
        let mut replacements = BTreeMap::new();
        let tag_settings = doc
            .pools
            .semantic_roll
            .get(&track)
            .filter(|s| s.same_type || s.same_subtype || !s.required_tags.trim().is_empty());
        let explicit_tags = tag_settings
            .filter(|s| !s.same_type && !s.same_subtype)
            .map(|s| super::derived_tags::roll(&prefs, &catalog, s, None))
            .transpose()?;
        let mut tag_counts = Vec::new();
        let semantic = doc
            .pools
            .semantic_roll
            .get(&track)
            .filter(|s| s.amount() > 0);
        let snapshot = Arc::new(cache.snapshot(&prefs));
        let _priority = semantic
            .filter(|_| watch.is_none())
            .map(|_| super::semantic::Interactive::begin());
        let text = semantic
            .filter(|s| !s.description.trim().is_empty())
            .map(|s| snapshot.text(&prefs, &s.description, watch.is_some()))
            .transpose()?;
        let mut required: BTreeMap<&str, f64> = BTreeMap::new();
        if semantic.is_some() || tag_settings.is_some() {
            let ids: BTreeSet<_> = selected.iter().map(|(id, _)| id).collect();
            for r in doc
                .arrangement
                .tracks
                .iter()
                .filter(|t| t.id == track)
                .flat_map(|t| &t.regions)
                .filter(|r| ids.contains(&r.id))
            {
                let end = f64::from(r.mix.offset) + r.duration * f64::from(r.mix.rate);
                let max = required.entry(&r.sample).or_default();
                *max = max.max(end);
            }
        }
        let originals = selected.iter().map(|(_, s)| s).collect::<BTreeSet<_>>();
        let mut semantic_candidates = semantic
            .map(|_| super::semantic::RollCandidates::open(&prefs, snapshot.clone()))
            .transpose()
            .map_err(|e| e.to_string())?;
        for old in originals {
            check()?;
            let a = doc
                .assets
                .iter()
                .find(|a| a.id == *old)
                .ok_or("Missing original asset")?;
            let reference_path = if let Some(p) = pending.get(&a.id) {
                p.clone()
            } else {
                document::checked_file(&root, a)?
            };
            let original_size = fs::File::open(&reference_path)
                .and_then(|f| f.metadata())
                .map(|m| m.len())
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
                    .filter(|s| {
                        name_filter
                            .as_ref()
                            .is_none_or(|filter| filter.matches(&catalog, s))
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
            if choices.is_empty() && name_filter.is_some() {
                return Err(format!(
                    "No other samples match track name “{track_name}” in the Roll source. Rename the track or disable Track Name."
                ));
            }
            if candidates.is_empty() {
                return Err(
                    "No alternatives in this pool. Choose a folder with indexed samples.".into(),
                );
            }
            if choices.is_empty() {
                return Err(format!(
                    "No alternative. The only sample is already in use: {}",
                    a.name
                ));
            }
            let name = a
                .origin
                .as_ref()
                .map_or(a.name.as_str(), |s| s.path.as_str());
            if doc.pools.folder_name_roll_tracks.contains(&track) {
                let folder = a
                    .origin
                    .as_ref()
                    .and_then(|s| super::roll_filters::folder_name(&catalog, s))
                    .ok_or_else(|| format!("{} has no recorded library folder name", a.name))?;
                choices.retain(|s| {
                    names
                        .get(&s.library)
                        .and_then(|m| m.get(&s.path))
                        .map_or_else(
                            || {
                                super::roll_filters::folder_name(&catalog, s).as_ref()
                                    == Some(&folder)
                            },
                            |pair| pair.1.as_ref() == Some(&folder),
                        )
                });
                if choices.is_empty() {
                    return Err(format!(
                        "No other samples in folders named {folder} in the Roll source"
                    ));
                }
            }
            if doc.pools.family_roll_tracks.contains(&track) {
                let family = super::roll_filters::family(name)
                    .ok_or_else(|| format!("Cannot infer a sample family for {}", a.name))?;
                choices.retain(|s| {
                    names
                        .get(&s.library)
                        .and_then(|m| m.get(&s.path))
                        .map_or_else(
                            || super::roll_filters::family(&s.path).as_ref() == Some(&family),
                            |pair| pair.0.as_ref() == Some(&family),
                        )
                });
                if choices.is_empty() {
                    return Err(format!("No other members of {family} in the Roll source"));
                }
            }
            if doc.pools.filename_roll_tracks.contains(&track) {
                let words = super::roll_filters::filename_words(name);
                choices
                    .retain(|s| !words.is_disjoint(&super::roll_filters::filename_words(&s.path)));
                if choices.is_empty() {
                    return Err(format!(
                        "No filename matches for {} in the Roll source",
                        a.name
                    ));
                }
            }
            if let Some(tags) = &tags {
                choices = tags.narrow(&catalog, a.origin.as_ref(), &reference_path, choices)?;
            }
            let character = doc.pools.character_roll_tracks.contains(&track);
            let rhythm = doc.pools.rhythm_roll_tracks.contains(&track);

            if let Some(s) = tag_settings {
                let per_source;
                let d = if let Some(d) = &explicit_tags {
                    d
                } else {
                    per_source = super::derived_tags::roll(&prefs, &catalog, s, a.origin.as_ref())?;
                    &per_source
                };
                let before = choices.len();
                choices.retain(|v| d.allows(&v.library, &v.path, -1));
                tag_counts.push(json!({"original":old,"before":before,"after":choices.len()}));
                if choices.is_empty() {
                    return Err(format!(
                        "No matching whole-file tags among {before} candidates for {}. Check tag coverage.",
                        a.name
                    ));
                }
            }
            check()?;
            let ranked = character || rhythm || semantic.is_some();
            let need = |filter| {
                let request = super::roll_analysis::Need {
                    asset: a.id.clone(),
                    track: track.clone(),
                    filter,
                };
                let message = request.message();
                if watch.is_none() {
                    let _ = missing.set(request);
                }
                message
            };
            // Project-owned audio can diverge from the file originally imported.
            let origin = if ranked {
                a.origin.as_ref().filter(|src| {
                    catalog.indexed_path(src).is_ok_and(|file| {
                        super::semantic::check_current(&catalog, src, &file)
                            && super::semantic::same_audio_file(&reference_path, &file)
                                .unwrap_or(false)
                    })
                })
            } else {
                None
            };
            if let Some(s) = semantic {
                s.validate()?;
                let acoustic = (character || rhythm) && s.amount() < 100;
                let scored = if acoustic {
                    super::matching::roll_scores(
                        &prefs,
                        &catalog,
                        origin,
                        &reference_path,
                        choices,
                        character,
                        rhythm,
                        &snapshot,
                        &need,
                        &cancelled,
                    )?
                } else {
                    choices.into_iter().map(|v| (v, 0.)).collect()
                };
                choices = super::semantic::rank_replacements(
                    semantic_candidates.as_mut().unwrap(),
                    &catalog,
                    &reference_path,
                    origin,
                    scored,
                    s,
                    acoustic,
                    required[old.as_str()],
                    &prefs,
                    text.as_ref().map(|v| v.as_slice()),
                    &need,
                    &cancelled,
                )
                .map_err(|e| e.to_string())?;
            } else if ranked {
                choices = super::matching::rank_roll(
                    &prefs,
                    &catalog,
                    origin,
                    &reference_path,
                    choices,
                    character,
                    rhythm,
                    &snapshot,
                    &need,
                    &cancelled,
                )?;
            }
            let synced: Vec<_> = doc
                .arrangement
                .tracks
                .iter()
                .flat_map(|t| &t.regions)
                .filter(|r| {
                    r.sample == *old
                        && r.mix.timing.follow_tempo
                        && selected.iter().any(|(id, _)| id == &r.id)
                })
                .collect();
            let available = choices.len();
            let mut timing_rejections = 0;
            let (source, path) = loop {
                check()?;
                if choices.is_empty() {
                    if available == 0 {
                        return Err(format!(
                            "No alternative matches the Roll filters for {}",
                            a.name
                        ));
                    }
                    if timing_rejections == available {
                        return Err(format!(
                            "No alternative fits tempo sync ({available} checked). Try a full 4/4 loop."
                        ));
                    }
                    return Err(format!("No alternative for {}", a.name));
                }
                let mut rand = [0; 8];
                getrandom::fill(&mut rand).map_err(|e| e.to_string())?;
                let count = if ranked {
                    choices.len().div_ceil(4).min(8)
                } else {
                    choices.len()
                };
                let n = (u64::from_le_bytes(rand) % count as u64) as usize;
                let source = if ranked {
                    choices.remove(n)
                } else {
                    choices.swap_remove(n)
                };
                let Ok(path) = catalog.indexed_path(source) else {
                    continue;
                };
                if (ranked || tag_settings.is_some())
                    && !super::semantic::check_current(&catalog, source, &path)
                {
                    continue;
                }
                if tag_settings.is_some() && semantic.is_none() {
                    // A tag-only Roll has no vector length. Check only the randomly selected
                    // candidate and retry within the same filtered pool if it is too short.
                    let duration =
                        fframes::media::audio_file_metadata::read_audio_file_metadata(&path)
                            .ok()
                            .and_then(|(props, _)| props.duration_seconds);
                    if duration.is_none_or(|seconds| seconds + 1. / 48000. < required[old.as_str()])
                    {
                        continue;
                    }
                }
                if fs::metadata(&path).is_ok_and(|m| m.len() == original_size)
                    && super::semantic::same_audio_file(&path, &reference_path)
                        .map_err(|e| e.to_string())?
                {
                    continue;
                }
                if !synced.is_empty() {
                    let Ok((props, meta)) =
                        fframes::media::audio_file_metadata::read_audio_file_metadata(&path)
                    else {
                        continue;
                    };
                    let Some(seconds) = props.duration_seconds else {
                        continue;
                    };
                    let Ok((bpm, _, _)) = super::matching::rhythm::loop_tempo(
                        &source.path,
                        seconds,
                        &json!(meta),
                        None,
                        true,
                    ) else {
                        timing_rejections += 1;
                        continue;
                    };
                    let grid = doc.arrangement.music.ok_or("Missing tempo")?;
                    if synced.iter().any(|r| {
                        r.duration * grid.bpm / bpm + f64::from(r.mix.offset) > seconds + 0.0001
                    }) {
                        timing_rejections += 1;
                        continue;
                    }
                    tempos.insert(old.clone(), (bpm, seconds));
                }
                break (source.clone(), path);
            };
            if let Some(w) = watch.as_deref_mut() {
                w.record(&path)?;
            }
            chosen.push(source.clone());
            let reuse = doc.assets.iter().find(|a| {
                a.origin.as_ref() == Some(&source)
                    && (media.get(&a.name).is_some()
                        || pending.contains_key(&a.id)
                        || staged.iter().any(|(_, _, key, _)| key == &a.name)
                        || watch.as_ref().is_some_and(|w| w.has(&a.name)))
                    && a.id != *old
            });
            let new = if let Some(a) = reuse {
                if let Some(w) = watch.as_deref_mut()
                    && !w.has(&a.name)
                {
                    w.record(&document::checked_file(&root, a)?)?;
                }
                a.id.clone()
            } else {
                let mut a = doc.asset_avoiding(
                    path.file_name()
                        .unwrap()
                        .to_str()
                        .ok_or("Invalid sample name")?,
                    |key| media.get(key).is_some(),
                );
                a.origin = Some(source);
                if let Some(w) = watch.as_deref_mut() {
                    w.decode(path, root.join(&a.path), a.name.clone())?;
                } else {
                    let temp = stage_file(&path, &samples)?;
                    a.roll_sha256 = Some(super::cleanup::digest(temp.path())?);
                    let data = document::decode(temp.path())?;
                    staged.push((temp, root.join(&a.path), a.name.clone(), data));
                }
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
                if r.mix.timing.follow_tempo {
                    let (bpm, seconds) = tempos[&r.sample];
                    let length = r.duration;
                    let span = length * doc.arrangement.music.ok_or("Missing tempo")?.bpm / bpm;
                    if span + f64::from(r.mix.offset) > seconds + 0.0001 {
                        return Err("Replacement loop too short for synced region".into());
                    }
                    r.mix.timing.source_bpm = Some(bpm);
                    r.mix.timing.source_seconds = Some(span);
                    r.follow(true, doc.arrangement.music)?;
                } else {
                    r.mix.timing.source_bpm = None;
                }
                r.sample = new.clone();
            }
        }
        Ok(PreparedRoll {
            prediction_catalog: None,
            session,
            original: original_bytes,
            doc,
            checks: if roll_source == TrackRollSource::AssignedPool {
                vec![(track.clone(), scopes)]
            } else {
                vec![]
            },
            chosen,
            staged,
            result: json!({"measurement_cache":snapshot.stats(),"track_id":track,"roll_source":roll_source,"pool_origin":pool_origin,"changes":changes,"derived_tag_counts":tag_counts}),
        })
    }
}
impl Workspace {
    pub(crate) fn finish_roll(&mut self, prepared: PreparedRoll) -> document::Result<Value> {
        let PreparedRoll {
            prediction_catalog,
            session,
            original,
            doc,
            chosen,
            staged,
            result,
            checks,
        } = prepared;
        if self.session != session || self.song()?.bytes != original {
            return Err("Project changed while preparing Roll. Try again.".into());
        }
        if result["changes"].as_array().is_some_and(Vec::is_empty) {
            return Ok(result);
        }
        if prediction_catalog.is_some_and(|c| !c.ptr_eq(&Arc::downgrade(&self.catalog))) {
            return Err("Library changed while preparing Roll. Try again.".into());
        }
        for (id, scopes) in checks {
            let (_, current, approved) = self.resolved(Some(&id), None)?;
            if !approved || current != scopes {
                return Err("Library assignment changed during Roll".into());
            }
        }
        for source in &chosen {
            self.catalog.indexed_path(source)?;
        }
        let mut before = self.revision()?;
        before.kind = super::RevisionKind::Sources;
        if !staged.is_empty() {
            before.assets = Some(self.song()?.doc.assets.clone());
        }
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
        song.remember_roll_files(&published);
        for (name, data) in audio {
            song.media.insert(name, data);
        }
        self.undo.push(before);
        self.redo.clear();

        Ok(result)
    }
}
