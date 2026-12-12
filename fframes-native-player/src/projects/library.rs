//! Machine-local audio catalog and portable references to library subfolders.
use super::{
    Workspace,
    document::{self, Result, id},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
pub(crate) struct SearchPage {
    pub query: String,
    pub preferred: Option<(f64, f64)>,
    pub pack: Option<String>,
    pub offset: usize,
    pub limit: usize,
}
impl SearchPage {
    fn accepts(&self, path: &str) -> bool {
        self.pack.as_ref().is_none_or(|pack| under(path, pack))
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Source {
    pub library: String,
    #[serde(default)]
    pub path: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Assignment {
    pub scopes: Vec<Source>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclusions: Vec<Source>,
    pub grant: String,
}
fn contains(dir: &Source, lib: &str, path: &str) -> bool {
    dir.library == lib && (dir.path == path || under(path, &dir.path))
}
pub(super) fn included(scopes: &[Source], exclusions: &[Source], lib: &str, path: &str) -> bool {
    let longest = |rules: &[Source]| {
        rules
            .iter()
            .filter(|d| contains(d, lib, path))
            .map(|d| d.path.len())
            .max()
    };
    longest(scopes) > longest(exclusions)
}
/// One atomic change to the Roll settings of explicit track IDs.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum RollChange {
    Only { folder: Source },
    Folder { folder: Source, included: bool },
    Inherit,
    Source {
        source: TrackRollSource,
    },
    Filter {
        filter: RollFilter,
        enabled: bool,
    },
    #[serde(rename = "reset-filters")]
    ResetFilters {},
    #[serde(rename = "auto-tags")]
    AutoTags {
        choice: String,
    },
}
impl std::str::FromStr for RollChange {
    type Err = String;
    fn from_str(s: &str) -> Result<Self> {
        serde_json::from_str(s).map_err(|e| e.to_string())
    }
}

pub(super) enum PoolEdit {
    Replace(Option<Vec<Source>>),
    Folder(Source, bool),
}
impl Assignment {
    pub(super) fn with_folder(
        &self,
        folder: Source,
        on: bool,
    ) -> Option<(Vec<Source>, Vec<Source>)> {
        if self.folder_state(&folder) == if on { "full" } else { "none" } {
            return None;
        }
        let (mut inc, mut exc) = (self.scopes.clone(), self.exclusions.clone());
        inc.retain(|v| !contains(&folder, &v.library, &v.path));
        exc.retain(|v| !contains(&folder, &v.library, &v.path));
        if included(&inc, &exc, &folder.library, &folder.path) != on {
            if on {
                inc.push(folder)
            } else {
                exc.push(folder)
            }
        }
        Some((inc, exc))
    }
    pub(crate) fn folder_state(&self, s: &Source) -> &'static str {
        let on = included(&self.scopes, &self.exclusions, &s.library, &s.path);
        let opposite = if on { &self.exclusions } else { &self.scopes };
        if opposite
            .iter()
            .any(|v| v != s && contains(s, &v.library, &v.path))
        {
            "partial"
        } else if on {
            "full"
        } else {
            "none"
        }
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum TrackRollSource {
    #[default]
    AssignedPool,
    OriginalLibraryFolder,
}
impl TrackRollSource {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::AssignedPool => "Assigned pool",
            Self::OriginalLibraryFolder => "Each sample’s library folder",
        }
    }
    pub(crate) const CHOICES: [Self; 2] = [Self::AssignedPool, Self::OriginalLibraryFolder];
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum RollFilter {
    Semantic,
    Character,
    Rhythm,
    Filename,
    #[serde(rename = "track-name")]
    TrackName,
    Family,
    #[serde(rename = "folder-name")]
    FolderName,
    Tags,
}
impl RollFilter {
    pub(crate) const ALL: [Self; 8] = [
        Self::Semantic,
        Self::Character,
        Self::Rhythm,
        Self::TrackName,
        Self::Filename,
        Self::Family,
        Self::FolderName,
        Self::Tags,
    ];
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Character => "Character",
            Self::Semantic => "Semantic",
            Self::Rhythm => "Rhythm",
            Self::Filename => "Filename",
            Self::TrackName => "Track Name",
            Self::Family => "Family",
            Self::FolderName => "Folder Name",
            Self::Tags => "Tags",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Pools {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub semantic_roll: BTreeMap<String, super::semantic::Settings>,
    pub song: Assignment,
    pub tracks: BTreeMap<String, Assignment>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(deserialize_with = "read_saved_track_roll_sources")]
    pub track_roll_sources: BTreeMap<String, TrackRollSource>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub character_roll_tracks: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub rhythm_roll_tracks: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub filename_roll_tracks: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub track_name_roll_tracks: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub family_roll_tracks: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub folder_name_roll_tracks: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub tag_roll_tracks: BTreeSet<String>,
}
impl Pools {
    pub(crate) fn remove_track(&mut self, id: &str) {
        self.semantic_roll.remove(id);
        self.tracks.remove(id);
        self.track_roll_sources.remove(id);
        self.character_roll_tracks.remove(id);
        self.rhythm_roll_tracks.remove(id);
        self.filename_roll_tracks.remove(id);
        self.track_name_roll_tracks.remove(id);
        self.family_roll_tracks.remove(id);
        self.folder_name_roll_tracks.remove(id);
        self.tag_roll_tracks.remove(id);
    }
    pub(crate) fn shared_folder_state(&self, tracks: &[String], folder: &Source) -> &'static str {
        let mut states = tracks.iter().map(|id| {
            self.tracks
                .get(id)
                .unwrap_or(&self.song)
                .folder_state(folder)
        });
        let first = states.next().unwrap_or("none");
        if states.all(|s| s == first) {
            first
        } else {
            "partial"
        }
    }
    pub(crate) fn roll_filters(&self, track: &str) -> Value {
        json!({
            "semantic": self.semantic_roll.get(track).is_some_and(|s|s.enabled),
            "rhythm": self.rhythm_roll_tracks.contains(track),
            "character": self.character_roll_tracks.contains(track),
            "filename": self.filename_roll_tracks.contains(track),
            "track-name": self.track_name_roll_tracks.contains(track),
            "family": self.family_roll_tracks.contains(track),
            "folder-name": self.folder_name_roll_tracks.contains(track),
            "tags": self.tag_roll_tracks.contains(track)
        })
    }
    pub(crate) fn filter_summary(&self, track: &str) -> (usize, Value) {
        let filters = self.roll_filters(track);
        let mut count = filters
            .as_object()
            .unwrap()
            .values()
            .filter(|v| **v == true)
            .count();
        let mut settings = self.semantic_roll.get(track).cloned().unwrap_or_default();
        if !settings.enabled {
            settings.strength = None;
            settings.description.clear();
        } else {
            settings.strength = Some(settings.amount());
        }
        if settings.same_type || settings.same_subtype || !settings.required_tags.trim().is_empty()
        {
            count += 1;
        }
        (count, json!([filters, settings]))
    }
    fn reset_filters(&mut self, track: &str) -> bool {
        if self.filter_summary(track).0 == 0 {
            return false;
        }
        for filter in RollFilter::ALL {
            if filter != RollFilter::Semantic {
                self.set_filter(track, filter, false);
            }
        }
        if let Some(s) = self.semantic_roll.get_mut(track) {
            s.enabled = false;
            s.same_type = false;
            s.same_subtype = false;
            s.required_tags.clear();
        }
        true
    }
    pub(super) fn set_filter(&mut self, track: &str, filter: RollFilter, enabled: bool) -> bool {
        let tracks = match filter {
            RollFilter::Semantic => {
                let s = self.semantic_roll.entry(track.into()).or_default();
                return std::mem::replace(&mut s.enabled, enabled) != enabled;
            }
            RollFilter::Rhythm => &mut self.rhythm_roll_tracks,
            RollFilter::Character => &mut self.character_roll_tracks,
            RollFilter::Filename => &mut self.filename_roll_tracks,
            RollFilter::TrackName => &mut self.track_name_roll_tracks,
            RollFilter::Family => &mut self.family_roll_tracks,
            RollFilter::FolderName => &mut self.folder_name_roll_tracks,
            RollFilter::Tags => &mut self.tag_roll_tracks,
        };
        if enabled {
            tracks.insert(track.to_owned())
        } else {
            tracks.remove(track)
        }
    }
}
// Migrate the old project-file spelling on load. Live command values stay strict.
fn read_saved_track_roll_sources<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<BTreeMap<String, TrackRollSource>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Current(TrackRollSource),
        Earlier(EarlierSource),
    }
    #[derive(Deserialize)]
    enum EarlierSource {
        #[serde(rename = "sample-folder")]
        SampleFolder,
    }
    Ok(BTreeMap::<String, Saved>::deserialize(d)?
        .into_iter()
        .map(|(id, source)| {
            (
                id,
                match source {
                    Saved::Current(s) => s,
                    Saved::Earlier(EarlierSource::SampleFolder) => {
                        TrackRollSource::OriginalLibraryFolder
                    }
                },
            )
        })
        .collect())
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Library {
    pub id: String,
    pub name: String,
    pub root: PathBuf,
    pub files: Vec<String>,
    #[serde(default)]
    pub folders: Vec<String>,
    // Directory hints only. MIDI is not an audio candidate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub midi_folders: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_stamps: Option<BTreeMap<String, super::file_metadata::FileStamp>>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Catalog {
    #[serde(skip)]
    pub(crate) holds: Arc<std::sync::RwLock<super::index_control::Holds>>,
    pub libraries: Vec<Library>,
    #[serde(default)]
    pub(super) last_scan: BTreeMap<String, u64>,
    grants: BTreeMap<String, Vec<Source>>,
    #[serde(default)]
    excluded_grants: BTreeMap<String, Vec<Source>>,
}
pub(super) fn safe(path: &str) -> bool {
    path.is_empty()
        || path
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != ".." && !s.contains(['\\', ':', '\0']))
}
pub(super) fn under(file: &str, dir: &str) -> bool {
    dir.is_empty() || file.strip_prefix(dir).is_some_and(|s| s.starts_with('/'))
}
fn browsable_dir(dir: &str) -> bool {
    !dir.split('/')
        .filter_map(|part| part.rsplit_once('.'))
        .any(|(_, ext)| ext.eq_ignore_ascii_case("logicx") || ext.eq_ignore_ascii_case("patch"))
}
type Index = (
    Vec<String>,
    Vec<String>,
    Vec<String>,
    BTreeMap<String, super::file_metadata::FileStamp>,
);
pub type Pending = BTreeMap<String, ScanJob>;

#[derive(Debug)]
pub struct ScanJob {
    root: PathBuf,
    queued: std::time::Instant,
    worker: Option<std::thread::JoinHandle<Result<Index>>>,
    paused: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}
