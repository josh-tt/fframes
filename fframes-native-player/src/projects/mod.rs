//! The native song workspace and document lifecycle.
pub(crate) mod agent_media;
mod cleanup;
pub(crate) mod corpus;
mod derived_features;
pub(crate) mod derived_tags;
pub mod document;
mod file_analysis;
mod file_metadata;
mod flucoma_clients;
pub(crate) mod harmonic;
pub(crate) mod index_control;
pub(crate) mod inspection;
mod key_estimate;
pub mod library;
mod library_filters;
mod library_status;
pub mod matching;
pub(crate) mod measurements;
pub(crate) mod metadata_sources;
pub(crate) mod note;
pub(crate) mod processing;
mod render_analysis;
pub(crate) mod rhythm;
mod roll;
pub(crate) mod roll_analysis;
mod roll_cache;
mod roll_filters;
pub(crate) mod semantic;
use document::{Loaded, Result, id};
use fframes::{AudioData, SampleArrangement, SampleLane, SampleRegion};
pub(crate) use roll::{NextRoll, PreparedRoll, RollRequest, populated_roll_tracks};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recent {
    pub path: PathBuf,
    pub title: String,
    pub id: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RevisionKind {
    Mixer,
    Arrangement,
    Sources,
    LibrarySettings,
}
#[derive(Debug, Clone)]
struct Revision {
    master_gain_db: f32,
    assets: Option<Vec<document::Asset>>,
    agent_turn: Option<String>,
    kind: RevisionKind,
    pools: library::Pools,
    arrangement: SampleArrangement,
    duration: f64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum LibraryAction {
    Register,
    Locate,
    Remove,
    Metadata,
}
#[derive(Debug)]
pub(crate) struct LibraryDialog {
    pub action: LibraryAction,
    pub library: Option<String>,
    pub source: Option<String>,
}
#[derive(Debug)]
pub struct Workspace {
    /// First queued turn carried through a successful Agent edit reload, in memory only.
    pub(crate) agent_queue_handoff: Option<String>,
    pub(crate) restored_track_selection: Option<Vec<String>>,
    pub(crate) restored_region_selection: Option<std::collections::BTreeSet<String>>,
    pub(crate) time_range_clipboard: Option<crate::time_range::TimeRangeCopy>,
    pub(crate) resume_transport:
        Option<(f64, bool, Option<std::ops::Range<f64>>, bool, Option<f64>)>,
    agent_jobs: agent_media::jobs::Access,
    pub(crate) processing: processing::Jobs,
    pub(crate) corpus: corpus::Jobs,
    pub(crate) detail: inspection::detail::Jobs,
    pub match_audition: Value,
    pub(crate) harmonic: harmonic::Jobs,
    pub(crate) semantic: semantic::Jobs,
    pub(crate) derived: derived_tags::Jobs,
    pub matches: matching::Jobs,
    pub(crate) agent_matches: matching::Jobs,
    enrichment: Arc<metadata_sources::Store>,
    metadata: file_metadata::FileCache,
    analysis: file_metadata::FileCache,
    roll_cache: roll_cache::Cache,
    roll_jobs: roll_analysis::Jobs,
    render_analysis: Option<render_analysis::Cache>,
    pub(crate) indexing: index_control::Controls,
    scan_slot: Arc<std::sync::Mutex<()>>,
    pub pending: library::Pending,
    pub(crate) library_dialog: Option<LibraryDialog>,
    pub(crate) library_dialog_status: Value,
    pub scan_status: std::collections::BTreeMap<String, Value>,
    pub auditioning: Option<library::Source>,
    pub auditioning_default_slice: Option<usize>,
    pub catalog: Arc<library::Catalog>,
    pub browser: Option<library::Browser>,
    browser_search: library::SearchWorker,
    saved_editor: Option<library::Browser>,
    editor_from_libraries: bool,
    last_library_view: Option<library::Browser>,
    pub current: Option<Loaded>,
    pub session: String,
    pub recents: Vec<Recent>,
    pub(crate) prefs: PathBuf,
    undo: Vec<Revision>,
    redo: Vec<Revision>,
    pub(crate) reload: bool,
    pub(crate) selection: Option<String>,
    pub(crate) track: Option<String>,
}
pub(crate) use file_metadata::FileStamp;
pub(crate) fn inspection_stamp(p: &Path) -> Option<FileStamp> {
    FileStamp::read(p)
}
pub type Shared = Arc<Mutex<Workspace>>;
pub fn preferences() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("FFRAMES_PROJECT_HOME") {
        return Ok(dir.into());
    }
    let root = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("HOME").map(|p| {
            PathBuf::from(p).join(if cfg!(target_os = "macos") {
                "Library/Application Support"
            } else {
                ".local/share"
            })
        })
    };
    Ok(root
        .ok_or("No user preference directory")?
        .join("fframes Projects"))
}
pub(crate) fn append_audio_tracks(
    song: &mut SampleArrangement,
    count: usize,
    name: Option<String>,
) -> Result<Vec<String>> {
    if !(1..=1024).contains(&count) {
        return Err("Choose between 1 and 1024 tracks per action".into());
    }
    if name
        .as_ref()
        .is_some_and(|n| n.trim().is_empty() || count != 1)
    {
        return Err("Supply a nonempty name for a single track only".into());
    }
    let mut ids = Vec::with_capacity(count);
    for _ in 0..count {
        let id = id();
        let name = name
            .clone()
            .unwrap_or_else(|| format!("Audio {}", song.tracks.len() + 1));
        song.tracks.push(SampleLane {
            id: id.clone(),
            name,
            state: Default::default(),
            regions: vec![],
        });
        ids.push(id);
    }
    Ok(ids)
}
/// Append editable hits using the sample key of the caller's arrangement.
fn append_sample_regions(
    song: &mut SampleArrangement,
    duration: &mut f64,
    track: &str,
    key: &str,
    starts: &[f64],
    len: f64,
    bpm: Option<f64>,
) -> Result<Vec<String>> {
    if starts.is_empty()
        || starts.len() > 4096
        || !len.is_finite()
        || len <= 0.0
        || starts.iter().any(|&v| v < 0.0 || !(v + len).is_finite())
    {
        return Err("Supply 1–4096 finite start times and a positive region duration".into());
    }
    let mut template = SampleRegion {
        id: String::new(),
        sample: key.into(),
        start: 0.,
        duration: len,
        mix: Default::default(),
    };
    template.mix.timing.source_bpm = bpm;
    if song.timing.auto_match
        && song.music.is_some()
        && let Some(source) = bpm
    {
        // Whole loops may be a fraction of a sample long or short after decoding.
        template.mix.timing.fit_quarters = Some((len * source / 60.).round());
        template.set_stretch(true);
        template.follow(true, song.music)?;
    }
    let lane = song
        .tracks
        .iter_mut()
        .find(|t| t.id == track)
        .ok_or("Unknown track")?;
    if lane.state.locked {
        return Err("Track is locked".into());
    }
    Ok(starts
        .iter()
        .map(|&start| {
            let id = id();
            lane.regions.push(SampleRegion {
                id: id.clone(),
                start,
                ..template.clone()
            });
            if song.timing.beats
                && let Some(g) = song.music
            {
                lane.regions.last_mut().unwrap().mix.timing.start_quarters =
                    Some(start / g.quarter());
            }
            *duration = duration.max(start + template.duration);
            id
        })
        .collect())
}
impl Workspace {
    pub fn shutdown_analysis(&mut self) {
        self.harmonic.shutdown();
        self.analysis.shutdown();
        self.metadata.shutdown();
        if let Some(cache) = &mut self.render_analysis {
            cache.shutdown();
        }
    }
    pub fn new(prefs: PathBuf) -> Result<Self> {
        Self::initialize(prefs, true)
    }
    /// Exports use project-owned media and must not start library maintenance.
    pub fn for_export(prefs: PathBuf) -> Result<Self> {
        Self::initialize(prefs, false)
    }
    fn initialize(prefs: PathBuf, index_libraries: bool) -> Result<Self> {
        fs::create_dir_all(&prefs).map_err(|e| e.to_string())?;
        let recents = match fs::read(prefs.join("recent.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(e.to_string()),
        };
        let indexing = if index_libraries {
            index_control::Controls::load(&prefs)?
        } else {
            Default::default()
        };
        let catalog = library::Catalog::load(&prefs)?;
        let indexing = if index_libraries {
            *catalog.holds.write().unwrap() =
                index_control::Holds::load(&prefs, &catalog, indexing)?;
            index_control::Controls::default()
        } else {
            indexing
        };
        let mut workspace = Self {
            indexing,
            scan_slot: Default::default(),
            enrichment: if index_libraries {
                Arc::new(metadata_sources::Store::load(&prefs)?)
            } else {
                Default::default()
            },
            restored_track_selection: None,
            restored_region_selection: None,
            time_range_clipboard: None,
            resume_transport: None,
            agent_jobs: Default::default(),
            processing: Default::default(),
            corpus: Default::default(),
            detail: Default::default(),
            match_audition: Value::Null,
            harmonic: if index_libraries {
                harmonic::Jobs::new(&prefs)
            } else {
                Default::default()
            },
            semantic: semantic::Jobs::new(&prefs),
            derived: Default::default(),
            matches: Default::default(),
            agent_matches: Default::default(),
            roll_cache: Default::default(),
            roll_jobs: Default::default(),
            render_analysis: index_libraries
                .then(|| render_analysis::Cache::new(&prefs))
                .transpose()?,
            analysis: if index_libraries {
                file_metadata::FileCache::new(&prefs, true)?
            } else {
                file_metadata::FileCache::idle()
            },
            metadata: if index_libraries {
                file_metadata::FileCache::new(&prefs, false)?
            } else {
                file_metadata::FileCache::idle()
            },
            browser: None,
            browser_search: Default::default(),
            saved_editor: None,
            editor_from_libraries: false,
            last_library_view: None,
            pending: Default::default(),
            library_dialog: None,
            library_dialog_status: Value::Null,
            scan_status: Default::default(),
            auditioning: None,
            auditioning_default_slice: None,
            catalog: Arc::new(catalog),
            prefs,
            recents,
            agent_queue_handoff: None,
            current: None,
            session: id(),
            undo: vec![],
            redo: vec![],
            reload: false,
            selection: None,
            track: None,
        };
        if !index_libraries {
            return Ok(workspace);
        }
        workspace.analysis.set_mode(indexing.analysis);
        workspace.metadata.set_mode(indexing.catalog);
        workspace
            .semantic
            .restore_mode(indexing.semantic, &workspace.prefs, &workspace.catalog);
        workspace
            .derived
            .restore_mode(indexing.tags, &workspace.prefs, &workspace.catalog);
        if indexing.harmonic != index_control::Mode::Enabled {
            workspace
                .harmonic
                .restore_paused(&workspace.prefs, &workspace.catalog);
        }
        workspace.harmonic.schedule(
            &workspace.prefs,
            &workspace.catalog,
            workspace.semantic.playback.clone(),
            indexing.harmonic,
        );
        let catalog = workspace.catalog.clone();
        for l in &catalog.libraries {
            if l.file_stamps.is_none() {
                if indexing.catalog == index_control::Mode::Enabled && l.root.is_dir() {
                    workspace.start_scan(&l.root)?;
                }
            } else {
                workspace
                    .analysis
                    .schedule(catalog.clone(), l.id.clone(), false);
                workspace
                    .metadata
                    .schedule(catalog.clone(), l.id.clone(), false);
            }
        }
        Ok(workspace)
    }
    pub(crate) fn library_work_pending(&self) -> bool {
        self.browser_search.busy()
            || self.browser_search.progress_dirty
            || self.harmonic.running()
            || self
                .harmonic
                .dirty
                .load(std::sync::atomic::Ordering::Relaxed)
            || (self.indexing.semantic != index_control::Mode::Paused && self.semantic.busy())
            || (self.indexing.tags != index_control::Mode::Paused
                && self.derived.busy.load(std::sync::atomic::Ordering::Acquire))
            || self.library_dialog.is_some()
            || self.browser.as_ref().is_some_and(|b| {
                matches!(
                    b.match_search["status"].as_str(),
                    Some("queued" | "running")
                )
            })
            || self.processing.busy()
            || self.corpus.busy()
            || self.detail.busy()
            || self.pending.values().any(|job| job.running())
            || self.metadata.polling()
            || self.analysis.polling()
    }
    fn recent_list(&mut self, list: Vec<Recent>) -> Result<()> {
        document::atomic(
            &self.prefs.join("recent.json"),
            &serde_json::to_vec_pretty(&list).unwrap(),
        )?;
        self.recents = list;
        Ok(())
    }
    pub(crate) fn library_width(&self) -> Option<f32> {
        let width: f32 =
            serde_json::from_slice(&std::fs::read(self.prefs.join("library-width.json")).ok()?)
                .ok()?;
        (width.is_finite() && width >= 176.).then_some(width)
    }
    pub(crate) fn save_library_width(&self, width: f32) -> Result<()> {
        document::atomic(
            &self.prefs.join("library-width.json"),
            &serde_json::to_vec(&width).map_err(|e| e.to_string())?,
        )
    }
    pub fn open(&mut self, song: Loaded) -> Result<()> {
        let mut list = self.recents.clone();
        list.retain(|r| r.path != song.path && r.id != song.doc.id);
        list.insert(
            0,
            Recent {
                path: song.path.clone(),
                title: song.doc.title.clone(),
                id: song.doc.id.clone(),
            },
        );
        list.truncate(10);
        self.recent_list(list)?;
        self.match_audition = Value::Null;
        self.matches = Default::default();
        self.agent_matches = Default::default();
        self.detail = Default::default();
        self.processing = Default::default();
        self.corpus = Default::default();
        self.agent_jobs = Default::default();
        self.restored_track_selection = None;
        self.restored_region_selection = None;
        self.time_range_clipboard = None;
        self.resume_transport = None;
        if let Some(cache) = &self.render_analysis {
            for a in &song.doc.assets {
                if a.processing.is_some() {
                    cache.schedule(song.path.parent().unwrap().join(&a.path));
                }
            }
        }
        self.agent_queue_handoff = None;
        self.close_roll_files();
        self.current = Some(song);
        self.browser = None;
        self.last_library_view = None;
        self.saved_editor = None;
        self.library_dialog = None;
        self.library_dialog_status = Value::Null;
        self.session = id();
        self.undo.clear();
        self.redo.clear();
        self.selection = None;
        self.track = None;
        self.reload = true;
        Ok(())
    }
    pub fn remove_recent(&mut self, id: &str) -> Result<()> {
        if !self.recents.iter().any(|r| r.id == id) {
            return Err("Unknown recent project".into());
        }
        let mut list = self.recents.clone();
        list.retain(|r| r.id != id);
        self.recent_list(list)
    }
    pub fn locate_recent(&mut self, id: &str, path: &Path) -> Result<()> {
        if !self.recents.iter().any(|r| r.id == id) {
            return Err("Unknown recent project".into());
        }
        let song = Loaded::open(path)?;
        if song.doc.id != id {
            return Err("Choose the same project document".into());
        }
        self.open(song)
    }
    pub fn song(&self) -> Result<&Loaded> {
        self.current
            .as_ref()
            .ok_or_else(|| "Open a project first".into())
    }
    fn revision(&self) -> Result<Revision> {
        let d = &self.song()?.doc;
        Ok(Revision {
            master_gain_db: d.master_gain_db,
            assets: None,
            agent_turn: None,
            kind: RevisionKind::Arrangement,
            pools: d.pools.clone(),
            arrangement: d.arrangement.clone(),
            duration: d.duration_seconds,
        })
    }
    fn write(&mut self, r: Revision) -> Result<()> {
        let current = self.current.as_mut().ok_or("Open a project first")?;
        let mut d = current.doc.clone();
        if let Some(assets) = r.assets {
            d.assets = assets;
        }
        d.master_gain_db = r.master_gain_db;
        d.arrangement = r.arrangement;
        d.duration_seconds = r.duration;
        d.pools = r.pools;
        current.save(d)
    }
    fn edit(&mut self, next: Revision) -> Result<()> {
        let mut before = self.revision()?;
        before.kind = next.kind;
        self.write(next)?;
        self.undo.push(before);
        self.redo.clear();
        Ok(())
    }
    pub(crate) fn mixer_replay(&self, redo: bool) -> bool {
        (if redo { &self.redo } else { &self.undo })
            .last()
            .is_some_and(|r| r.kind == RevisionKind::Mixer)
    }
    pub(crate) fn save_mixer(&mut self, arr: &SampleArrangement) -> Result<()> {
        let mut r = self.revision()?;
        r.kind = RevisionKind::Mixer;
        r.master_gain_db = arr.master_gain_db.unwrap_or(r.master_gain_db);
        r.arrangement = self.song()?.doc.translate(arr, true)?;
        self.edit(r)
    }
    pub fn save_runtime(&mut self, arr: &SampleArrangement) -> Result<()> {
        let mut r = self.revision()?;
        r.master_gain_db = arr.master_gain_db.unwrap_or(r.master_gain_db);
        r.arrangement = self.song()?.doc.translate(arr, true)?;
        self.edit(r)
    }
    pub(crate) fn save_structural_edit(
        &mut self,
        arrangement: &SampleArrangement,
        duration: f64,
    ) -> Result<()> {
        let mut revision = self.revision()?;
        revision.master_gain_db = arrangement
            .master_gain_db
            .unwrap_or(revision.master_gain_db);
        revision.arrangement = self.song()?.doc.translate(arrangement, true)?;
        for t in &self.song()?.doc.arrangement.tracks {
            if !arrangement.tracks.iter().any(|kept| kept.id == t.id) {
                revision.pools.remove_track(&t.id);
            }
        }
        revision.duration = duration;
        self.edit(revision)?;
        // A structural edit changes the playback schedule and possibly the transport end.
        self.reload = true;
        Ok(())
    }
    pub(crate) fn agent_redo(&self) -> Option<&str> {
        self.redo.last()?.agent_turn.as_deref()
    }
    pub(crate) fn agent_undo(&self) -> Option<&str> {
        self.undo.last()?.agent_turn.as_deref()
    }
    pub(crate) fn mark_agent_edit(&mut self, id: String) {
        if let Some(entry) = self.undo.last_mut() {
            entry.agent_turn = Some(id)
        }
    }
    pub fn history(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }
    pub fn replay(&mut self, redo: bool) -> Result<bool> {
        let mut before = self.revision()?;
        let next = (if redo { &self.redo } else { &self.undo })
            .last()
            .ok_or("No history entry")?
            .clone();
        let kind = next.kind;
        if next.assets.is_some() {
            before.assets = Some(self.song()?.doc.assets.clone());
        }
        before.agent_turn = next.agent_turn.clone();
        before.kind = kind;
        self.write(next)?;
        if redo {
            self.redo.pop();
            self.undo.push(before)
        } else {
            self.undo.pop();
            self.redo.push(before)
        }
        if kind == RevisionKind::LibrarySettings {
            self.refresh_browser()?;
        }
        if kind == RevisionKind::Arrangement {
            self.selection = None;
            self.browser = None;
            self.reload = true;
        }
        Ok(kind == RevisionKind::Sources)
    }
    pub fn add_audio_tracks(&mut self, count: usize, name: Option<String>) -> Result<Vec<String>> {
        let mut next = self.revision()?;
        let ids = append_audio_tracks(&mut next.arrangement, count, name)?;
        self.edit(next)?;
        self.track = ids.first().cloned();
        self.selection = None;
        self.browser = None;
        self.reload = true;
        Ok(ids)
    }
    fn loop_bpm(&self, a: &document::Asset, seconds: f64) -> Option<f64> {
        let meta = a
            .origin
            .as_ref()
            .and_then(|s| {
                self.metadata
                    .get(self.catalog.get(&s.library).ok()?, &s.path)
            })
            .and_then(|r| r.audio_file_metadata.as_ref())
            .and_then(|m| serde_json::to_value(m).ok())
            .unwrap_or_default();
        matching::rhythm::loop_tempo(
            a.origin
                .as_ref()
                .map_or(a.name.as_str(), |s| s.path.as_str()),
            seconds,
            &meta,
            a.loop_bpm.map(|b| (b, 0.)),
            true,
        )
        .ok()
        .map(|t| t.0)
    }
    pub fn place(&mut self, asset: &str, track: &str, start: f64) -> Result<String> {
        self.place_anchored(asset, track, start, None)
    }
    pub fn place_anchored(
        &mut self,
        asset: &str,
        track: &str,
        start: f64,
        anchor: Option<&str>,
    ) -> Result<String> {
        let s = self.song()?;
        let a = s
            .doc
            .assets
            .iter()
            .find(|a| a.id == asset)
            .ok_or("Unknown asset")?;
        let Some(AudioData::Preloaded(data)) = s.media.get(&a.name) else {
            return Err("Relink the missing asset first".into());
        };
        let duration = data.samples.len() as f64 / data.sample_rate as f64;
        let mut next = self.revision()?;
        let rid = append_sample_regions(
            &mut next.arrangement,
            &mut next.duration,
            track,
            asset,
            &[start],
            duration,
            self.loop_bpm(a, duration),
        )?
        .remove(0);
        if let Some(anchor) = anchor {
            let g = next.arrangement.music;
            next.arrangement
                .tracks
                .iter_mut()
                .flat_map(|t| &mut t.regions)
                .find(|r| r.id == rid)
                .unwrap()
                .anchor(anchor == "beats", g)?;
        }
        self.edit(next)?;
        self.track = Some(track.into());
        self.selection = Some(rid.clone());
        self.reload = true;
        Ok(rid)
    }
    pub fn import(&mut self, path: &Path, relink: Option<&str>) -> Result<String> {
        self.import_format(path, relink, false)
    }
    pub(crate) fn import_format(
        &mut self,
        path: &Path,
        relink: Option<&str>,
        as_wav: bool,
    ) -> Result<String> {
        let origin = self
            .folder_scope(path)
            .ok()
            .filter(|s| self.catalog.indexed_path(s).is_ok());
        let id = self
            .current
            .as_mut()
            .ok_or("Open a project first")?
            .asset_copy_format(path, relink, origin, as_wav)?;
        self.keep_import(&id);
        self.reload = true;
        Ok(id)
    }
    pub fn info(&self) -> Value {
        json!({"session_id":self.session,"project":self.current.as_ref().map(|s|json!({"id":s.doc.id,"path":s.path,"title":s.doc.title,"duration_seconds":s.doc.duration_seconds,"assets":s.doc.assets})),"recent_projects":self.recents.iter().map(|r|json!({"id":r.id,"title":r.title,"path":r.path,"missing":!r.path.is_file()})).collect::<Vec<_>>()})
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreviewMode {
    Picture,
    Strings,
    Rings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuAction {
    TimelineSetting(&'static str, &'static str),
    SongLibraries,
    TrackLibraries,
    LibraryTrackTarget,
    HeaderRollMenu(usize),
    HeaderDice(usize),
    RollSelected(usize),
    ResetRollFilters(usize, Option<usize>, bool),
    AutoTagChoice(usize, derived_tags::Choice),
    SemanticRollField(usize, &'static str),
    TrackRollFilter(usize, library::RollFilter, bool),
    LibraryRollSource(usize, library::TrackRollSource),
    TrackRollSource(usize, library::TrackRollSource),
    RollAll(usize),
    #[cfg_attr(any(target_os = "macos", windows), allow(dead_code))] // Flat fallback menu only.
    HeaderLibraries(usize),
    HeaderInheritPool(usize),
    HeaderLibraryIncluded(usize, usize, bool),
    LibraryRegister,
    LibraryRefresh,
    LibraryRefreshAll,
    LibraryLocate,
    LibraryRemove,
    LibraryMetadataSource,
    LibraryPickMetadataSource(usize),
    SpliceFolder,
    OpenLibraryFolder(usize),
    SetFolderIncluded(usize),
    LibraryBreadcrumb(usize),
    LibraryBack,
    LibraryLayout(bool),
    LibraryPoolMenu,
    ReplaceSongPool,
    ReplaceTrackPool,
    LibraryListen(usize),
    InspectFile(usize),
    Measure(&'static str),
    RhythmFile(usize),
    InspectRegion,
    InspectBack,
    InspectHit(Option<usize>),
    InspectPlay(bool),
    InspectMatch,
    InspectStep(bool),
    InspectDetail(&'static str),
    InspectGraph,
    LaneMode(usize, &'static str, bool),
    ProcessView(&'static str),
    ProcessAction(&'static str, usize),
    SemanticAction(&'static str),
    CorpusOpen(bool),
    CorpusAction(&'static str),
    CorpusChoose(usize),
    MatchFile(usize),
    MatchRegion(bool),
    MatchBack,
    MatchPreset(usize),
    MatchToggle(&'static str),
    MatchText(&'static str),
    MatchCriteria(usize, &'static str),
    MatchAdd,
    MatchResult(usize),
    MatchPlay(&'static str),
    MatchLabel,
    PluginNotice,
    StopListen,
    InheritSongPool,
    ClearLibraryPool,
    Preview(PreviewMode),
    HarmonyStage,
    ExpandSampleStage,
    CloseSampleStage,
    SampleStage,
    RegionStage,
    EditorTab,
    ProjectEditor,
    LibraryEditor(usize),
    #[cfg(any(target_os = "macos", windows))]
    LibrarySampleMenu(usize),
    LibrariesTab,
    ProjectTab,
    LibrarySearch,
    LibraryImport(usize),
    Menu,
    New,
    Open,
    SaveAs,
    CleanUp,
    Import,
    ImportWav,
    #[cfg(any(target_os = "macos", windows))]
    SampleActions,
    Relink,
    CreateArrangementSectionAtPlayhead,
    #[cfg_attr(any(target_os = "macos", windows), allow(dead_code))] // Flat fallback menu only.
    DeleteSelectedTracks,
    AddSingleAudioTrack,
    PromptAudioTrackCount,
    Place,
    Recent(usize),
    Forget(usize),
    Dismiss,
}
impl Workspace {
    pub fn begin_generation(&mut self) {
        self.reload = false
    }
    pub fn needs_reload(&self) -> bool {
        self.reload
    }
}

#[cfg(test)]
mod timing_tests {
    use super::*;
    #[test]
    fn placement_uses_project_anchor_and_only_matches_identified_loops() {
        let mut song = SampleArrangement {
            music: Some(fframes::MusicalGrid::default()),
            timing: fframes::TimelineSettings {
                beats: true,
                auto_match: true,
                end_beats: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let lane = append_audio_tracks(&mut song, 1, None).unwrap().remove(0);
        let mut end = 32.;
        append_sample_regions(
            &mut song,
            &mut end,
            &lane,
            "loop",
            &[8., 16.],
            7.68,
            Some(125.),
        )
        .unwrap();
        append_sample_regions(&mut song, &mut end, &lane, "hit", &[8.001], 0.2, None).unwrap();
        let (next, end) = song
            .retime(
                fframes::MusicalGrid {
                    bpm: 100.,
                    ..Default::default()
                },
                end,
                false,
            )
            .unwrap();
        let regions = &next.tracks[0].regions;
        assert_eq!(end, 38.4);
        assert_eq!((regions[0].start, regions[0].duration), (9.6, 9.6));
        assert_eq!(regions[0].mix.timing.pitch_cents, Some(0.));
        assert_eq!(regions[1].start, 19.2);
        assert_eq!(regions[2].duration, 0.2);
        assert!(!regions[2].mix.timing.follow_tempo);
        assert!((regions[2].start - 9.6012).abs() < 1e-9);
    }
}
