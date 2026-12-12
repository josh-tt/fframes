//! Roll owns only its newly published copies. Never infer ownership from a
//! filename, library origin, matching audio, or absence from the arrangement.
use super::{
    FileStamp, Result, Workspace,
    document::{Asset, Document, Loaded},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

pub(super) fn digest(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    std::io::copy(
        &mut fs::File::open(path).map_err(|e| e.to_string())?,
        &mut hash,
    )
    .map_err(|e| e.to_string())?;
    Ok(format!("{:x}", hash.finalize()))
}

#[derive(Debug, PartialEq, Eq, Clone)]
struct Identity {
    stamp: FileStamp,
    created: Option<std::time::SystemTime>,
    #[cfg(unix)]
    inode: (u64, u64),
}

fn identity(path: &Path) -> Option<Identity> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || path.canonicalize().ok()? != path {
        return None;
    }
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    #[cfg(unix)]
    if meta.nlink() != 1 {
        return None;
    }
    Some(Identity {
        stamp: FileStamp::read(path)?,
        created: meta.created().ok(),
        #[cfg(unix)]
        inode: (meta.dev(), meta.ino()),
    })
}

fn references(value: &Value, asset: &Asset) -> bool {
    match value {
        Value::String(s) => {
            s.contains(&asset.id) || s.contains(&asset.name) || s.contains(&asset.path)
        }
        Value::Array(items) => items.iter().any(|v| references(v, asset)),
        Value::Object(fields) => fields.values().any(|v| references(v, asset)),
        _ => false,
    }
}

fn copy_path(project: &Path, a: &Asset) -> Option<PathBuf> {
    if a.origin.is_none()
        || a.processing.is_some()
        || a.roll_sha256.is_none()
        || a.id.len() != 32
        || !a.id.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let file = Path::new(&a.path);
    if file.parent()? != Path::new("Samples")
        || file.file_stem()? != a.id.as_str()
        || !super::document::supported(file)
    {
        return None;
    }
    Some(project.parent()?.join(file))
}

// Kept for the lifetime of this open document. Undo, Redo and a discarded
// branch can all change which files must survive before the final save.
#[derive(Default, Debug)]
pub(super) struct RollFiles {
    files: BTreeMap<PathBuf, (Identity, String)>,
    project: PathBuf,
    expected: Vec<u8>,
}

impl Loaded {
    pub(super) fn remember_roll_files(&mut self, paths: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        let paths: HashSet<_> = paths.iter().collect();
        for a in &self.doc.assets {
            if let Some(p) = copy_path(&self.path, a)
                && paths.contains(&p)
                && let Some(key) = identity(&p)
                && let Some(hash) = &a.roll_sha256
            {
                self.roll_files.files.insert(p, (key, hash.clone()));
            }
        }
        self.roll_files.saved(&self.path, &self.bytes);
    }
}

impl RollFiles {
    pub(super) fn saved(&mut self, project: &Path, bytes: &[u8]) {
        if !self.files.is_empty() {
            self.project = project.to_owned();
            self.expected = Sha256::digest(bytes).to_vec();
        }
    }

    fn finish(&self, mut recycle: impl FnMut(&Path)) -> Option<()> {
        if self.files.is_empty() {
            return Some(());
        }
        if self.project.file_name()? != "Project.json"
            || self.project.canonicalize().ok()? != self.project
        {
            return None;
        }
        let lock = fs::File::options()
            .write(true)
            .open(self.project.with_extension("lock"))
            .ok()?;
        lock.try_lock().ok()?;
        let bytes = fs::read(&self.project).ok()?;
        if Sha256::digest(&bytes)[..] != self.expected {
            return None;
        }
        let doc: Document = serde_json::from_slice(&bytes).ok()?;
        doc.validate().ok()?;
        let root = self.project.parent()?;
        // A second document in the same directory may share Samples.
        for entry in fs::read_dir(root).ok()? {
            let p = entry.ok()?.path();
            if p != self.project
                && p.file_name()? != "AgentChat.json"
                && p.extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("json"))
            {
                return None;
            }
        }
        let keep: HashSet<_> = doc
            .assets
            .iter()
            .map(|a| root.join(&a.path).to_string_lossy().to_lowercase())
            .collect();
        for (path, (key, hash)) in &self.files {
            if keep.contains(&path.to_string_lossy().to_lowercase())
                || identity(path).as_ref() != Some(key)
            {
                continue;
            }
            if digest(path).ok().as_ref() == Some(hash) && identity(path).as_ref() == Some(key) {
                recycle(path);
            }
        }
        Some(())
    }
}