impl ScanJob {
    pub(super) fn running(&self) -> bool {
        self.worker.is_some() && !self.paused.load(Ordering::Acquire)
    }
}
impl Drop for ScanJob {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}
pub(super) fn scan(root: &Path) -> Result<Index> {
    scan_checked(root, || Ok(()))
}
pub(super) fn scan_checked(root: &Path, mut check: impl FnMut() -> Result<()>) -> Result<Index> {
    let mut stamps = BTreeMap::new();
    let mut folders = vec![];
    let mut midi_folders = BTreeSet::new();
    let mut pending = vec![root.to_owned()];
    let mut files = vec![];
    while let Some(dir) = pending.pop() {
        check()?;
        for e in fs::read_dir(dir).map_err(|e| e.to_string())? {
            check()?;
            let e = e.map_err(|e| e.to_string())?;
            let ty = e.file_type().map_err(|e| e.to_string())?;
            if ty.is_symlink() || e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let p = e.path();
            if ty.is_dir() {
                if let Some(f) = p.strip_prefix(root).unwrap().to_str() {
                    let f = f.replace(std::path::MAIN_SEPARATOR, "/");
                    if safe(&f) {
                        folders.push(f);
                        pending.push(p)
                    }
                }
            } else if ty.is_file()
                && p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    ["mid", "midi", "smf"]
                        .iter()
                        .any(|ext| e.eq_ignore_ascii_case(ext))
                })
            {
                if let Some(parent) = p
                    .parent()
                    .and_then(|p| p.strip_prefix(root).ok())
                    .and_then(Path::to_str)
                {
                    let dir = parent.replace(std::path::MAIN_SEPARATOR, "/");
                    if safe(&dir) {
                        midi_folders.insert(dir);
                    }
                }
            } else if ty.is_file() && document::supported(&p) {
                let Some(rel) = p.strip_prefix(root).unwrap().to_str() else {
                    continue;
                };
                let path = rel.replace(std::path::MAIN_SEPARATOR, "/");
                if safe(&path) {
                    if let Some(s) = super::file_metadata::FileStamp::read(&p) {
                        stamps.insert(path.clone(), s);
                    }
                    files.push(path)
                }
            }
        }
    }
    files.sort();
    folders.sort();
    Ok((files, folders, midi_folders.into_iter().collect(), stamps))
}
impl Catalog {
    pub fn load(prefs: &Path) -> Result<Self> {
        match fs::read(prefs.join("library-catalog.json")) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }
    pub(super) fn persist(&self, prefs: &Path) -> Result<()> {
        document::atomic(
            &prefs.join("library-catalog.json"),
            &serde_json::to_vec(self).map_err(|e| e.to_string())?,
        )
    }
    pub(super) fn owns(&self, lib: &Library, relative: &str) -> bool {
        let p = Path::new(relative);
        !self.libraries.iter().any(|l| {
            l.root
                .strip_prefix(&lib.root)
                .is_ok_and(|root| !root.as_os_str().is_empty() && p.starts_with(root))
        })
    }
    pub fn get(&self, id: &str) -> Result<&Library> {
        self.libraries
            .iter()
            .find(|l| l.id == id)
            .ok_or_else(|| "Library is not registered on this machine".into())
    }
}
impl Workspace {
    pub fn register_library(&mut self, path: &Path) -> Result<String> {
        let root = path.canonicalize().map_err(|e| e.to_string())?;
        if self.indexing.catalog != super::index_control::Mode::Enabled {
            return Err("Resume or start folder indexing in Libraries first.".into());
        }
        let index = scan(&root)?;
        let key = self.library_id(&root);
        self.publish_library(root, key.clone(), index)?;
        Ok(key)
    }
    fn library_id(&self, root: &Path) -> String {
        self.catalog
            .libraries
            .iter()
            .find(|l| l.root == root)
            .map(|l| l.id.clone())
            .unwrap_or_else(id)
    }
    fn publish_library(
        &mut self,
        root: PathBuf,
        key: String,
        (files, folders, midi_folders, stamps): Index,
    ) -> Result<()> {
        let l = Library {
            id: key.clone(),
            name: root
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            root,
            files,
            folders,
            midi_folders,
            file_stamps: Some(stamps),
        };
        let scanned = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        if self.catalog.get(&key).ok() != Some(&l) {
            let mut c = (*self.catalog).clone();
            if let Some(old) = c.libraries.iter_mut().find(|l| l.id == key) {
                *old = l
            } else {
                c.libraries.push(l)
            }
            c.last_scan.insert(key.clone(), scanned);
            let new_library = self.catalog.get(&key).is_err();
            c.persist(&self.prefs)?;
            let mut configure = || -> Result<()> {
                if new_library {
                    // Configure stages independently of their global worker holds.
                    fframes_embeddings::storage::Store::open(&self.prefs)
                        .and_then(|db| db.configure(&key, true, false))
                        .map_err(|e| e.to_string())?;
                    super::derived_tags::register_defaults(&self.prefs, &key)
                        .map_err(|e| e.to_string())?;
                    self.harmonic.enable_registered(&self.prefs, &key)?;
                }
                Ok(())
            };
            if let Err(err) = (configure)() {
                self.catalog.persist(&self.prefs)?;
                return Err(err);
            }
            self.catalog = c.into();
        } else {
            let mut catalog = (*self.catalog).clone();
            catalog.last_scan.insert(key.clone(), scanned);
            catalog.persist(&self.prefs)?;
            self.catalog = catalog.into();
        }
        self.analysis
            .schedule(self.catalog.clone(), key.clone(), true);
        self.metadata.schedule(self.catalog.clone(), key, true);
        self.refresh_browser()
    }
    pub fn remove_library(&mut self, key: &str) -> Result<()> {
        self.catalog.get(key)?;
        let mut cat = (*self.catalog).clone();
        cat.libraries.retain(|l| l.id != key);
        cat.last_scan.remove(key);
        cat.persist(&self.prefs)?;
        self.catalog = cat.into();
        self.pending.remove(key);
        self.dispatch_scans();
        self.scan_status.remove(key);
        for b in [
            &mut self.browser,
            &mut self.last_library_view,
            &mut self.saved_editor,
        ]
        .into_iter()
        .flatten()
        {
            if b.location.as_ref().is_some_and(|s| s.library == key) {
                b.location = None;
                b.scroll = 0.;
                b.pool_menu = false;
            }
            if b.selected.as_ref().is_some_and(|s| s.library == key) {
                b.selected = None;
            }
        }
        self.refresh_browser()
    }
    /// Refresh a registered folder in place. Never register a new library from a Refresh.
    pub(crate) fn refresh_library(&mut self, key: &str) -> Result<String> {
        let root = self.catalog.get(key)?.root.clone();
        if !root.is_dir() {
            return Err(
                "Library folder is offline. Reconnect its drive or use Locate folder.".into(),
            );
        }
        self.queue_scan(key.to_owned(), root)
    }
    pub fn start_scan(&mut self, path: &Path) -> Result<String> {
        let root = path.canonicalize().map_err(|e| format!("Cannot open {} ({e}). Check the folder location or reconnect its drive, then choose Refresh library.", path.display()))?;
        if !root.is_dir() {
            return Err("Choose a folder".into());
        }
        if let Some((id, _)) = self.pending.iter().find(|(_, v)| v.root == root) {
            return Ok(id.clone());
        }
        let key = self.library_id(&root);
        self.queue_scan(key, root)
    }
    pub fn relocate_library(&mut self, library: &str, path: &Path) -> Result<String> {
        self.catalog.get(library)?;
        let root = path
            .canonicalize()
            .map_err(|e| format!("Cannot open {} ({e})", path.display()))?;
        if !root.is_dir() {
            return Err("Choose a folder".into());
        }
        if self
            .catalog
            .libraries
            .iter()
            .any(|l| l.id != library && l.root == root)
            || self
                .pending
                .iter()
                .any(|(id, job)| id != library && job.root == root)
        {
            return Err(
                "That folder is already registered or being scanned as another library".into(),
            );
        }
        self.queue_scan(library.to_owned(), root)
    }
    fn queue_scan(&mut self, key: String, root: PathBuf) -> Result<String> {
        if let Some(job) = self.pending.get(&key) {
            return if job.root == root {
                Ok(key)
            } else {
                Err("A scan of this library is already running. Try again when it finishes.".into())
            };
        }
        if self.indexing.catalog != super::index_control::Mode::Enabled {
            return Err(
                "Folders and metadata indexing is on hold. Resume or start it in Libraries.".into(),
            );
        }
        self.enqueue_scan(key.clone(), root);
        self.dispatch_scans();
        Ok(key)
    }

    fn enqueue_scan(&mut self, key: String, root: PathBuf) {
        self.scan_status
            .insert(key.clone(), json!({"state":"queued","root":root}));
        self.pending.insert(
            key,
            ScanJob {
                root,
                queued: std::time::Instant::now(),
                worker: None,
                paused: Arc::new(AtomicBool::new(true)),
                cancelled: Default::default(),
            },
        );
    }

    pub(crate) fn refresh_all_libraries(&mut self) -> Result<()> {
        // Let the worker discover offline roots. Never probe every drive on the UI thread.
        if self.indexing.catalog != super::index_control::Mode::Enabled {
            return Err("Folders and metadata indexing is on hold.".into());
        }
        for l in &self.catalog.clone().libraries {
            if !self.pending.contains_key(&l.id) {
                self.enqueue_scan(l.id.clone(), l.root.clone());
            }
        }
        self.dispatch_scans();
        Ok(())
    }

