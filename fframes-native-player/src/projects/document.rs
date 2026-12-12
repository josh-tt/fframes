//! Portable project storage. Region sample references in the document are stable asset IDs.
use fframes::{AudioData, MusicalGrid, ProjectAudioBank, SampleArrangement, SampleLane};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
pub type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub fn id() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("OS random source");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Asset {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<super::library::Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_bpm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processing: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roll_sha256: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Document {
    pub version: u32,
    pub id: String,
    pub title: String,
    pub duration_seconds: f64,
    pub master_gain_db: f32,
    pub assets: Vec<Asset>,
    #[serde(default)]
    pub pools: super::library::Pools,
    pub arrangement: SampleArrangement,
}
#[derive(Debug)]
pub struct Loaded {
    pub path: PathBuf,
    pub doc: Document,
    pub bytes: Vec<u8>,
    pub media: Arc<ProjectAudioBank>,
    pub(super) roll_files: super::cleanup::RollFiles,
}
pub fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut tmp =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing parent")?).map_err(err)?;
    tmp.write_all(bytes).map_err(err)?;
    tmp.as_file().sync_all().map_err(err)?;
    tmp.persist(path).map_err(err)?;
    Ok(())
}
pub fn project_path(p: &Path) -> PathBuf {
    if p.is_dir() {
        p.join("Project.json")
    } else {
        p.to_owned()
    }
}
pub(crate) const AUDIO_EXTENSIONS: &[&str] = &[
    "wav", "wave", "bwf", "aif", "aiff", "caf", "flac", "mp3", "aac", "ogg", "m4a", "mp2", "pcm",
];
pub(crate) fn supported(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        AUDIO_EXTENSIONS
            .iter()
            .any(|ext| e.eq_ignore_ascii_case(ext))
    })
}
pub(crate) fn decode(p: &Path) -> Result<AudioData<'static>> {
    if !supported(p) {
        return Err("Unsupported audio file".into());
    }
    let data = fframes::media::PreloadedAudioData::decode_raw_file_stereo(None, &p.to_owned())
        .map_err(|e| format!("Cannot decode {}: {e:?}", p.display()))?;
    if data.samples.is_empty() || data.sample_rate == 0 {
        return Err("Empty audio file".into());
    }
    Ok(AudioData::Preloaded(data))
}
pub(super) fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && !n.ends_with(['.', ' '])
        && !n
            .chars()
            .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
        && !matches!(n, "." | "..")
        && !matches!(
            n.split('.')
                .next()
                .unwrap_or("")
                .to_ascii_uppercase()
                .as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
}
impl Document {
    pub fn blank(title: String) -> Self {
        Self {
            version: 1,
            id: id(),
            title,
            duration_seconds: 32.,
            master_gain_db: 0.,
            assets: vec![],
            pools: Default::default(),
            arrangement: SampleArrangement {
                timing: fframes::TimelineSettings {
                    beats: true,
                    auto_match: true,
                    end_beats: true,
                    ..Default::default()
                },
                master_gain_db: None,
                music: Some(MusicalGrid::default()),
                sections: vec![],
                tracks: vec![SampleLane {
                    id: id(),
                    name: "Audio 1".into(),
                    regions: vec![],
                    state: Default::default(),
                }],
            },
        }
    }
    pub fn validate(&self) -> Result<()> {
        if self.version != 1
            || self.id.is_empty()
            || self.title.trim().is_empty()
            || !self.duration_seconds.is_finite()
            || self.duration_seconds <= 0.
            || !self.master_gain_db.is_finite()
        {
            return Err("Invalid or unsupported project header".into());
        }
        self.arrangement.validate()?;
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        let mut paths = HashSet::new();
        for a in &self.assets {
            if a.id.is_empty()
                || !ids.insert(&a.id)
                || !names.insert(a.name.to_lowercase())
                || a.name.trim().is_empty()
                || !a.path.strip_prefix("Samples/").is_some_and(valid_name)
                || !paths.insert(a.path.to_lowercase())
            {
                return Err(format!("Invalid project asset {}", a.name));
            }
        }
        for r in self.arrangement.tracks.iter().flat_map(|t| &t.regions) {
            if !ids.contains(&r.sample) || r.start + r.duration > self.duration_seconds + 1e-8 {
                return Err(format!("Invalid asset or extent for region {}", r.id));
            }
        }
        if self
            .arrangement
            .sections
            .last()
            .is_some_and(|s| s.start >= self.duration_seconds)
        {
            return Err("Section outside project duration".into());
        }
        Ok(())
    }
    pub fn translate(&self, arr: &SampleArrangement, to_ids: bool) -> Result<SampleArrangement> {
        let mut next = arr.clone();
        next.master_gain_db = (!to_ids).then_some(self.master_gain_db);
        let keys: HashMap<_, _> = self
            .assets
            .iter()
            .map(|a| {
                if to_ids {
                    (&a.name, &a.id)
                } else {
                    (&a.id, &a.name)
                }
            })
            .collect();
        for r in next.tracks.iter_mut().flat_map(|t| &mut t.regions) {
            r.sample = (*keys
                .get(&r.sample)
                .ok_or_else(|| format!("Unknown asset {}", r.sample))?)
            .clone()
        }
        Ok(next)
    }
    pub(super) fn asset(&self, name: &str) -> Asset {
        self.asset_avoiding(name, |_| false)
    }
    pub(super) fn asset_avoiding(&self, name: &str, reserved: impl Fn(&str) -> bool) -> Asset {
        let aid = id();
        let file = Path::new(name);
        let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("wav");
        let mut label = name.to_string();
        let mut i = 2;
        while self
            .assets
            .iter()
            .any(|a| a.name.eq_ignore_ascii_case(&label))
            || reserved(&label)
        {
            label = format!(
                "{} ({i}).{ext}",
                file.file_stem().unwrap_or_default().to_string_lossy()
            );
            i += 1
        }
        Asset {
            id: aid.clone(),
            origin: None,
            loop_bpm: None,
            processing: None,
            roll_sha256: None,
            name: label,
            path: format!("Samples/{aid}.{ext}"),
        }
    }
}
pub(super) fn import_tempo(path: &Path, name: &str) -> Option<f64> {
    let (props, meta) = fframes::media::audio_file_metadata::read_audio_file_metadata(path).ok()?;
    super::matching::rhythm::loop_tempo(
        name,
        props.duration_seconds?,
        &serde_json::json!(meta),
        None,
        true,
    )
    .ok()
    .map(|t| t.0)
}
pub(super) fn checked_file(root: &Path, a: &Asset) -> Result<PathBuf> {
    let p = root.join(&a.path);
    if p.exists() && !fs::canonicalize(&p).map_err(err)?.starts_with(root) {
        return Err("Media escapes project folder".into());
    }
    Ok(p)
}
impl Loaded {
    pub fn open(path: &Path) -> Result<Self> {
        let path = project_path(path).canonicalize().map_err(err)?;
        let bytes = fs::read(&path).map_err(err)?;
        let mut doc: Document = serde_json::from_slice(&bytes).map_err(err)?;
        if let Some(grid) = doc.arrangement.music {
            for r in doc
                .arrangement
                .tracks
                .iter_mut()
                .flat_map(|t| &mut t.regions)
            {
                if let Some(q) = r.mix.timing.start_quarters {
                    r.start = q * grid.quarter();
                }
            }
        }
        doc.validate()?;
        let root = path.parent().unwrap();
        let media = ProjectAudioBank::default();
        for a in &doc.assets {
            let p = checked_file(root, a)?;
            if p.try_exists().map_err(err)? {
                media.insert(a.name.clone(), decode(&p)?);
            }
        }
        Ok(Self {
            doc,
            path,
            bytes,
            media: Arc::new(media),
            roll_files: Default::default(),
        })
    }
    pub fn save(&mut self, mut next: Document) -> Result<()> {
        next.arrangement.sync_positions();
        next.validate()?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.path.with_extension("lock"))
            .map_err(err)?;
        lock.lock().map_err(err)?;
        if fs::read(&self.path).map_err(err)? != self.bytes {
            return Err("Project changed on disk. Reopen before editing.".into());
        }
        let bytes = serde_json::to_vec_pretty(&next).map_err(err)?;
        atomic(&self.path, &bytes)?;
        self.doc = next;
        self.roll_files.saved(&self.path, &bytes);
        self.bytes = bytes;
        Ok(())
    }
    pub fn asset_copy(&mut self, source: &Path, relink: Option<&str>) -> Result<String> {
        self.asset_copy_origin(source, relink, None)
    }
    pub(super) fn asset_copy_origin(
        &mut self,
        source: &Path,
        relink: Option<&str>,
        origin: Option<super::library::Source>,
    ) -> Result<String> {
        self.asset_copy_format(source, relink, origin, false)
    }
    pub(super) fn asset_copy_format(
        &mut self,
        source: &Path,
        relink: Option<&str>,
        origin: Option<super::library::Source>,
        as_wav: bool,
    ) -> Result<String> {
        let data = decode(source)?;
        let converted = source.with_extension("wav");
        let source_name = if as_wav { converted.as_path() } else { source };
        let name = source_name
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("Missing file name")?;
        let mut d = self.doc.clone();
        let mut a = if let Some(id) = relink {
            d.assets
                .iter()
                .find(|a| a.id == id)
                .ok_or("Unknown asset")?
                .clone()
        } else {
            d.asset_avoiding(name, |key| self.media.get(key).is_some())
        };
        a.origin = origin;
        a.loop_bpm = import_tempo(source, name);
        a.processing = None;
        a.roll_sha256 = None;
        // Copy to a fresh filename first so a failed document write never replaces the old audio.
        if relink.is_some() {
            a.path = format!(
                "Samples/{}.{}",
                id(),
                source.extension().unwrap().to_string_lossy()
            );
        }
        let dir = self.path.parent().unwrap();
        let samples = dir.join("Samples");
        fs::create_dir_all(&samples).map_err(err)?;
        if samples.canonicalize().map_err(err)? != samples {
            return Err("Samples must be inside the project".into());
        }
        let dest = dir.join(&a.path);
        if as_wav {
            let AudioData::Preloaded(audio) = &data else {
                return Err("Expected decoded audio".into());
            };
            let mut channels = vec![audio.samples.as_ref()];
            if let Some(right) = &audio.right {
                channels.push(right.as_ref());
            }
            let mut temp = tempfile::NamedTempFile::new_in(&samples).map_err(err)?;
            super::processing::write_float_wav(temp.as_file_mut(), &channels, audio.sample_rate)?;
            temp.as_file().sync_all().map_err(err)?;
            temp.persist_noclobber(&dest).map_err(err)?;
        } else {
            copy_new(source, &dest)?;
        }
        if let Some(i) = d.assets.iter().position(|s| s.id == a.id) {
            d.assets[i] = a.clone()
        } else {
            d.assets.push(a.clone())
        }
        if let Err(e) = self.save(d) {
            let _ = fs::remove_file(dest);
            return Err(e);
        }
        self.media.insert(a.name, data);
        Ok(a.id)
    }
}
pub(super) fn copy_new(from: &Path, to: &Path) -> Result<()> {
    let mut input = File::open(from).map_err(err)?;
    let mut out = File::create_new(to).map_err(err)?;
    if let Err(e) = io::copy(&mut input, &mut out).and_then(|_| out.sync_all()) {
        drop(out);
        let _ = fs::remove_file(to);
        return Err(err(e));
    }
    Ok(())
}
/// Build in a new folder only and clean up our own partial output on failure.
fn create(dir: &Path, d: Document, files: Vec<(PathBuf, String)>) -> Result<Loaded> {
    d.validate()?;
    fs::create_dir(dir).map_err(err)?;
    let mut created = Vec::new();
    let result = (|| {
        fs::create_dir(dir.join("Samples")).map_err(err)?;
        if files.iter().any(|(_, p)| p.starts_with("PluginStates/")) {
            fs::create_dir(dir.join("PluginStates")).map_err(err)?;
        }
        for (src, path) in files {
            let path = dir.join(path);
            copy_new(&src, &path)?;
            created.push(path);
        }
        atomic(
            &dir.join("Project.json"),
            &serde_json::to_vec_pretty(&d).map_err(err)?,
        )?;
        created.push(dir.join("Project.json"));
        Loaded::open(dir)
    })();
    if result.is_err() {
        for path in created {
            let _ = fs::remove_file(path);
        }
        let _ = fs::remove_dir(dir.join("PluginStates"));
        let _ = fs::remove_dir(dir.join("Samples"));
        let _ = fs::remove_dir(dir);
    }
    result
}
pub fn new_project(dir: &Path) -> Result<Loaded> {
    create(
        dir,
        Document::blank(
            dir.file_name()
                .ok_or("Choose a new project folder")?
                .to_string_lossy()
                .into(),
        ),
        vec![],
    )
}
pub fn save_as(song: &Loaded, dir: &Path) -> Result<Loaded> {
    let mut d = song.doc.clone();
    d.id = id();
    d.title = dir
        .file_name()
        .ok_or("Choose a new folder")?
        .to_string_lossy()
        .into();
    let root = song.path.parent().unwrap();
    let mut files = vec![];
    for a in &d.assets {
        if let Some(patch) = a.processing.as_ref().and_then(|p| p["patch"].as_str()) {
            if a.id.len() != 32
                || !a.id.bytes().all(|b| b.is_ascii_hexdigit())
                || patch != format!("PluginStates/{}.bin", a.id)
            {
                return Err("Invalid project patch reference".into());
            }
            let p = root.join(patch).canonicalize().map_err(err)?;
            if !p.starts_with(root.join("PluginStates")) {
                return Err("Invalid project patch file".into());
            }
            files.push((p, patch.to_owned()));
        }
        let p = checked_file(root, a)?;
        if p.try_exists().map_err(err)? {
            files.push((p, a.path.clone()))
        }
    }
    create(dir, d, files)
}
pub fn migrate(source: &Path, dir: &Path) -> Result<Loaded> {
    let root = source.canonicalize().map_err(err)?;
    let arr: SampleArrangement =
        serde_json::from_slice(&fs::read(root.join("Arrangement.json")).map_err(err)?)
            .map_err(err)?;
    let mut doc = Document::blank("Metro Contact".into());
    doc.duration_seconds = 360.;
    doc.master_gain_db = 6.;
    let mut names: std::collections::BTreeSet<_> = arr
        .tracks
        .iter()
        .flat_map(|t| t.regions.iter().map(|r| r.sample.clone()))
        .collect();
    let folder = root.join("Samples");
    if folder.is_dir() {
        for f in fs::read_dir(&folder).map_err(err)? {
            let p = f.map_err(err)?.path();
            if p.is_file() && supported(&p) {
                names.insert(p.file_name().unwrap().to_string_lossy().into());
            }
        }
    }
    let mut files = vec![];
    for n in names {
        if !valid_name(&n) {
            return Err(format!("Invalid source filename {n}"));
        }
        let a = doc.asset(&n);
        let p = folder.join(&n);
        if p.is_file() {
            files.push((p, a.path.clone()))
        }
        doc.assets.push(a);
    }
    doc.arrangement = doc.translate(&arr, true)?;
    create(dir, doc, files)
}