impl RollFiles {
    fn recycle(self) {
        if std::thread::panicking() || self.files.is_empty() {
            return;
        }
        #[cfg(not(test))]
        self.finish(|path| {
            let context = trash::TrashContext::default();
            #[cfg(target_os = "macos")]
            let context = {
                use trash::macos::{DeleteMethod, TrashContextExtMacos};
                let mut c = context;
                c.set_delete_method(DeleteMethod::NsFileManager);
                c
            };
            // No permanent-delete fallback on unsupported volumes.
            if let Err(e) = context.delete(path) {
                eprintln!("Keeping Roll copy {}: {e}", path.display());
            }
        });
    }
}

impl Workspace {
    // AppKit can quit without running Rust destructors. Only retire files on
    // an explicit document switch or normal player shutdown.
    pub(crate) fn close_roll_files(&mut self) {
        if let Some(song) = self.current.as_mut() {
            std::mem::take(&mut song.roll_files).recycle();
        }
    }

    // Explicit imports and relinks happen outside arrangement history. An
    // older asset snapshot must never undo an independent user import.
    pub(super) fn keep_import(&mut self, id: &str) {
        let Some(song) = self.current.as_mut() else {
            return;
        };
        let Some(asset) = song.doc.assets.iter().find(|a| a.id == id) else {
            return;
        };
        song.roll_files
            .files
            .remove(&song.path.parent().unwrap().join(&asset.path));
        for revision in self.undo.iter_mut().chain(&mut self.redo) {
            if let Some(assets) = &mut revision.assets {
                if let Some(a) = assets.iter_mut().find(|a| a.id == id) {
                    *a = asset.clone();
                } else {
                    assets.push(asset.clone());
                }
            }
        }
    }