    /// Keep an eligible scan running, otherwise pick the oldest unpaused request.
    pub(super) fn dispatch_scans(&mut self) {
        use super::index_control::{Group, Mode};
        let holds = self.catalog.holds.read().unwrap();
        let held =
            |key: &str| self.indexing.catalog != Mode::Enabled || holds.held(key, Group::Catalog);
        let next = self
            .pending
            .iter()
            .filter(|(id, _)| !held(id))
            .min_by_key(|(_, job)| (!job.running(), job.queued))
            .map(|(id, _)| id.clone());
        for (id, job) in &mut self.pending {
            let run = next.as_ref() == Some(id);
            job.paused.store(!run, Ordering::Release);
            self.scan_status.get_mut(id).unwrap()["state"] = json!(if run {
                "scanning"
            } else if held(id) {
                "paused"
            } else {
                "queued"
            });
        }
        let Some(job) = next.and_then(|id| self.pending.get_mut(&id)) else {
            return;
        };
        if job.worker.is_some() {
            return;
        }
        let root = job.root.clone();
        let paused = job.paused.clone();
        let cancelled = job.cancelled.clone();
        let slot = self.scan_slot.clone();
        job.worker = Some(std::thread::spawn(move || {
            // Release the slot at a pause checkpoint but retain the partial walk.
            let mut guard = None;
            scan_checked(&root, || {
                loop {
                    if paused.load(Ordering::Acquire) {
                        guard.take();
                        super::index_control::wait(&paused, &cancelled);
                    }
                    if cancelled.load(Ordering::Acquire) {
                        return Err("Stopped".into());
                    }
                    if guard.is_some() {
                        return Ok(());
                    }
                    // A hold may have changed while another walk released the slot.
                    guard = Some(slot.lock().unwrap_or_else(|e| e.into_inner()));
                }
            })
        }));
    }
    pub fn library_sample_metadata(&self, s: &Source) -> Result<Value> {
        let l = self.indexed_sample(s)?;
        let mut v = self.metadata.detail(l, &s.path);
        if let Some(fields) = self.enrichment.get(&l.id, &s.path) {
            v["additional_metadata"] = json!(fields);
        }
        Ok(v)
    }
    pub fn library_sample_analysis(&self, s: &Source) -> Result<Value> {
        let l = self.indexed_sample(s)?;
        self.analysis.analysis_detail(l, &s.path)
    }
    pub fn library_analysis_view(
        &self,
        source: &Source,
        slice: Option<usize>,
        summary_only: bool,
    ) -> Result<Value> {
        let mut v = analysis_view(self.library_sample_analysis(source)?, slice, summary_only)?;
        v["rhythm_timing"] = self.rhythm_timing(source);
        if slice.is_none()
            && let Some(db) = super::derived_features::open(self)
            && let Some(derived) = super::derived_features::cached(&db, &self.catalog, source)
            && let Some(feel) = derived["rhythm"].get("feel")
        {
            v["rhythmic_feel"] = feel.clone();
        }
        if let Some(tags) = super::derived_tags::AutoTags::open(&self.prefs)
            .and_then(|db| db.details(&self.catalog, source, slice))
        {
            v["clap_auto_tags"] = tags;
        }
        Ok(v)
    }
    fn indexed_sample(&self, s: &Source) -> Result<&Library> {
        let l = self.catalog.get(&s.library)?;
        if !safe(&s.path)
            || !self.catalog.owns(l, &s.path)
            || l.files.binary_search(&s.path).is_err()
        {
            return Err("Unknown indexed library sample".into());
        }
        Ok(l)
    }
    pub fn finish_scans(&mut self) -> bool {
        let done = self
            .pending
            .iter()
            .filter(|(_, job)| {
                job.running() && job.worker.as_ref().is_some_and(|h| h.is_finished())
            })
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>();
        let catalog_changed = !done.is_empty();
        let updated = catalog_changed;
        for key in done {
            let mut job = self.pending.remove(&key).unwrap();
            let root = job.root.clone();
            let h = job.worker.take().unwrap();
            let result = h
                .join()
                .unwrap_or_else(|_| Err("Index worker stopped".into()))
                .and_then(|data| self.publish_library(root.clone(), key.clone(), data));
            self.scan_status.insert(key,json!({"state":if result.is_ok(){"ready"}else{"failed"},"error":result.err(),"root":root}));
        }
        if catalog_changed {
            self.dispatch_scans();
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(2);
        let updated = self.analysis.poll(&self.catalog, deadline) || updated;
        let updated = self.metadata.poll(&self.catalog, deadline) || updated;
        if self.metadata.jobs_pending == 0 {
            self.analysis.derive_pending(&self.catalog);
        }
        if catalog_changed {
            let _ = self.refresh_browser();
        }
        if updated {
            if let Some(b) = &self.browser
                && let Some(source) = b.inspection["source"]
                    .as_str()
                    .and_then(|s| Source::parse(s).ok())
            {
                let revision = self
                    .catalog
                    .get(&source.library)
                    .ok()
                    .and_then(|l| l.file_stamps.as_ref()?.get(&source.path))
                    .copied();
                let previous = b.inspection["status"].as_str();
                let now = self
                    .catalog
                    .get(&source.library)
                    .ok()
                    .map(|l| self.analysis.status(l, &source.path));
                if b.inspection["source_stamp"] != json!(revision)
                    || previous != Some("ready") && now == Some("ready")
                {
                    let scroll = b.scroll;
                    if let Err(e) =
                        self.inspect_source(Some(source.spec()), None, None, Default::default())
                    {
                        self.detail.stop();
                        if let Some(b) = &mut self.browser {
                            b.inspection["status"] = json!("stale");
                            b.inspection["online"] = json!(false);
                            b.inspection["error"] = json!(e);
                        }
                    }
                    if let Some(b) = &mut self.browser {
                        b.scroll = scroll
                    }
                }
            }
        }
        let detail = self.poll_inspection();
        let processed = self.processing.poll();
        if processed || self.processing.busy() {
            for b in self.browser.iter_mut().chain(self.saved_editor.iter_mut()) {
                if b.processing_state["id"] == self.processing.state["id"] {
                    b.processing_state = self.processing.info();
                }
            }
        }
        let changed = std::mem::take(&mut *self.semantic.rescan.lock().unwrap());
        for id in changed {
            if !self.pending.contains_key(&id) {
                let _ = self.refresh_library(&id);
            }
        }
        self.harmonic.schedule(
            &self.prefs,
            &self.catalog,
            self.semantic.playback.clone(),
            self.indexing.harmonic,
        );
        let measured = std::mem::take(&mut self.analysis.measured);
        self.semantic.update(&self.prefs, &self.catalog, &measured);
        let corpus = self.corpus.poll();
        self.derived.update(
            &self.prefs,
            &self.catalog,
            &self.semantic,
            corpus
                && self.corpus.state["status"] == "complete"
                && matches!(
                    self.corpus.state["operation"].as_str(),
                    Some("fit_model" | "delete" | "delete_model")
                ),
            measured,
        );
        let mut semantic_changed = self
            .derived
            .dirty
            .swap(false, std::sync::atomic::Ordering::AcqRel);
        semantic_changed |= self
            .harmonic
            .dirty
            .swap(false, std::sync::atomic::Ordering::Relaxed);
        self.browser_search.progress_dirty |= updated || semantic_changed;
        if self.browser_search.progress_dirty
            && !self.browser_search.busy()
            && self
                .browser_search
                .last_progress
                .is_none_or(|last| last.elapsed().as_secs() >= 2)
        {
            self.browser_search.progress_dirty = false;
            self.browser_search.last_progress = Some(std::time::Instant::now());
            let _ = self.queue_browser_search(false, true);
        }
        if let Some(b) = &mut self.browser {
            let tags = self.derived.status();
            if b.tag_state != tags {
                b.tag_state = tags;
                semantic_changed = true;
            }
            if semantic_changed || b.harmonic_state["installed"] != self.harmonic.installed {
                b.harmonic_state = self.harmonic.status();
            }
            semantic_changed |= self.semantic.refresh_status(&mut b.semantic_state);
            semantic_changed |= b.apply_semantic_folders(
                &self.semantic.folders.lock().unwrap(),
                &self.derived.progress.lock().unwrap(),
                &self.harmonic.progress.lock().unwrap(),
            );
        }
        if corpus && let Some(b) = &mut self.browser {
            b.corpus_state = self.corpus.state.clone();
            if let Some(id) = b.corpus_state["result"]["deleted"].as_str() {
                if b.corpus_dataset.as_deref() == Some(id) {
                    b.corpus_dataset = None;
                    b.corpus_model = None
                } else if b.corpus_model.as_deref() == Some(id) {
                    b.corpus_model = None
                }
            }
            if let Some(h) = b.corpus_state["result"]["dataset"].as_str() {
                if b.corpus_dataset.as_deref() != Some(h) {
                    b.corpus_model = None
                }
                b.corpus_dataset = Some(h.to_owned());
            }
            if let Some(h) = b.corpus_state["result"]["model_id"].as_str() {
                b.corpus_model = Some(h.to_owned());
            }
        }
        self.poll_browser_search()
            || self.refresh_match()
            || updated
            || detail
            || corpus
            || processed
            || semantic_changed
    }
    pub fn tree(&self) -> Vec<Source> {
        let mut tree = vec![];
        for l in &self.catalog.libraries {
            tree.push(Source {
                library: l.id.clone(),
                path: String::new(),
            });
            let mut dirs: std::collections::BTreeSet<String> = l.folders.iter().cloned().collect();
            for f in &l.files {
                let mut path = f.as_str();
                while let Some((parent, _)) = path.rsplit_once('/') {
                    if !dirs.insert(parent.into()) {
                        break;
                    }
                    path = parent;
                }
            }
            tree.extend(
                dirs.into_iter()
                    .filter(|f| self.catalog.owns(l, f))
                    .map(|path| Source {
                        library: l.id.clone(),
                        path,
                    }),
            );
        }
        tree
    }
    /// Only the library browser and chat folder suggestions use the media tree.
    /// Keep the full index for explicit references and existing pool assignments.
    pub(crate) fn media_tree(&self) -> Vec<Source> {
        self.catalog.media_tree()
    }
    pub fn folder_scope(&self, path: &Path) -> Result<Source> {
        let p = path.canonicalize().map_err(|e| e.to_string())?;
        let l = self
            .catalog
            .libraries
            .iter()
            .filter(|l| p.starts_with(&l.root))
            .max_by_key(|l| l.root.components().count())
            .ok_or("Choose a folder inside a registered library")?;
        Ok(Source {
            library: l.id.clone(),
            path: p
                .strip_prefix(&l.root)
                .unwrap()
                .to_str()
                .ok_or("Unsupported path")?
                .replace(std::path::MAIN_SEPARATOR, "/"),
        })
    }
    pub(crate) fn request_library_action(
        &mut self,
        action: super::LibraryAction,
        library: Option<String>,
        source: Option<String>,
    ) -> Result<Value> {
        use super::LibraryAction::*;
        if self.library_dialog_status["state"] == "awaiting_user" {
            return Err("A library dialog is already awaiting your choice".into());
        }
        if action == Register {
            if library.is_some() {
                return Err("Register uses the folder you choose".into());
            }
        } else {
            self.catalog
                .get(library.as_deref().ok_or("Choose a registered library")?)?;
        }
        if action == Metadata {
            if !matches!(
                source.as_deref(),
                Some("csv" | "apple-content" | "logic-loops")
            ) {
                return Err("Choose csv or a detected metadata source".into());
            }
        } else if source.is_some() {
            return Err("Source applies only to metadata".into());
        }
        self.library_dialog_status =
            json!({"request_id":id(),"action":action,"library_id":library,"state":"awaiting_user"});
        self.library_dialog = Some(super::LibraryDialog {
            action,
            library,
            source,
        });
        Ok(self.library_dialog_status.clone())
    }
    pub fn list_libraries(&self) -> Value {
        json!({"last_library_action":self.library_dialog_status,"scans":self.scan_status,"libraries":self.catalog.libraries.iter().map(|l|json!({"id":l.id,"name":l.name,"root":l.root,"online":l.root.is_dir(),"indexed_files":l.files.len(),"audio_file_metadata_progress":self.metadata.progress(&self.catalog,l),"audio_file_analysis_progress":self.analysis.progress(&self.catalog,l)})).collect::<Vec<_>>()})
    }
    fn track_exists(&self, track: Option<&str>) -> Result<()> {
        let d = &self.song()?.doc;
        if track.is_some_and(|id| !d.arrangement.tracks.iter().any(|t| t.id == id)) {
            return Err("Unknown track".into());
        }
        Ok(())
    }
    pub fn track_roll_source(&self, track: &str) -> Result<TrackRollSource> {
        self.track_exists(Some(track))?;
        Ok(self
            .song()?
            .doc
            .pools
            .track_roll_sources
            .get(track)
            .copied()
            .unwrap_or_default())
    }
    pub fn set_semantic_roll(
        &mut self,
        track: &str,
        settings: super::semantic::Settings,
    ) -> Result<()> {
        settings.validate()?;
        self.track_exists(Some(track))?;
        if self
            .song()?
            .doc
            .arrangement
            .tracks
            .iter()
            .any(|t| t.id == track && t.state.locked)
        {
            return Err("Track is locked".into());
        }
        let mut next = self.revision()?;
        if next.pools.semantic_roll.get(track) == Some(&settings) {
            return Ok(());
        }
        next.kind = super::RevisionKind::LibrarySettings;
        next.pools.semantic_roll.insert(track.into(), settings);
        self.edit(next)
    }
    pub(super) fn prepare_track_roll_state(
        song: &fframes::SampleArrangement,
        cat: &mut Arc<Catalog>,
        pools: &mut Pools,
        tracks: &[String],
        change: &RollChange,
    ) -> Result<bool> {
        let ids = tracks.iter().cloned().collect::<BTreeSet<_>>();
        crate::edit_history::ArrangementEdit::validate_tracks(song, &ids)?;
        if let Some(t) = song
            .tracks
            .iter()
            .find(|t| ids.contains(&t.id) && t.state.locked)
        {
            return Err(format!(
                "Track {} is locked. No Roll settings changed.",
                t.id
            ));
        }
        let mut changed = false;
        for id in &ids {
            let source = match change {
                RollChange::Filter { filter, enabled } => {
                    changed |= pools.set_filter(id, *filter, *enabled);
                    continue;
                }
                RollChange::ResetFilters {} => {
                    changed |= pools.reset_filters(id);
                    continue;
                }
                RollChange::AutoTags { choice } => {
                    let choice = super::derived_tags::Choice::parse(choice)?;
                    let mut s = pools.semantic_roll.get(id).cloned().unwrap_or_default();
                    let before = s.clone();
                    choice.apply(&mut s);
                    s.validate()?;
                    if before != s {
                        pools.semantic_roll.insert(id.clone(), s);
                        changed = true;
                    }
                    continue;
                }
                RollChange::Source { source } => *source,
                other => {
                    let edit = match other {
                        RollChange::Only { folder } => {
                            PoolEdit::Replace(Some(vec![folder.clone()]))
                        }
                        RollChange::Inherit => PoolEdit::Replace(None),
                        RollChange::Folder { folder, included } => {
                            PoolEdit::Folder(folder.clone(), *included)
                        }
                        _ => unreachable!(),
                    };
                    changed |= Self::prepare_pool(Arc::make_mut(cat), pools, Some(id), edit)?;
                    TrackRollSource::AssignedPool
                }
            };
            if pools
                .track_roll_sources
                .get(id)
                .copied()
                .unwrap_or_default()
                != source
            {
                changed = true;
                if source == TrackRollSource::AssignedPool {
                    pools.track_roll_sources.remove(id);
                } else {
                    pools.track_roll_sources.insert(id.clone(), source);
                }
            }
        }
        Ok(changed)
    }
    pub fn set_track_roll_state(
        &mut self,
        tracks: &[String],
        change: &RollChange,
    ) -> Result<bool> {
        if let RollChange::Folder { folder, .. } = change
            && !self.tree().contains(folder)
        {
            return Err("Unknown registered folder".into());
        }
        let mut next = self.revision()?;
        let mut cat = self.catalog.clone();
        if !Self::prepare_track_roll_state(
            &self.song()?.doc.arrangement,
            &mut cat,
            &mut next.pools,
            tracks,
            change,
        )? {
            return Ok(false);
        }
        next.kind = super::RevisionKind::LibrarySettings;
        if !Arc::ptr_eq(&cat, &self.catalog) {
            cat.persist(&self.prefs)?;
        }
        self.edit(next)?;
        self.catalog = cat;
        Ok(true)
    }
    pub fn set_pool(&mut self, track: Option<&str>, scopes: Option<Vec<Source>>) -> Result<()> {
        self.write_pool(track, PoolEdit::Replace(scopes))
    }
    fn effective_assignment(&self, track: Option<&str>) -> Result<&Assignment> {
        self.track_exists(track)?;
        let p = &self.song()?.doc.pools;
        Ok(track.and_then(|t| p.tracks.get(t)).unwrap_or(&p.song))
    }
    pub fn set_folder_included(
        &mut self,
        track: Option<&str>,
        folder: Source,
        on: bool,
    ) -> Result<()> {
        if !self.tree().contains(&folder) {
            return Err("Unknown registered folder".into());
        }
        self.write_pool(track, PoolEdit::Folder(folder, on))
    }
    fn write_pool(&mut self, track: Option<&str>, edit: PoolEdit) -> Result<()> {
        self.track_exists(track)?;
        if track.is_some_and(|id| {
            self.current
                .as_ref()
                .unwrap()
                .doc
                .arrangement
                .tracks
                .iter()
                .any(|t| t.id == id && t.state.locked)
        }) {
            return Err("Track is locked".into());
        }
        let mut next = self.revision()?;
        next.kind = super::RevisionKind::LibrarySettings;
        let mut cat = (*self.catalog).clone();
        if !Self::prepare_pool(&mut cat, &mut next.pools, track, edit)? {
            return Ok(());
        }
        cat.persist(&self.prefs)?;
        self.edit(next)?;
        self.catalog = cat.into();
        Ok(())
    }
    pub(super) fn prepare_pool(
        cat: &mut Catalog,
        pools: &mut Pools,
        track: Option<&str>,
        edit: PoolEdit,
    ) -> Result<bool> {
        let (scopes, mut exclusions) = match edit {
            PoolEdit::Replace(scopes) => {
                for scope in scopes.iter().flatten() {
                    cat.validate_pool_folder(scope)?;
                }
                (scopes, vec![])
            }
            PoolEdit::Folder(folder, on) => {
                if !cat.pool_rules(pools, track).2 {
                    return Err(
                        "The saved pool is not approved on this computer. Open a registered folder and choose it as the new pool before editing individual folders.".into(),
                    );
                }
                let a = track
                    .and_then(|id| pools.tracks.get(id))
                    .unwrap_or(&pools.song);
                let Some((inc, exc)) = a.with_folder(folder.clone(), on) else {
                    return Ok(false);
                };
                if on {
                    cat.validate_pool_folder(&folder)?;
                }
                (Some(inc), exc)
            }
        };
        let assignment = if let Some(mut scopes) = scopes {
            scopes.sort();
            scopes.dedup();
            exclusions.sort();
            exclusions.dedup();
            let old = if let Some(t) = track {
                pools.tracks.get(t)
            } else {
                Some(&pools.song)
            };
            if old.is_some_and(|a| {
                a.scopes == scopes
                    && a.exclusions == exclusions
                    && cat
                        .excluded_grants
                        .get(&a.grant)
                        .map(Vec::as_slice)
                        .unwrap_or_default()
                        == exclusions
                    && (scopes.is_empty() || cat.grants.get(&a.grant) == Some(&scopes))
            }) {
                return Ok(false);
            }
            let grant = id();
            cat.grants.insert(grant.clone(), scopes.clone());
            if !exclusions.is_empty() {
                cat.excluded_grants
                    .insert(grant.clone(), exclusions.clone());
            }
            Some(Assignment {
                grant,
                scopes,
                exclusions,
            })
        } else {
            None
        };
        if let Some(t) = track {
            if let Some(a) = assignment {
                pools.tracks.insert(t.into(), a);
            } else {
                if pools.tracks.remove(t).is_none() {
                    return Ok(false);
                }
            }
        } else {
            pools.song = assignment.unwrap_or_default();
        }
        Ok(true)
    }
    pub(crate) fn resolved<'a>(
        &'a self,
        track: Option<&str>,
        overrides: Option<&'a [Source]>,
    ) -> Result<(&'static str, &'a [Source], bool)> {
        self.track_exists(track)?;
        if let Some(s) = overrides {
            if s.iter().any(|v| !safe(&v.path)) {
                return Err("Invalid override path".into());
            }
            return Ok(("request", s, true));
        }
        Ok(self.catalog.pool_rules(&self.song()?.doc.pools, track))
    }
    pub fn pool_info(&self, track: Option<&str>, overrides: Option<&[Source]>) -> Result<Value> {
        let (mode, scopes, approved) = self.resolved(track, overrides)?;
        Ok(self.catalog.describe_pool(
            mode,
            track,
            scopes,
            if overrides.is_some() {
                &[]
            } else {
                &self.effective_assignment(track)?.exclusions
            },
            approved,
        ))
    }
    pub fn search_pool(
        &self,
        track: Option<&str>,
        overrides: Option<&[Source]>,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value> {
        let (_, scopes, approved) = self.resolved(track, overrides)?;
        let exclusions = self.exclusions(track, overrides.is_some())?;
        self.search_rules(
            scopes,
            exclusions,
            approved,
            query,
            offset,
            limit,
            self.pool_info(track, overrides)?,
            (true, true),
            None,
        )
    }
    pub(super) fn search_rules(
        &self,
        scopes: &[Source],
        exclusions: &[Source],
        approved: bool,
        query: &str,
        offset: usize,
        limit: usize,
        pool: Value,
        (details, rhythm): (bool, bool),
        preferred: Option<(f64, f64)>,
    ) -> Result<Value> {
        Ok(self
            .search_pages(
                scopes,
                exclusions,
                approved,
                &[SearchPage {
                    query: query.into(),
                    preferred,
                    pack: None,
                    offset,
                    limit,
                }],
                pool,
                (details, rhythm),
                None,
            )?
            .remove(0))
    }

    // Share scope checks and cached file reads across independent musical roles.
    pub(super) fn search_pages(
        &self,
        scopes: &[Source],
        exclusions: &[Source],
        approved: bool,
        requests: &[SearchPage],
        pool: Value,
        (details, rhythm): (bool, bool),
        stop: Option<&AtomicBool>,
    ) -> Result<Vec<Value>> {
        #[derive(Default)]
        struct Page<'a> {
            matches: Vec<(
                &'a Library,
                &'a String,
                Option<&'a super::file_metadata::Record>,
                Option<usize>,
                Option<f64>,
            )>,
            eligible: usize,
            ready: usize,
            failed: usize,
            measured: usize,
            analysis_failed: usize,
            total: usize,
        }
        let mut pages = Vec::new();
        for request in requests {
            let query = &request.query;
            let q = super::library_filters::Query::parse(query)?;
            let derived = super::derived_tags::Filter::load(&self.prefs, &self.catalog, query)?;
            pages.push((q, derived, request, Page::default()));
        }
        if approved {
            for l in &self.catalog.libraries {
                let dirs = scopes
                    .iter()
                    .filter(|s| s.library == l.id && l.root.join(&s.path).is_dir())
                    .collect::<Vec<_>>();
                if dirs.is_empty() || !l.root.is_dir() {
                    continue;
                }
                for (index, f) in l.files.iter().enumerate() {
                    if index % 512 == 0 && stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
                        return Err("Cancelled".into());
                    }
                    if !requests.iter().any(|r| r.accepts(f))
                        || !self.catalog.owns(l, f)
                        || !dirs.iter().any(|s| under(f, &s.path))
                        || !included(scopes, exclusions, &l.id, f)
                    {
                        continue;
                    }
                    let r = self.metadata.get(l, f);
                    let analysis = self.analysis.get(l, f);
                    let extra = self.enrichment.get(&l.id, f);
                    for (q, derived, request, page) in &mut pages {
                        if !request.accepts(f) || derived.first(&l.id, f, None).is_none() {
                            continue;
                        }
                        page.eligible += 1;
                        if let Some(v) = analysis.filter(|v| v.stale_version.is_none()) {
                            if v.error.is_none() {
                                page.measured += 1
                            } else {
                                page.analysis_failed += 1
                            }
                        }
                        if let Some(v) = r {
                            if v.error.is_none() {
                                page.ready += 1
                            } else {
                                page.failed += 1
                            }
                        }
                        let Some(hit) = q.evaluate_sources(f, r, analysis, extra) else {
                            continue;
                        };
                        let preferred = request.preferred;
                        let Some(hit) = derived.first(&l.id, f, hit) else {
                            continue;
                        };
                        let bpm = if let Some((target, tolerance)) = preferred {
                            let Some(bpm) = super::library_filters::nearest_bpm(
                                r,
                                extra,
                                target - tolerance,
                                target + tolerance,
                                target,
                            ) else {
                                continue;
                            };
                            Some(bpm)
                        } else {
                            None
                        };
                        if preferred.is_some()
                            || (page.total >= request.offset
                                && page.matches.len() < request.limit.min(200))
                        {
                            page.matches.push((l, f, r, hit, bpm));
                        }
                        page.total += 1;
                    }
                }
            }
        }
        let summary_db = std::cell::OnceCell::new();
        let mut output = Vec::new();
        for (
            q,
            _,
            request,
            Page {
                mut matches,
                eligible,
                ready,
                failed,
                measured,
                analysis_failed,
                total,
            },
        ) in pages
        {
            let SearchPage {
                offset,
                limit,
                preferred,
                ..
            } = *request;
            let mut results = Vec::new();
            let mut bands_left = 5;
            // Keep catalogue order for ties and enrich only the requested page.
            let skip = if let Some((target, _)) = preferred {
                matches.sort_by(|a, b| {
                    (a.4.unwrap() - target)
                        .abs()
                        .total_cmp(&(b.4.unwrap() - target).abs())
                });
                offset
            } else {
                0
            };
            for (l, f, r, hit, bpm) in matches.into_iter().skip(skip).take(limit.min(200)) {
                let mut row = json!({"library":l.id,"path":f});
                if let Some(fields) = self.enrichment.get(&l.id, f) {
                    row["additional_metadata"] = json!(fields);
                }
                let tags = q.matched_tags(r);
                if !tags.is_empty() {
                    row["matched_tags"] = json!(tags);
                }
                if let Some(i) = hit {
                    row["first_matching_slice_index"] = json!(i);
                }
                let source = Source {
                    library: l.id.clone(),
                    path: f.clone(),
                };
                if details || rhythm {
                    let mut extra = json!({});
                    let db = summary_db.get_or_init(|| super::derived_features::open(self));
                    super::derived_features::attach(
                        self,
                        db.as_ref(),
                        &source,
                        &mut extra,
                        Some(&mut bands_left),
                    );
                    super::derived_features::include(&mut row, extra, details, rhythm);
                }
                if let Some(bpm) = bpm {
                    row["source_bpm"] = json!(bpm);
                }
                results.push(row);
            }
            output.push(
            json!({"pool":pool,"results":results,"total":total,"offset":offset,"audio_file_analysis_progress":{"total":eligible,"ready":measured,"failed":analysis_failed,"pending":eligible-measured-analysis_failed},"audio_file_metadata_progress":{"total":eligible,"ready":ready,"failed":failed,"pending":eligible-ready-failed}}),
        );
        }
        Ok(output)
    }
    pub(super) fn exclusions(&self, track: Option<&str>, explicit: bool) -> Result<&[Source]> {
        Ok(if explicit {
            &[]
        } else {
            &self.effective_assignment(track)?.exclusions
        })
    }
    pub fn candidate_path(
        &self,
        track: Option<&str>,
        overrides: Option<&[Source]>,
        s: &Source,
    ) -> Result<PathBuf> {
        self.check_candidate_scope(track, overrides, s)?;
        self.catalog.indexed_path(s)
    }
    /// Check local approval and folder rules without opening the source file.
    /// Cached reads still check index membership and deepest-root ownership.
    pub(super) fn check_candidate_scope(
        &self,
        track: Option<&str>,
        overrides: Option<&[Source]>,
        s: &Source,
    ) -> Result<()> {
        let (_, scopes, approved) = self.resolved(track, overrides)?;
        if !approved
            || !safe(&s.path)
            || !included(
                scopes,
                self.exclusions(track, overrides.is_some())?,
                &s.library,
                &s.path,
            )
        {
            return Err("Sample outside the effective pool".into());
        }
        Ok(())
    }
    pub fn import_candidate(
        &mut self,
        track: Option<&str>,
        overrides: Option<&[Source]>,
        s: Source,
    ) -> Result<String> {
        let p = self.candidate_path(track, overrides, &s)?;
        let song = self.current.as_mut().ok_or("Open a song")?;
        if let Some(a) = song
            .doc
            .assets
            .iter()
            .find(|a| a.origin.as_ref() == Some(&s) && song.media.get(&a.name).is_some())
        {
            let id = a.id.clone();
            if a.roll_sha256.is_some() {
                let mut doc = song.doc.clone();
                doc.assets
                    .iter_mut()
                    .find(|x| x.id == id)
                    .unwrap()
                    .roll_sha256 = None;
                song.save(doc)?;
                self.keep_import(&id);
            }
            return Ok(id);
        }
        let id = song.asset_copy_origin(&p, None, Some(s))?;
        self.keep_import(&id);
        self.reload = true;
        Ok(id)
    }
}
impl Source {
    pub fn parse(spec: &str) -> Result<Self> {
        let (library, path) = spec.split_once('/').unwrap_or((spec, ""));
        if library.is_empty() || !safe(path) {
            return Err("Expected LIBRARY_ID or LIBRARY_ID/subfolder".into());
        }
        Ok(Self {
            library: library.into(),
            path: path.into(),
        })
    }
    pub fn spec(&self) -> String {
        if self.path.is_empty() {
            self.library.clone()
        } else {
            format!("{}/{}", self.library, self.path)
        }
    }
}
#[derive(Debug, Clone, Default, Serialize)]
pub struct FolderProgress {
    #[serde(skip)]
    base_state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic: Option<super::semantic::progress::Folder>,
    pub harmonic: Option<super::semantic::progress::Folder>,
    pub derived: Option<super::semantic::progress::Folder>,
    pub total: usize,
    pub analysis_active: bool,
    pub metadata_active: bool,
    pub analysis_failed: usize,
    pub metadata_failed: usize,
    pub analysis_error: Option<String>,
    pub metadata_error: Option<String>,
    pub analyzed: usize,
    pub metadata: usize,
    pub failed: usize,
    pub pending: usize,
    pub state: &'static str,
}
impl Browser {
    fn apply_semantic_folders(
        &mut self,
        snapshot: &super::semantic::progress::Progress,
        tags: &super::semantic::progress::Progress,
        harmony: &super::semantic::progress::Progress,
    ) -> bool {
        if self.folder_generation
            == Some((snapshot.generation, tags.generation, harmony.generation))
        {
            return false;
        }
        self.folder_generation = Some((snapshot.generation, tags.generation, harmony.generation));
        for entry in self.entries.iter_mut().chain(self.current_folder.iter_mut()) {
            let Some(p) = &mut entry.folder_progress else {
                continue;
            };
            if p.state == "offline" {
                continue;
            }
            let tree = snapshot.libraries.get(&entry.source.library);
            let cached_only = tree.and_then(|t| t.get("")).is_some_and(|f| f.cached_only);
            let semantic = tree.and_then(|t| t.get(&entry.source.path));
            let derived = tags
                .libraries
                .get(&entry.source.library)
                .and_then(|t| t.get(&entry.source.path));
            use super::index_control::Mode;
            let held = |f: &super::semantic::progress::Folder, mode: Mode| {
                let mut f = f.clone();
                if mode != Mode::Enabled {
                    f.active_source = None;
                    f.paused = mode == Mode::Paused;
                }
                f
            };
            let sem_display = if cached_only {
                let mut f = semantic.cloned().unwrap_or_default();
                f.cached_only = true;
                f.total = p.total;
                Some(f)
            } else {
                semantic.map(|s| held(s, self.indexing.semantic))
            };
            let tag_display = derived.map(|s| held(s, self.indexing.tags));
            let semantic = sem_display.as_ref();
            let derived = tag_display.as_ref();
            let h = harmony
                .libraries
                .get(&entry.source.library)
                .and_then(|t| t.get(&entry.source.path))
                .map(|s| held(s, self.indexing.harmonic));
            if p.harmonic == h
                && p.semantic.as_ref() == semantic
                && p.derived.as_ref() == derived
                && self.indexing == Default::default()
            {
                continue;
            }
            p.semantic = semantic.cloned();
            p.derived = derived.cloned();
            p.state = p.base_state;
            let root = entry.source.path.is_empty();
            let existing = if root {
                format!(
                    "Analysis {}/{} · Metadata {}/{} · {} failed",
                    p.analyzed, p.total, p.metadata, p.total, p.failed
                )
            } else {
                String::new()
            };
            entry.metadata_summary = existing;
            if let Some(s) = semantic.filter(|s| !s.cached_only) {
                p.state = if s.active_source.is_some() || p.base_state == "working" {
                    "working"
                } else if s.failed > 0 || p.failed > 0 || p.base_state == "warning" {
                    "warning"
                } else if s.ready < s.total {
                    "queued"
                } else {
                    p.base_state
                };
                let mut label = s.label();
                if self.indexing.semantic == Mode::Stopped {
                    label.push_str(" · stopped");
                }
                if !entry.metadata_summary.is_empty() {
                    label.push_str(" · ");
                    label.push_str(&entry.metadata_summary);
                }
                entry.metadata_summary = label;
            }
            p.harmonic = h;
            if let Some(d) = &p.harmonic {
                let state = match self.indexing.harmonic {
                    Mode::Stopped => " stopped",
                    Mode::Paused => " paused",
                    Mode::Enabled => "",
                };
                if d.active_source.is_some() {
                    p.state = "working"
                } else if p.state != "working" {
                    if d.failed > 0 {
                        p.state = "warning"
                    } else if d.ready < d.total && p.state != "warning" {
                        p.state = "queued"
                    }
                }
                entry.metadata_summary = format!(
                    "Harmony {}/{}{state} · {}",
                    d.ready, d.total, entry.metadata_summary
                );
            }
            if let Some(d) = derived {
                if d.active_source.is_some() {
                    p.state = "working"
                }
                entry.metadata_summary = format!(
                    "Tags {}/{}{} · {}",
                    d.ready,
                    d.total,
                    if d.paused {
                        " paused"
                    } else if self.indexing.tags == Mode::Stopped {
                        " stopped"
                    } else {
                        ""
                    },
                    entry.metadata_summary
                );
            }
        }
        true
    }
}
impl Workspace {}
#[derive(Debug, Clone, Serialize)]
pub struct BrowserEntry {
    pub source: Source,
    pub name: String,
    pub metadata_summary: String,
    pub library_offline: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder_progress: Option<FolderProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_matching_slice_index: Option<usize>,
    pub membership: Option<&'static str>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum LibraryLayout {
    #[default]
    List,
    Grid,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum LibraryKind {
    #[default]
    Any,
    Folders,
    Files,
}
#[derive(Debug, Clone, Default, Serialize)]
pub struct Browser {
    pub kind: LibraryKind,
    #[serde(skip)]
    interactive_search: bool,
    pub search_pending: bool,
    pub editor: bool,
    pub source_label: String,
    pub processing_open: bool,
    pub processing_input: Value,
    pub missing_take_plugins: Vec<String>,
    pub processing_other: Value,
    pub processing_state: Value,
    pub plugin_adding_effect: bool,
    pub plugin_candidates: Option<Vec<String>>,
    pub plugin_draft: Value,
    pub plugin_info: Value,
    pub(crate) indexing: super::index_control::Controls,
    pub semantic_state: Value,
    pub harmonic_state: Value,
    pub tag_state: Value,
    #[serde(skip)]
    pub(super) folder_generation: Option<(u64, u64, u64)>,
    pub corpus_open: bool,
    pub corpus_dataset: Option<String>,
    pub corpus_model: Option<String>,
    pub corpus_state: Value,
    pub inspection: Value,
    #[serde(skip)]
    pub inspection_scroll: f32,
    pub match_search: Value,
    pub match_selected: Option<usize>,
    #[serde(skip)]
    pub match_saved_scroll: f32,
    pub track: Option<String>,
    pub query: String,
    pub search_error: Option<String>,
    pub location: Option<Source>,
    pub breadcrumbs: Vec<(Option<Source>, String)>,
    pub entries: Vec<BrowserEntry>,
    #[serde(skip)]
    pub current_folder: Option<BrowserEntry>,
    pub layout: LibraryLayout,
    pub scroll: f32,
    pub selected: Option<Source>,
    pub pool_menu: bool,
    #[serde(skip)]
    pub metadata_choices: Option<Value>,
    #[serde(skip)]
    saved_positions: BTreeMap<String, (f32, Option<Source>, String)>,
    #[serde(skip)]
    #[cfg(not(any(target_os = "macos", windows)))]
    listing_scroll: f32,
    pub pool: Value,
    pub track_roll_source: Option<TrackRollSource>,
}
impl Browser {
    pub(crate) fn inline_pool_menu(&self) -> bool {
        cfg!(not(any(target_os = "macos", windows))) && self.pool_menu
    }
    pub(crate) fn show_pool_menu(&mut self, open: bool) {
        if open != self.pool_menu {
            #[cfg(not(any(target_os = "macos", windows)))]
            if open {
                self.listing_scroll = self.scroll;
                self.scroll = 0.;
            } else {
                self.scroll = self.listing_scroll;
            }
            self.pool_menu = open;
        }
    }
}
impl Workspace {
    pub fn media_tab(&self) -> &'static str {
        match self.browser.as_ref() {
            Some(b) if b.editor => "editor",
            Some(_) => "libraries",
            None => "project",
        }
    }
    pub fn sample_editor(&self) -> Option<&Browser> {
        self.browser
            .as_ref()
            .filter(|b| b.editor)
            .or(self.saved_editor.as_ref())
    }
    pub(crate) fn left_browser(&self) -> Option<&Browser> {
        if self.media_tab() == "editor" {
            self.editor_from_libraries
                .then_some(self.last_library_view.as_ref())
                .flatten()
        } else {
            self.browser.as_ref()
        }
    }
    pub fn select_editor(&mut self) -> Result<()> {
        if self.media_tab() != "editor" {
            self.editor_from_libraries = self.browser.is_some();
            self.select_media_tab(false)?;
            let mut b = self.saved_editor.take().unwrap_or_default();
            b.editor = true;
            b.processing_open = b.inspection.is_null() || b.processing_open;
            if let Some(id) = b.processing_state["id"].as_str() {
                b.processing_state = self.processing.status(id).unwrap_or_default();
            }
            self.browser = Some(b);
        }
        Ok(())
    }
    pub fn select_media_tab(&mut self, libraries: bool) -> Result<()> {
        if self.media_tab() == "editor" {
            self.detail.stop();
            if let Some(b) = &mut self.browser
                && b.inspection["detail"]["status"] == "running"
            {
                b.inspection["detail"] = json!({"status":"cancelled"});
            }
            self.saved_editor = self.browser.take();
        }
        if libraries && self.browser.is_none() {
            self.browser = Some(self.last_library_view.take().unwrap_or_default());
            self.refresh_browser()?;
        } else if !libraries && self.browser.is_some() {
            self.detail.stop();
            if let Some(b) = &mut self.browser
                && b.inspection["detail"]["status"] == "running"
            {
                b.inspection["detail"] = json!({"status":"cancelled"});
            }
            self.last_library_view = self.browser.take();
        }
        Ok(())
    }
    pub fn library_browser(
        &mut self,
        open: bool,
        track: Option<String>,
        query: String,
    ) -> Result<()> {
        self.library_browser_kind(open, track, query, None)
    }
    pub fn library_browser_kind(
        &mut self,
        open: bool,
        track: Option<String>,
        query: String,
        kind: Option<LibraryKind>,
    ) -> Result<()> {
        if !open {
            return self.select_media_tab(false);
        }
        self.track_exists(track.as_deref())?;
        self.select_media_tab(true)?;
        let b = self.browser.as_mut().unwrap();
        let kind = kind.unwrap_or(b.kind);
        if b.query != query || b.kind != kind {
            b.kind = kind;
            b.scroll = 0.;
            b.selected = None;
        }
        b.interactive_search = false;
        b.search_pending = false;
        b.track = track;
        b.query = query;
        self.refresh_browser()
    }
    pub fn navigate_folder(&mut self, folder: Option<Source>) -> Result<()> {
        if self.media_tab() == "editor" {
            self.select_media_tab(true)?;
        }
        if folder.as_ref().is_some_and(|s| !self.tree().contains(s)) {
            return Err("Unknown library folder".into());
        }
        let b = self.browser.as_mut().ok_or("Open Libraries first")?;
        if !b.inspection.is_null() {
            self.detail.stop();
            b.inspection = Value::Null;
            b.scroll = b.inspection_scroll;
        }
        b.interactive_search = false;
        b.search_pending = false;
        let key = |s: &Option<Source>| s.as_ref().map(Source::spec).unwrap_or_default();
        if let Some(child) = &folder
            && b.entries
                .iter()
                .any(|e| e.membership.is_some() && &e.source == child)
        {
            b.selected = Some(child.clone());
        }
        b.show_pool_menu(false);
        b.saved_positions.insert(
            key(&b.location),
            (b.scroll, b.selected.clone(), b.query.clone()),
        );
        (b.scroll, b.selected, b.query) = b
            .saved_positions
            .get(&key(&folder))
            .cloned()
            .unwrap_or_default();
        b.current_folder = folder.as_ref().and_then(|source| {
            b.entries.iter().find(|entry| entry.membership.is_some() && &entry.source == source).cloned()
        });
        b.location = folder;

        self.refresh_browser()
    }
    pub fn refresh_browser(&mut self) -> Result<()> {
        let Some(b) = &self.browser else {
            return Ok(());
        };
        if b.editor {
            return Ok(());
        }
        self.browser_search.cancel.store(true, Ordering::Relaxed);
        if b.interactive_search {
            self.queue_browser_search(false, false)?;
            return Ok(());
        }
        let folder = b.location.as_ref();
        let a = self.effective_assignment(b.track.as_deref())?;
        let pool = self.pool_info(b.track.as_deref(), None)?;
        let roll = b
            .track
            .as_deref()
            .map(|t| self.track_roll_source(t))
            .transpose()?;
        let mut crumbs = vec![(None, "Libraries".into())];
        if let Some(s) = folder {
            let l = self.catalog.get(&s.library)?;
            let mut dir = Source {
                library: l.id.clone(),
                path: String::new(),
            };
            crumbs.push((Some(dir.clone()), l.name.clone()));
            for part in s.path.split('/').filter(|s| !s.is_empty()) {
                if !dir.path.is_empty() {
                    dir.path.push('/');
                }
                dir.path.push_str(part);
                crumbs.push((Some(dir.clone()), part.into()));
            }
        }
        let data = SearchData {
            catalog: &self.catalog,
            analysis: &self.analysis,
            metadata: &self.metadata,
            enrichment: &self.enrichment,
        };
        let result = data.entries(&self.prefs, folder, &b.query, b.kind, a, None);
        let entries = match result {
            Ok(v) => v,
            Err(e) => {
                let b = self.browser.as_mut().unwrap();
                b.search_error = Some(e);
                b.entries.clear();
                return Ok(());
            }
        };
        let b = self.browser.as_mut().unwrap();
        b.search_error = None;
        b.entries = entries;
        b.harmonic_state = self.harmonic.status();
        b.folder_generation = None;
        b.indexing = self.indexing;
        b.apply_semantic_folders(
            &self.semantic.folders.lock().unwrap(),
            &self.derived.progress.lock().unwrap(),
            &self.harmonic.progress.lock().unwrap(),
        );
        b.breadcrumbs = crumbs;
        b.pool = pool;
        b.track_roll_source = roll;
        Ok(())
    }
    pub fn pool_label(&self, t: Option<&str>) -> String {
        let Ok((mode, s, approved)) = self.resolved(t, None) else {
            return "Libraries".into();
        };
        let names = s
            .iter()
            .map(|r| {
                let n = self
                    .catalog
                    .get(&r.library)
                    .map_or("Unregistered", |l| l.name.as_str());
                if r.path.is_empty() {
                    n.into()
                } else {
                    format!("{n}/{}", r.path)
                }
            })
            .collect::<Vec<String>>();
        format!(
            "{} · {}{}",
            if mode == "song" {
                "Song pool"
            } else {
                "Track pool"
            },
            if names.is_empty() {
                "None".into()
            } else {
                names.join(", ")
            },
            if approved { "" } else { " (unapproved)" }
        )
    }
}
pub fn parse(scopes: &[String]) -> Result<Vec<Source>> {
    scopes.iter().map(|s| Source::parse(s)).collect()
}

