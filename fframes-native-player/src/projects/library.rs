//! Machine-local audio catalog and portable references to library subfolders.
use super::{
    Workspace,
    document::{self, Result, id},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Source {
    pub library: String,
    #[serde(default)]
    pub path: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Assignment {
    pub scopes: Vec<Source>,
    pub grant: String,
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
            Self::OriginalLibraryFolder => "Original library folder",
        }
    }
    pub(crate) const CHOICES: [Self; 2] = [Self::AssignedPool, Self::OriginalLibraryFolder];
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Pools {
    pub song: Assignment,
    pub tracks: BTreeMap<String, Assignment>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(deserialize_with = "read_saved_track_roll_sources")]
    pub track_roll_sources: BTreeMap<String, TrackRollSource>,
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
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Library {
    pub id: String,
    pub name: String,
    pub root: PathBuf,
    pub files: Vec<String>,
    #[serde(default)]
    pub folders: Vec<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub libraries: Vec<Library>,
    grants: BTreeMap<String, Vec<Source>>,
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
type Index = (Vec<String>, Vec<String>);
pub type Pending =
    std::collections::BTreeMap<String, (PathBuf, std::thread::JoinHandle<Result<Index>>)>;
fn scan(root: &Path) -> Result<Index> {
    let mut folders = vec![];
    let mut pending = vec![root.to_owned()];
    let mut files = vec![];
    while let Some(dir) = pending.pop() {
        for e in fs::read_dir(dir).map_err(|e| e.to_string())? {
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
            } else if ty.is_file() && document::supported(&p) {
                let Some(rel) = p.strip_prefix(root).unwrap().to_str() else {
                    continue;
                };
                let path = rel.replace(std::path::MAIN_SEPARATOR, "/");
                if safe(&path) {
                    files.push(path)
                }
            }
        }
    }
    files.sort();
    folders.sort();
    Ok((files, folders))
}
impl Catalog {
    pub fn load(prefs: &Path) -> Result<Self> {
        match fs::read(prefs.join("library-catalog.json")) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }
    fn persist(&self, prefs: &Path) -> Result<()> {
        document::atomic(
            &prefs.join("library-catalog.json"),
            &serde_json::to_vec(self).map_err(|e| e.to_string())?,
        )
    }
    pub(super) fn owns(&self, lib: &Library, relative: &str) -> bool {
        let p = lib.root.join(relative);
        !self
            .libraries
            .iter()
            .any(|l| l.root != lib.root && l.root.starts_with(&lib.root) && p.starts_with(&l.root))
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
        (files, folders): Index,
    ) -> Result<()> {
        let mut c = (*self.catalog).clone();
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
        };
        if let Some(old) = c.libraries.iter_mut().find(|l| l.id == key) {
            *old = l
        } else {
            c.libraries.push(l)
        }
        c.persist(&self.prefs)?;
        self.catalog = c.into();
        self.refresh_browser()
    }
    pub fn start_scan(&mut self, path: &Path) -> Result<String> {
        let root = path.canonicalize().map_err(|e| e.to_string())?;
        if !root.is_dir() {
            return Err("Choose a folder".into());
        }
        if let Some((id, _)) = self.pending.iter().find(|(_, v)| v.0 == root) {
            return Ok(id.clone());
        }
        let key = self.library_id(&root);
        let worker = root.clone();
        self.scan_status
            .insert(key.clone(), json!({"state":"scanning","root":root}));
        self.pending.insert(
            key.clone(),
            (root, std::thread::spawn(move || scan(&worker))),
        );
        Ok(key)
    }
    pub fn finish_scans(&mut self) -> bool {
        let done = self
            .pending
            .iter()
            .filter(|(_, v)| v.1.is_finished())
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>();
        let updated = !done.is_empty();
        for key in done {
            let (root, h) = self.pending.remove(&key).unwrap();
            let result = h
                .join()
                .unwrap_or_else(|_| Err("Index worker stopped".into()))
                .and_then(|data| self.publish_library(root.clone(), key.clone(), data));
            self.scan_status.insert(key,json!({"state":if result.is_ok(){"ready"}else{"failed"},"error":result.err(),"root":root}));
        }
        if updated {
            let _ = self.refresh_browser();
        }
        updated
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
    pub fn list_libraries(&self) -> Value {
        json!({"scans":self.scan_status,"libraries":self.catalog.libraries.iter().map(|l|json!({"id":l.id,"name":l.name,"root":l.root,"online":l.root.is_dir(),"indexed_files":l.files.len()})).collect::<Vec<_>>()})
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
    pub fn set_track_roll_source(&mut self, track: &str, source: TrackRollSource) -> Result<()> {
        let current = self.track_roll_source(track)?;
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
        if current == source {
            return Ok(());
        }
        let mut next = self.revision()?;
        if source == TrackRollSource::AssignedPool {
            next.pools.track_roll_sources.remove(track);
        } else {
            next.pools.track_roll_sources.insert(track.into(), source);
        }
        self.edit(next)
    }
    pub fn set_pool(&mut self, track: Option<&str>, scopes: Option<Vec<Source>>) -> Result<()> {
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
        let mut cat = (*self.catalog).clone();
        let assignment = if let Some(mut scopes) = scopes {
            for s in &scopes {
                let l = cat.get(&s.library)?;
                if !safe(&s.path)
                    || !cat.owns(l, &s.path)
                    || !l.root.join(&s.path).is_dir()
                    || l.root
                        .join(&s.path)
                        .canonicalize()
                        .ok()
                        .is_none_or(|p| p != l.root.join(&s.path))
                {
                    return Err("Choose an available library folder".into());
                }
            }
            scopes.sort();
            scopes.dedup();
            let old = if let Some(t) = track {
                next.pools.tracks.get(t)
            } else {
                Some(&next.pools.song)
            };
            if old.is_some_and(|a| {
                a.scopes == scopes
                    && (scopes.is_empty() || cat.grants.get(&a.grant) == Some(&scopes))
            }) {
                return Ok(());
            }
            let grant = id();
            cat.grants.insert(grant.clone(), scopes.clone());
            Some(Assignment { grant, scopes })
        } else {
            None
        };
        if let Some(t) = track {
            if let Some(a) = assignment {
                next.pools.tracks.insert(t.into(), a);
            } else {
                if next.pools.tracks.remove(t).is_none() {
                    return Ok(());
                }
            }
        } else {
            next.pools.song = assignment.unwrap_or_default();
        }
        cat.persist(&self.prefs)?;
        self.edit(next)?;
        self.catalog = cat.into();
        Ok(())
    }
    pub(super) fn resolved<'a>(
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
        let pools = &self.song()?.doc.pools;
        let (mode, a) = track
            .and_then(|id| pools.tracks.get(id))
            .map_or(("song", &pools.song), |a| ("track", a));
        Ok((
            mode,
            &a.scopes,
            a.scopes.is_empty() || self.catalog.grants.get(&a.grant) == Some(&a.scopes),
        ))
    }
    pub fn pool_info(&self, track: Option<&str>, overrides: Option<&[Source]>) -> Result<Value> {
        let (mode, scopes, approved) = self.resolved(track, overrides)?;
        Ok(
            json!({"mode":mode,"approved":approved,"track_id":track,"scopes":scopes.iter().map(|s|{let l=self.catalog.get(&s.library).ok();json!({"library":s.library,"path":s.path,"name":l.map(|l|&l.name),"online":l.is_some_and(|l|safe(&s.path)&&l.root.join(&s.path).is_dir())})}).collect::<Vec<_>>()}),
        )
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
        let mut results = vec![];
        let mut total = 0;
        let q = query.to_lowercase();
        if approved {
            for l in &self.catalog.libraries {
                let dirs = scopes
                    .iter()
                    .filter(|s| s.library == l.id && l.root.join(&s.path).is_dir())
                    .collect::<Vec<_>>();
                if dirs.is_empty() || !l.root.is_dir() {
                    continue;
                }
                for f in &l.files {
                    if self.catalog.owns(l, f)
                        && dirs.iter().any(|s| under(f, &s.path))
                        && (q.is_empty() || f.to_lowercase().contains(&q))
                    {
                        if total >= offset && results.len() < limit.min(200) {
                            results.push(Source {
                                library: l.id.clone(),
                                path: f.clone(),
                            })
                        }
                        total += 1;
                    }
                }
            }
        }
        Ok(
            json!({"pool":self.pool_info(track,overrides)?,"results":results,"total":total,"offset":offset}),
        )
    }
    pub fn candidate_path(
        &self,
        track: Option<&str>,
        overrides: Option<&[Source]>,
        s: &Source,
    ) -> Result<PathBuf> {
        let (_, scopes, approved) = self.resolved(track, overrides)?;
        if !approved
            || !safe(&s.path)
            || !scopes
                .iter()
                .any(|d| d.library == s.library && under(&s.path, &d.path))
        {
            return Err("Sample outside the effective pool".into());
        }
        self.catalog.indexed_path(s)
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
            return Ok(a.id.clone());
        }
        let id = song.asset_copy_origin(&p, None, Some(s))?;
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
pub struct Browser {
    pub track: Option<String>,
    pub query: String,
    pub offset: usize,
    pub scopes: Vec<String>,
    pub page: Value,
    pub tree: Vec<(String, String, bool)>,
    pub tree_offset: usize,
}
impl Workspace {
    pub fn select_media_tab(&mut self, libraries: bool) -> Result<()> {
        if libraries && self.browser.is_none() {
            let b = self.last_library_view.clone().unwrap_or_default();
            self.library_browser(true, b.track, b.query, b.offset, b.scopes)?;
        } else if !libraries && let Some(b) = self.browser.take() {
            self.last_library_view = Some(b);
        }
        Ok(())
    }
    pub fn library_browser(
        &mut self,
        open: bool,
        track: Option<String>,
        query: String,
        offset: usize,
        scopes: Vec<String>,
    ) -> Result<()> {
        if !open {
            return self.select_media_tab(false);
        }
        let scope = parse(&scopes)?;
        let mut page = self.search_pool(
            track.as_deref(),
            (!scope.is_empty()).then_some(scope.as_slice()),
            &query,
            offset,
            6,
        )?;
        page["track_roll_source"] = json!(
            track
                .as_deref()
                .map(|t| self.track_roll_source(t))
                .transpose()?
        );
        page["scans"] = json!(self.scan_status);
        let tree = self
            .tree()
            .into_iter()
            .filter(|s| {
                let mut p = s.path.as_str();
                while !p.is_empty() {
                    p = p.rsplit_once('/').map_or("", |v| v.0);
                    if !self.expanded.contains(
                        &Source {
                            library: s.library.clone(),
                            path: p.into(),
                        }
                        .spec(),
                    ) {
                        return false;
                    }
                }
                true
            })
            .map(|s| {
                let spec = s.spec();
                let label = if s.path.is_empty() {
                    self.catalog.get(&s.library).unwrap().name.clone()
                } else {
                    format!(
                        "{}{}",
                        "  ".repeat(s.path.split('/').count()),
                        s.path.rsplit('/').next().unwrap()
                    )
                };
                let expanded = self.expanded.contains(&spec);
                (spec, label, expanded)
            })
            .collect::<Vec<_>>();
        let tree_offset = self.tree_offset.min(tree.len().saturating_sub(1) / 6 * 6);
        self.browser = Some(Browser {
            tree,
            tree_offset,
            track,
            query,
            offset,
            scopes,
            page,
        });
        Ok(())
    }
    pub fn refresh_browser(&mut self) -> Result<()> {
        if let Some(b) = self.browser.take() {
            self.library_browser(true, b.track, b.query, b.offset, b.scopes)?
        }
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
    pub(super) fn indexed_path(&self, s: &Source) -> Result<PathBuf> {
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