    pub(crate) fn clean_up_project(&mut self, confirm: Option<&str>) -> Result<Value> {
        let song = self.song()?;
        let used: HashSet<_> = song
            .doc
            .arrangement
            .tracks
            .iter()
            .flat_map(|t| &t.regions)
            .map(|r| r.sample.as_str())
            .collect();
        let mut paths = Vec::new();
        let mut entries = vec![];
        let mut protected = 0;
        let mut bytes = 0;
        let mut remove = HashSet::new();
        let mut review = Sha256::new();
        review.update(&self.session);
        review.update(&song.bytes);
        for a in &song.doc.assets {
            if used.contains(a.id.as_str()) {
                continue;
            }
            protected += 1;
            if self
                .time_range_clipboard
                .as_ref()
                .is_some_and(|c| c.uses_sample(&a.name) || c.uses_sample(&a.id))
            {
                continue;
            }
            let Some(p) = copy_path(&song.path, a) else {
                continue;
            };
            let Some(key) = identity(&p) else {
                continue;
            };
            // Render recipes can reference an original even after its last
            // placement is removed. Keep all such inputs.
            if song
                .doc
                .assets
                .iter()
                .filter_map(|x| x.processing.as_ref())
                .any(|v| references(v, a))
            {
                continue;
            }
            if digest(&p).ok().as_ref() != a.roll_sha256.as_ref()
                || identity(&p).as_ref() != Some(&key)
            {
                continue;
            }
            let size = fs::metadata(&p).map_err(|e| e.to_string())?.len();
            review.update(&a.id);
            review.update(format!("{key:?}"));
            entries.push(json!({"asset_id":a.id,"name":a.name,"bytes":size}));
            remove.insert(a.id.clone());
            paths.push(p);
            bytes += size;
            protected -= 1;
        }
        let token = format!("{:x}", review.finalize());
        let mut report = json!({"files":entries,"bytes":bytes,"protected_unused":protected,"review":token,"applied":false});
        let Some(confirmation) = confirm else {
            return Ok(report);
        };
        if token != confirmation || paths.is_empty() {
            return Err("Review project cleanup again before applying.".into());
        }
        if self.processing.busy() || self.sample_editor().is_some() {
            return Err("Close the Sample Editor and finish processing before cleanup.".into());
        }
        let mut next = song.doc.clone();
        next.assets.retain(|a| !remove.contains(&a.id));
        let mut before = self.revision()?;
        before.kind = super::RevisionKind::Sources;
        before.assets = Some(song.doc.assets.clone());
        let song = self.current.as_mut().unwrap();
        song.remember_roll_files(&paths);
        song.save(next)?;
        self.undo.push(before);
        self.redo.clear();
        report["applied"] = json!(true);
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::{document, library::Source};

    fn fixture(root: &Path) -> (Workspace, String) {
        let pack = root.join("Pack");
        fs::create_dir(&pack).unwrap();
        for (n, path) in [
            root.join("import.wav"),
            pack.join("one.wav"),
            pack.join("two.wav"),
        ]
        .into_iter()
        .enumerate()
        {
            let samples = vec![0.1; 1000 + n * 1500];
            fs::write(path, fframes::encode_wav(&samples, &samples, 44100, false)).unwrap();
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
        let asset = w.import(&root.join("import.wav"), None).unwrap();
        w.place(&asset, &track, 0.).unwrap();
        (w, track)
    }

    fn retired(w: &Workspace) -> Vec<PathBuf> {
        let mut files = vec![];
        w.song()
            .unwrap()
            .roll_files
            .finish(|p| files.push(p.to_owned()))
            .unwrap();
        files
    }

    #[test]
    fn repeated_roll_reuses_the_origin_and_cleanup_preserves_history_and_manual_imports() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let (mut w, t) = fixture(root);
        for _ in 0..5 {
            w.roll(&t, true, &[]).unwrap();
        }
        let song = w.song().unwrap();
        assert_eq!(song.doc.assets.len(), 3);
        let samples = root.join("Song/Samples");
        assert_eq!(fs::read_dir(&samples).unwrap().count(), 3);
        let stray = samples.join("unlisted.wav");
        fs::copy(root.join("import.wav"), &stray).unwrap();
        let report = w.clean_up_project(None).unwrap();
        assert_eq!(report["files"].as_array().unwrap().len(), 1);
        let stale = report["review"].as_str().unwrap();
        let explicit = w.import(&root.join("import.wav"), None).unwrap();
        assert!(w.clean_up_project(Some(stale)).is_err());
        let before = w.song().unwrap().bytes.clone();
        let report = w.clean_up_project(None).unwrap();
        w.clean_up_project(report["review"].as_str()).unwrap();
        let after = w.song().unwrap().bytes.clone();
        let removed = retired(&w);
        assert_eq!(removed.len(), 1);
        assert!(removed[0].exists() && removed[0] != stray);
        w.replay(false).unwrap();
        assert!(retired(&w).is_empty());
        assert_eq!(w.song().unwrap().bytes, before);
        w.replay(false).unwrap();
        assert!(
            w.song()
                .unwrap()
                .doc
                .assets
                .iter()
                .any(|a| a.id == explicit)
        );
        w.replay(true).unwrap();
        w.replay(true).unwrap();
        assert_eq!(w.song().unwrap().bytes, after);
        assert_eq!(retired(&w), removed);
        fs::write(&removed[0], b"edited after cleanup").unwrap();
        assert!(retired(&w).is_empty());
    }

    #[test]
    fn undo_leaves_only_the_new_roll_copy_eligible_and_fails_closed_on_disk_changes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let (mut w, t) = fixture(root);
        w.roll(&t, true, &[]).unwrap();
        let project = w.song().unwrap().path.clone();
        let first = w.song().unwrap().doc.assets.last().unwrap().clone();
        let path = project.parent().unwrap().join(&first.path);
        w.replay(false).unwrap();
        assert_eq!(retired(&w), vec![path.clone()]);
        w.replay(true).unwrap();
        assert!(retired(&w).is_empty());
        w.replay(false).unwrap();
        let backup = project.with_file_name("Backup.json");
        fs::copy(&project, &backup).unwrap();
        let check = || {
            w.song()
                .unwrap()
                .roll_files
                .finish(|_| panic!("unsafe removal"));
        };
        check();
        fs::remove_file(backup).unwrap();
        fs::write(&project, b"other writer").unwrap();
        check();
        fs::write(&project, &w.song().unwrap().bytes).unwrap();
        #[cfg(unix)]
        {
            fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink(root.join("import.wav"), &path).unwrap();
            check();
        }
    }

    #[test]
    fn explicit_library_import_promotes_roll_copy_and_protects_it_across_undo() {
        let temp = tempfile::tempdir().unwrap();
        let (mut w, t) = fixture(temp.path());
        w.roll(&t, true, &[]).unwrap();
        let a = w.song().unwrap().doc.assets.last().unwrap().clone();
        assert_eq!(
            w.import_candidate(None, None, a.origin.unwrap()).unwrap(),
            a.id
        );
        w.replay(false).unwrap();
        assert!(
            w.song()
                .unwrap()
                .doc
                .assets
                .iter()
                .any(|v| v.id == a.id && v.roll_sha256.is_none())
        );
        assert!(
            w.clean_up_project(None).unwrap()["files"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert!(retired(&w).is_empty());
    }
}