impl Catalog {
    fn media_tree(&self) -> Vec<Source> {
        let mut out = vec![];
        for l in &self.libraries {
            let mut dirs = BTreeSet::from([String::new()]);
            let audio_dirs = l
                .files
                .iter()
                .filter_map(|file| file.rsplit_once('/').map(|v| v.0));
            for dir in audio_dirs.chain(l.midi_folders.iter().map(String::as_str)) {
                if dirs.contains(dir) || !browsable_dir(dir) || !self.owns(l, dir) {
                    continue;
                }
                let mut current = dir;
                while !current.is_empty() && dirs.insert(current.to_owned()) {
                    current = current.rsplit_once('/').map_or("", |v| v.0);
                }
            }
            out.extend(dirs.into_iter().map(|path| Source {
                library: l.id.clone(),
                path,
            }));
        }
        out
    }
}

struct SearchData<'a> {
    catalog: &'a Catalog,
    analysis: &'a super::file_metadata::FileCache,
    metadata: &'a super::file_metadata::FileCache,
    enrichment: &'a super::metadata_sources::Store,
}
impl SearchData<'_> {
    fn folder_progress(&self, l: &Library, dir: &str, offline: bool) -> Option<FolderProgress> {
        if offline {
            return Some(FolderProgress {
                state: "offline",
                ..Default::default()
            });
        }
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        let start = l.files.partition_point(|p| p < &prefix);
        let mut v = FolderProgress::default();
        v.analysis_active = self.analysis.working_under(&l.id, dir);
        v.metadata_active = self.metadata.working_under(&l.id, dir);
        v.analysis_error = self
            .analysis
            .worker_error(&l.id)
            .map(|e| format!("Library worker: {e}"));
        v.metadata_error = self
            .metadata
            .worker_error(&l.id)
            .map(|e| format!("Library worker: {e}"));
        for p in l.files[start..]
            .iter()
            .take_while(|p| p.starts_with(&prefix))
            .filter(|p| self.catalog.owns(l, p))
        {
            let a = self
                .analysis
                .get(l, p)
                .filter(|r| r.stale_version.is_none());
            let m = self
                .metadata
                .get(l, p)
                .filter(|r| r.stale_version.is_none());
            if let Some(error) = a.and_then(|r| r.error.as_ref()) {
                v.analysis_failed += 1;
                v.analysis_error
                    .get_or_insert_with(|| format!("{p} · {error}"));
            }
            if let Some(error) = m.and_then(|r| r.error.as_ref()) {
                v.metadata_failed += 1;
                v.metadata_error
                    .get_or_insert_with(|| format!("{p} · {error}"));
            }
            v.total += 1;
            v.analyzed += usize::from(a.is_some_and(|r| r.error.is_none()));
            v.metadata += usize::from(m.is_some_and(|r| r.error.is_none()));
            v.failed += usize::from(
                a.is_some_and(|r| r.error.is_some()) || m.is_some_and(|r| r.error.is_some()),
            );
            v.pending += usize::from(a.is_none() || m.is_none());
        }
        if v.total == 0 {
            return None;
        }
        v.state = if v.pending > 0
            && (self.analysis.working_under(&l.id, dir) || self.metadata.working_under(&l.id, dir))
        {
            "working"
        } else if self.analysis.worker_failed(&l.id) || self.metadata.worker_failed(&l.id) {
            "warning"
        } else if v.pending > 0 {
            "queued"
        } else if v.failed > 0 {
            "warning"
        } else {
            "complete"
        };
        v.base_state = v.state;
        Some(v)
    }
    fn entries(
        &self,
        prefs: &Path,
        folder: Option<&Source>,
        text: &str,
        kind: LibraryKind,
        a: &Assignment,
        cancel: Option<&AtomicBool>,
    ) -> Result<Vec<BrowserEntry>> {
        let query = super::library_filters::Query::parse(text)?;
        let derived = super::derived_tags::Filter::load(prefs, self.catalog, text)?;
        let mut entries = vec![];
        let mut offline = BTreeMap::new();
        let mut add = |s: Source, is_dir: bool, root_name: &str| {
            if derived.first(&s.library, &s.path, None).is_none() {
                return;
            }
            let relative = match folder {
                Some(f) if f != &s && contains(f, &s.library, &s.path) => {
                    if f.path.is_empty() {
                        s.path.as_str()
                    } else {
                        &s.path[f.path.len() + 1..]
                    }
                }
                None => s.path.as_str(),
                _ => return,
            };
            if query.is_empty() {
                if folder.is_none() && !s.path.is_empty() || relative.contains('/') {
                    return;
                }
            }
            let name = if s.path.is_empty() {
                root_name.to_string()
            } else if folder.is_none() {
                format!("{root_name}/{relative}")
            } else {
                relative.into()
            };
            let l = self.catalog.get(&s.library).expect("registered library");
            let record = (!is_dir).then(|| self.metadata.get(l, &s.path)).flatten();
            let measured = if is_dir {
                None
            } else {
                self.analysis
                    .get(l, &s.path)
                    .filter(|r| r.stale_version.is_none())
                    .and_then(|r| r.nearest_midi_note)
            };
            let Some(hit) = query.evaluate_sources(
                &name,
                record,
                if is_dir {
                    None
                } else {
                    self.analysis.get(l, &s.path)
                },
                self.enrichment.get(&l.id, &s.path),
            ) else {
                return;
            };
            let Some(hit) = derived.first(&s.library, &s.path, hit) else {
                return;
            };
            let membership = is_dir.then(|| a.folder_state(&s));
            // Check each visible library once, even for large cross-library searches.
            let library_offline = *offline.entry(&l.id).or_insert_with(|| !l.root.is_dir());
            let progress = is_dir
                .then(|| self.folder_progress(l, &s.path, library_offline))
                .flatten();
            entries.push(BrowserEntry {
                source: s.clone(),
                name,
                membership,
                first_matching_slice_index: hit,
                library_offline,
                metadata_summary: if library_offline {
                    if s.path.is_empty() {
                        "Offline · Open library to locate folder…".into()
                    } else {
                        "Offline · Library folder unavailable".into()
                    }
                } else if is_dir && relative.is_empty() {
                    progress.as_ref().map_or_else(String::new, |p| {
                        format!(
                            "Analysis {}/{} · Metadata {}/{} · {} failed",
                            p.analyzed, p.total, p.metadata, p.total, p.failed
                        )
                    })
                } else if is_dir {
                    String::new()
                } else {
                    format!(
                        "{}{} · Analysis {}",
                        if hit.is_some() {
                            "Matching hit · "
                        } else if query.matched_pitch(measured) {
                            "Measured note · "
                        } else {
                            ""
                        },
                        record.map_or_else(|| "Metadata pending".into(), |r| r.summary()),
                        self.analysis.status(l, &s.path)
                    )
                },
                folder_progress: progress,
            });
        };
        for s in self.catalog.media_tree() {
            if !text.trim().is_empty() && kind == LibraryKind::Files {
                break;
            }
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return Ok(vec![]);
            }
            let l = self.catalog.get(&s.library)?;
            add(s, true, &l.name);
        }
        for l in &self.catalog.libraries {
            if !text.trim().is_empty() && kind == LibraryKind::Folders {
                break;
            }
            if folder.is_none() && query.is_empty() || folder.is_some_and(|s| s.library != l.id) {
                continue;
            }
            for (i, f) in l.files.iter().enumerate() {
                if i % 128 == 0 && cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                    return Ok(vec![]);
                }
                if query.is_empty()
                    && folder
                        .is_some_and(|s| f.rsplit_once('/').map_or("", |(dir, _)| dir) != s.path)
                {
                    continue;
                }
                if self.catalog.owns(l, f)
                    && f.rsplit_once('/')
                        .is_none_or(|(parent, _)| browsable_dir(parent))
                {
                    add(
                        Source {
                            library: l.id.clone(),
                            path: f.clone(),
                        },
                        false,
                        &l.name,
                    );
                }
            }
        }
        entries.sort_by_cached_key(|v| {
            (
                v.membership.is_none(),
                v.name.to_lowercase(),
                v.source.clone(),
            )
        });
        Ok(entries)
    }
}
type SearchKey = (String, Option<String>, Option<Source>, String, LibraryKind);
#[derive(Debug, Default)]
pub(super) struct SearchWorker {
    active: Option<(
        SearchKey,
        std::thread::JoinHandle<Result<(Vec<BrowserEntry>, Option<BrowserEntry>)>>,
    )>,
    queued: bool,
    pub(super) progress_dirty: bool,
    last_progress: Option<std::time::Instant>,
    cancel: Arc<AtomicBool>,
}
impl SearchWorker {
    pub(super) fn busy(&self) -> bool {
        self.active.is_some()
    }
}
impl Workspace {
    fn search_key(&self) -> Option<SearchKey> {
        let b = self.browser.as_ref()?;
        (!b.editor).then(|| {
            (
                self.session.clone(),
                b.track.clone(),
                b.location.clone(),
                b.query.clone(),
                b.kind,
            )
        })
    }
    pub(crate) fn type_library_query(&mut self, text: String) -> Result<()> {
        let b = self.browser.as_mut().ok_or("Open Libraries first")?;
        b.query = text;
        b.interactive_search = true;
        b.scroll = 0.;
        b.selected = None;
        b.search_error = None;
        b.entries.clear();
        b.search_pending = true;
        self.queue_browser_search(true, false)
    }
    fn queue_browser_search(&mut self, typed: bool, progress_only: bool) -> Result<()> {
        let Some(key) = self.search_key() else {
            return Ok(());
        };
        if self.browser_search.active.is_some() {
            if typed {
                self.browser_search.cancel.store(true, Ordering::Relaxed);
            }
            self.browser_search.queued = true;
            return Ok(());
        }
        let cat = self.catalog.clone();
        let meta = self.metadata.search_snapshot();
        let analysis = self.analysis.search_snapshot();
        let prefs = self.prefs.clone();
        let enrichment = self.enrichment.clone();
        let folder = key.2.clone();
        let query = key.3.clone();
        let kind = key.4;
        let a = self.effective_assignment(key.1.as_deref())?.clone();
        if !progress_only {
            let pool = self.pool_info(key.1.as_deref(), None)?;
            let roll = key
                .1
                .as_deref()
                .map(|t| self.track_roll_source(t))
                .transpose()?;
            let b = self.browser.as_mut().unwrap();
            b.pool = pool;
            b.track_roll_source = roll;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.browser_search.cancel = cancel.clone();
        self.browser_search.active = Some((
            key,
            std::thread::Builder::new()
                .name("library-search".into())
                .spawn(move || {
                    let data = SearchData {
                        catalog: &cat,
                        metadata: &meta,
                        analysis: &analysis,
                        enrichment: &enrichment,
                    };
                    let rows =
                        data.entries(&prefs, folder.as_ref(), &query, kind, &a, Some(&cancel))?;
                    let current = folder
                        .filter(|_| query.is_empty() && !cancel.load(Ordering::Relaxed))
                        .and_then(|source| {
                            let lib = cat.get(&source.library).ok()?;
                            let library_offline = !lib.root.is_dir();
                            Some(BrowserEntry {
                                name: source.path.rsplit('/').next().filter(|n| !n.is_empty())
                                    .unwrap_or(&lib.name).to_owned(),
                                folder_progress: data.folder_progress(lib, &source.path, library_offline),
                                source,
                                library_offline,
                                membership: None,
                                first_matching_slice_index: None,
                                metadata_summary: String::new(),
                            })
                        });
                    Ok((rows, current))
                })
                .map_err(|e| e.to_string())?,
        ));
        Ok(())
    }
    fn poll_browser_search(&mut self) -> bool {
        if !self
            .browser_search
            .active
            .as_ref()
            .is_some_and(|(_, h)| h.is_finished())
        {
            return false;
        }
        let (key, h) = self.browser_search.active.take().unwrap();
        let result = h
            .join()
            .unwrap_or_else(|_| Err("Library search worker stopped".into()));
        if !self.browser_search.cancel.load(Ordering::Relaxed)
            && self.search_key().as_ref() == Some(&key)
        {
            let b = self.browser.as_mut().unwrap();
            b.search_pending = false;
            b.folder_generation = None;
            b.indexing = self.indexing;
            b.harmonic_state = self.harmonic.status();
            match result {
                Ok((rows, current)) => {
                    b.current_folder = current;
                    b.entries = rows;
                    b.search_error = None
                }
                Err(e) => {
                    b.entries.clear();
                    b.search_error = Some(e)
                }
            }
            b.apply_semantic_folders(
                &self.semantic.folders.lock().unwrap(),
                &self.derived.progress.lock().unwrap(),
                &self.harmonic.progress.lock().unwrap(),
            );
        }
        if std::mem::take(&mut self.browser_search.queued)
            && let Err(e) = self.queue_browser_search(false, false)
            && let Some(b) = self.browser.as_mut()
        {
            b.search_error = Some(e);
            b.search_pending = false;
        }
        true
    }
}

impl Catalog {
    pub(crate) fn indexed_path(&self, s: &Source) -> Result<PathBuf> {
        let l = self.get(&s.library)?;
        if !self.owns(l, &s.path) || l.files.binary_search(&s.path).is_err() {
            return Err("Sample not indexed".into());
        }
        let p = l.root.join(&s.path);
        if p.canonicalize().ok().as_ref() != Some(&p) || !p.is_file() {
            return Err("Library sample is missing or moved".into());
        }
        Ok(p)
    }
}

impl Catalog {
    pub(super) fn validate_pool_folder(&self, s: &Source) -> Result<()> {
        let l = self.get(&s.library)?;
        let path = l.root.join(&s.path);
        if !safe(&s.path)
            || !self.owns(l, &s.path)
            || !path.is_dir()
            || path.canonicalize().ok().as_ref() != Some(&path)
        {
            return Err(format!(
                "Library folder unavailable: {}. Check that the drive is connected and the folder still exists, then refresh the library.",
                path.display()
            ));
        }
        Ok(())
    }
    pub(super) fn describe_pool(
        &self,
        mode: &str,
        track: Option<&str>,
        scopes: &[Source],
        exclusions: &[Source],
        approved: bool,
    ) -> Value {
        let rows: Vec<_> = scopes.iter().map(|s| {
            let l = self.get(&s.library).ok();
            let state = match l {
                None => "unknown_library",
                Some(lib) if !lib.root.is_dir() => "library_offline",
                Some(lib) if !safe(&s.path) || !self.owns(lib, &s.path) || !lib.root.join(&s.path).is_dir() => "folder_unavailable",
                Some(_) => "online",
            };
            json!({"library":s.library,"path":s.path,"name":l.map(|l|&l.name),"online":state=="online","status":state})
        }).collect();
        json!({"mode":mode,"track_id":track,"approved":approved,"empty":rows.is_empty(),"inherited":mode=="song" && track.is_some(),"exclusions":exclusions,"scopes":rows})
    }
    pub(super) fn pool_rules<'a>(
        &self,
        pools: &'a Pools,
        track: Option<&str>,
    ) -> (&'static str, &'a [Source], bool) {
        let (mode, a) = track
            .and_then(|id| pools.tracks.get(id))
            .map_or(("song", &pools.song), |a| ("track", a));
        (
            mode,
            &a.scopes,
            a.scopes.is_empty()
                || (self.grants.get(&a.grant) == Some(&a.scopes)
                    && self
                        .excluded_grants
                        .get(&a.grant)
                        .map(Vec::as_slice)
                        .unwrap_or_default()
                        == a.exclusions),
        )
    }
}

