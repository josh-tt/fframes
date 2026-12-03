//! Choose replacements once per source, stage their files, then publish one document revision.
use super::{Workspace, document, library::Source};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    sync::Arc,
};

impl Workspace {
    pub fn roll(
        &mut self,
        track: &str,
        entire: bool,
        regions: &[String],
    ) -> document::Result<Value> {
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
        let (mode, scopes, approved) = self.resolved(Some(track), None)?;
        if !approved || scopes.is_empty() {
            return Err("Assign an approved library pool first".into());
        }
        for s in scopes {
            let l = self.catalog.get(&s.library)?;
            if !l.root.join(&s.path).is_dir() {
                return Err("Assigned library folder is offline".into());
            }
        }
        let mut candidates = vec![];
        for l in &self.catalog.libraries {
            for f in &l.files {
                if scopes
                    .iter()
                    .any(|s| s.library == l.id && super::library::under(f, &s.path))
                    && self.catalog.owns(l, f)
                {
                    candidates.push(Source {
                        library: l.id.clone(),
                        path: f.clone(),
                    })
                }
            }
        }
        let mut doc = song.doc.clone();
        let root = song.path.parent().unwrap();
        let samples = root.join("Samples");
        if samples.canonicalize().ok().as_ref() != Some(&samples) {
            return Err("Missing or invalid project Samples folder".into());
        }
        let mut staged = Vec::new();
        let mut replacements = BTreeMap::new();
        for old in selected.iter().map(|(_, s)| s).collect::<BTreeSet<_>>() {
            let a = song
                .doc
                .assets
                .iter()
                .find(|a| a.id == *old)
                .ok_or("Missing original asset")?;
            let original = fs::read(document::checked_file(root, a)?)
                .map_err(|e| format!("Original sample unavailable: {e}"))?;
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
                let Ok(path) = self.candidate_path(Some(track), None, source) else {
                    continue;
                };
                if fs::metadata(&path).is_ok_and(|m| m.len() == original.len() as u64)
                    && fs::read(&path).is_ok_and(|b| b == original)
                {
                    continue;
                }
                break (source.clone(), path);
            };
            let reuse = doc.assets.iter().find(|a| {
                a.origin.as_ref() == Some(&source)
                    && (song.media.audio.contains_key(&a.name)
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
        let mut changes = vec![];
        for r in &mut doc
            .arrangement
            .tracks
            .iter_mut()
            .find(|t| t.id == track)
            .unwrap()
            .regions
        {
            if entire || ids.contains(&r.id) {
                let new = &replacements[&r.sample];
                changes.push(json!({"region_id":r.id,"old_asset_id":r.sample,"new_asset_id":new}));
                r.sample = new.clone();
            }
        }
        let before = self.revision()?;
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
        Arc::make_mut(&mut song.media).audio.extend(audio);
        self.undo.push(before);
        self.redo.clear();
        self.reload = true;
        Ok(json!({"track_id":track,"scope":mode,"changes":changes}))
    }
}