pub(super) fn analysis_view(
    mut result: Value,
    slice: Option<usize>,
    summary_only: bool,
) -> Result<Value> {
    if slice.is_some() && summary_only {
        return Err("Choose one slice or a whole-file summary".into());
    }
    if let Some(data) = result["audio_file_analysis"].as_object_mut() {
        if let Some(index) = slice {
            let s = data
                .get_mut("slices")
                .and_then(|s| s.get_mut(index))
                .ok_or("Slice index unavailable for this record")?
                .take();
            data.remove("slices");
            data.remove("families");
            data.insert("slice".into(), s);
        } else if summary_only {
            data.remove("slices");
        }
        if let Some(f) = data.get_mut("families") {
            crate::projects::note::annotate(f);
        }
        if let Some(f) = data.get_mut("slice").and_then(|s| s.get_mut("families")) {
            crate::projects::note::annotate(f);
        }
        for s in data
            .get_mut("slices")
            .and_then(|s| s.as_array_mut())
            .into_iter()
            .flatten()
        {
            if let Some(f) = s.get_mut("families") {
                crate::projects::note::annotate(f);
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod package_audio_tests {
    use super::*;
    fn wait_browser(w: &mut Workspace) {
        let started = std::time::Instant::now();
        while w.browser_search.busy() {
            w.poll_browser_search();
            assert!(started.elapsed().as_secs() < 30);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn latest_typed_query_wins_and_navigation_discards_old_results() {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = Workspace::for_export(tmp.path().join("prefs")).unwrap();
        w.open(crate::projects::document::new_project(&tmp.path().join("Song")).unwrap())
            .unwrap();
        Arc::make_mut(&mut w.catalog).libraries.push(Library {
            id: "L".into(),
            name: "Pack".into(),
            root: tmp.path().into(),
            files: vec!["Drums/Kick.wav".into(), "Pad.wav".into()],
            folders: vec![],
            midi_folders: vec![],
            file_stamps: None,
        });
        w.library_browser(true, None, "".into()).unwrap();
        for q in ["k", "kick", "pad"] {
            w.type_library_query(q.into()).unwrap();
        }
        wait_browser(&mut w);
        let b = w.browser.as_ref().unwrap();
        assert!(!b.search_pending);
        assert_eq!(b.entries.len(), 1);
        assert_eq!(b.entries[0].source.path, "Pad.wav");
        w.type_library_query("kick".into()).unwrap();
        w.navigate_folder(Some(Source {
            library: "L".into(),
            path: "Drums".into(),
        }))
        .unwrap();
        wait_browser(&mut w);
        assert_eq!(w.browser.as_ref().unwrap().entries[0].name, "Kick.wav");
    }

    #[test]
    #[ignore = "run on a disposable copy of a cached library profile and song"]
    fn benchmark_browser_search() {
        use std::time::{Duration, Instant};
        let home = PathBuf::from(std::env::var("FFRAMES_BROWSER_BENCH").unwrap());
        let mut w = Workspace::new(home.join("profile")).unwrap();
        w.open(super::super::document::Loaded::open(&home.join("song")).unwrap())
            .unwrap();
        let until = Instant::now() + Duration::from_secs(60);
        while (w.analysis.jobs_pending > 0 || w.metadata.jobs_pending > 0) && Instant::now() < until
        {
            w.finish_scans();
            std::thread::sleep(Duration::from_millis(4));
        }
        let folder = w
            .catalog
            .libraries
            .iter()
            .find(|l| l.name == "Logic Pro Library.bundle")
            .unwrap();
        let folder = Source {
            library: folder.id.clone(),
            path: String::new(),
        };
        w.library_browser(true, None, "".into()).unwrap();
        w.navigate_folder(Some(folder)).unwrap();
        for run in 0..5 {
            for q in ["k", "ki", "kic", "kick", "Hollow Echoes"] {
                let t = Instant::now();
                w.library_browser(true, None, q.into()).unwrap();
                let sync = t.elapsed().as_secs_f64() * 1000.;
                let expected: Vec<_> = w
                    .browser
                    .as_ref()
                    .unwrap()
                    .entries
                    .iter()
                    .map(|e| e.source.clone())
                    .collect();
                let t = Instant::now();
                w.type_library_query(q.into()).unwrap();
                let dispatch = t.elapsed().as_secs_f64() * 1000.;
                wait_browser(&mut w);
                let total = t.elapsed().as_secs_f64() * 1000.;
                assert!(
                    w.browser
                        .as_ref()
                        .unwrap()
                        .entries
                        .iter()
                        .map(|e| &e.source)
                        .eq(expected.iter())
                );
                println!(
                    "SEARCH {run} {q:?} {} {sync:.2} {dispatch:.2} {total:.2}",
                    expected.len()
                );
            }
        }
    }

    #[test]
    fn directory_hints_keep_midi_out_of_sample_candidates() {
        let tmp = tempfile::tempdir().unwrap();
        for name in [
            "Patterns/Drums/Kick.MID",
            "Patterns/Bass/line.midi",
            "Settings/info.plist",
            "Toy.patch/prelisten.caf",
            "Song.logicx/Media/hit.wav",
        ] {
            let file = tmp.path().join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, []).unwrap();
        }
        let (audio, _, midi, _) = scan(tmp.path()).unwrap();
        assert_eq!(midi, ["Patterns/Bass", "Patterns/Drums"]);
        assert_eq!(audio.len(), 2); // Existing pool assignments retain their underlying sources.
        assert!(
            audio
                .iter()
                .all(|p| !browsable_dir(p.rsplit_once('/').unwrap().0))
        );
        assert!(browsable_dir("Logic Pro Library.bundle/Apple Loops"));
    }
    #[test]
    fn package_root_scans_and_decodes_stereo_caf() {
        let temp = tempfile::tempdir().unwrap();
        let package = temp.path().join("Test.bundle");
        let dir = package.join("Contents/Resources");
        fs::create_dir_all(&dir).unwrap();
        let sound = dir.join("Tone.CAF");
        fs::write(&sound, include_bytes!("../../tests/fixtures/tone.caf")).unwrap();
        fs::write(dir.join("Info.plist"), b"").unwrap();
        let (files, _, _, _) = scan(&package).unwrap();
        assert_eq!(files, ["Contents/Resources/Tone.CAF"]);
        let (properties, _) =
            fframes::media::audio_file_metadata::read_audio_file_metadata(&sound).unwrap();
        assert_eq!(properties.container, "caf");
        assert_eq!((properties.sample_rate_hz, properties.channels), (48000, 2));
        let fframes::AudioData::Preloaded(audio) = document::decode(&sound).unwrap() else {
            panic!("expected decoded audio")
        };
        assert_eq!(audio.sample_rate, 48000);
        assert_eq!(audio.samples.len(), 480);
        assert!(audio.samples.iter().any(|x| x.abs() > 0.01));
        assert_eq!(audio.right.as_ref().unwrap().len(), 480);
    }
}
