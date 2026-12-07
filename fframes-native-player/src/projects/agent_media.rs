//! Project-owned imports remain temporary until the complete chat edit commits.
pub(super) mod jobs;
mod library_operations;
use super::{
    Shared, Workspace,
    document::{self, Document, Result},
    library::Source,
};
use fframes::{AudioData, SampleArrangement};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::PathBuf};
pub(crate) struct MediaDraft {
    pub workspace: Shared,
    preview_lifetime: std::sync::Arc<()>,
    session: String,
    original: Vec<u8>,
    root: PathBuf,
    doc: Document,
    mentions: Vec<Source>,
    patches: Vec<(tempfile::NamedTempFile, PathBuf)>,
    staged: Vec<(tempfile::NamedTempFile, document::Asset, AudioData<'static>)>,
    used: Vec<(Source, Option<String>)>,
    catalog: std::sync::Arc<super::library::Catalog>,
    base_catalog: std::sync::Arc<super::library::Catalog>,

    detail: super::inspection::detail::Jobs,
    detail_key: Option<Value>,
    rolled_sources: Vec<Source>,
}
impl MediaDraft {
    pub fn new(workspace: Shared, mentions: Vec<Source>) -> Result<Self> {
        let w = workspace.lock().unwrap();
        let song = w.song()?;
        Ok(Self {
            workspace: workspace.clone(),
            preview_lifetime: Default::default(),
            session: w.session.clone(),
            original: song.bytes.clone(),
            root: song.path.parent().unwrap().to_owned(),
            doc: song.doc.clone(),
            mentions,
            patches: vec![],
            staged: vec![],
            used: vec![],
            catalog: w.catalog.clone(),
            base_catalog: w.catalog.clone(),

            detail: Default::default(),
            detail_key: None,
            rolled_sources: vec![],
        })
    }
    fn scopes(&self) -> Option<&[Source]> {
        (!self.mentions.is_empty()).then_some(&self.mentions)
    }
    pub fn folders(&self, query: &str) -> Value {
        self.workspace
            .lock()
            .unwrap()
            .agent_folder_choices(query, 100)
    }
    pub fn pool(&self, track: Option<&str>) -> Result<Value> {
        let w = self.bound_workspace()?;
        Ok(self.pool_view(&w, track, false))
    }
    pub fn search(
        &self,
        track: Option<&str>,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value> {
        let w = self.bound_workspace()?;
        let (_, inc, exc, approved) = self.rules(track, true);
        w.search_rules(
            inc,
            exc,
            approved,
            query,
            offset,
            limit,
            self.pool_view(&w, track, true),
        )
    }
    pub(crate) fn measure(
        &self,
        song: &SampleArrangement,
        duration: f64,
        cycle: Option<std::ops::Range<f64>>,
        name: &str,
        a: &Value,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<Value> {
        let w = self.bound_workspace()?;
        let snap = super::measurements::Snapshot {
            song: song.clone(),
            duration,
            cycle,
            bank: w.song()?.media.clone(),
            staged: Default::default(),
        };
        for (_, asset, data) in &self.staged {
            snap.staged.insert(asset.name.clone(), data.clone())
        }
        if name == "analyze_mix" {
            drop(w);
            return snap.mix(a.clone(), stop);
        }
        let q: super::rhythm::Grid =
            serde_json::from_value(a.clone()).map_err(|e| e.to_string())?;
        if let Some(source) = &q.source {
            self.check_scope(q.track_id.as_deref(), source)?
        }
        let input = super::rhythm::Input::prepare(q, &w, &self.doc, &self.catalog)?;
        drop(w);
        input.run(&snap, stop)
    }
    pub fn asset_names(&self) -> std::collections::HashMap<&str, &str> {
        self.doc
            .assets
            .iter()
            .map(|a| (a.id.as_str(), a.name.as_str()))
            .collect()
    }
    pub fn source_seconds(&self, name: &str) -> Option<f64> {
        let w = self.bound_workspace().ok()?;
        let data = self
            .staged
            .iter()
            .find(|(_, a, _)| a.name == name)
            .map(|(_, _, d)| d)
            .or_else(|| w.song().ok()?.media.get(name))?;
        match data {
            AudioData::Preloaded(d) => Some(d.samples.len() as f64 / d.sample_rate as f64),
            _ => None,
        }
    }
    pub fn source_available(&self, name: &str) -> Result<bool> {
        let w = self.bound_workspace()?;
        Ok(self
            .staged
            .iter()
            .any(|(_, a, data)| a.name == name && matches!(data, AudioData::Preloaded(_)))
            || matches!(w.song()?.media.get(name), Some(AudioData::Preloaded(_))))
    }
    pub fn project_identity(&self) -> Value {
        json!({"id":self.doc.id,"title":self.doc.title})
    }
    fn bound_workspace(&self) -> Result<std::sync::MutexGuard<'_, Workspace>> {
        let w = self.workspace.lock().unwrap();
        if w.session != self.session || w.reload {
            return Err("Document session changed".into());
        }
        Ok(w)
    }
    pub fn window_read(&self, command: crate::session::SessionCommand) -> Result<Value> {
        use crate::session::SessionCommand::*;
        if !matches!(
            command,
            GetSessionState
                | GetVisibleArrangement
                | GetTrackStringInfo { .. }
                | ListLanes { .. }
                | GetAgentActivity { .. }
                | ListAgentTurnRegions { .. }
        ) {
            return Err("Not a supported Agent window read".into());
        }
        // Release the workspace lock before asking the window thread to read it.
        let prefs = self.bound_workspace()?.prefs.clone();
        crate::session::request_bound(
            &prefs,
            Some(std::process::id()),
            Some(self.session.clone()),
            command,
        )
        .map_err(|e| e.to_string())
    }
    pub fn browser_context(&self) -> Result<Value> {
        let w = self.bound_workspace()?;
        Ok(
            json!({"tab":w.media_tab(),"browser":w.browser.as_ref().map(|b|json!({"location":b.location,"breadcrumbs":b.breadcrumbs,"layout":b.layout,"assignment_target":if b.track.is_some(){"track"}else{"song"},"track_id":b.track,"query":b.query}))}),
        )
    }
    pub fn detect_metadata_sources(&self, id: &str) -> Result<Value> {
        self.bound_workspace()?.detect_metadata_sources(id)
    }
    pub fn request_library_action(
        &self,
        action: super::LibraryAction,
        library: Option<String>,
        source: Option<String>,
    ) -> Result<Value> {
        self.bound_workspace()?
            .request_library_action(action, library, source)
    }
    pub fn refresh_library(&self, id: &str) -> Result<String> {
        self.bound_workspace()?.refresh_library(id)
    }
    pub fn library_status(&self) -> Result<Value> {
        let w = self.bound_workspace()?;
        let mut list = w.list_libraries();
        for row in list["libraries"].as_array_mut().into_iter().flatten() {
            row.as_object_mut().unwrap().remove("root");
        }
        for scan in list["scans"]
            .as_object_mut()
            .into_iter()
            .flat_map(|o| o.values_mut())
        {
            *scan = json!({"state":scan["state"]});
        }
        Ok(list)
    }
    pub fn roll_source(&self, track: &str, song: &SampleArrangement) -> Result<Value> {
        if !song.tracks.iter().any(|t| t.id == track) {
            return Err("Unknown track".into());
        }
        Ok(
            json!({"track_id":track,"filters":self.doc.pools.roll_filters(track),"character":self.doc.pools.character_roll_tracks.contains(track),"roll_source":self.doc.pools.track_roll_sources.get(track).copied().unwrap_or_default()}),
        )
    }
    pub fn candidate_details(
        &self,
        source: &Source,
        track: Option<&str>,
        analysis: bool,
        slice: Option<usize>,
    ) -> Result<Value> {
        let w = self.bound_workspace()?;
        self.check_scope(track, source)?;
        let mut result = if analysis {
            w.library_analysis_view(source, slice, slice.is_none())?
        } else {
            w.library_sample_metadata(source)?
        };
        result["origin"] = json!(source);
        result["name"] = json!(source.path.rsplit('/').next());
        Ok(result)
    }
    pub fn assets(&self, song: &SampleArrangement) -> Result<Value> {
        let w = self.bound_workspace()?;
        let media = &w.song()?.media;
        let mut usage = BTreeMap::<&str, Vec<Value>>::new();
        for track in &song.tracks {
            let mut counts = BTreeMap::<&str, usize>::new();
            for r in &track.regions {
                *counts.entry(&r.sample).or_default() += 1;
            }
            for (sample, count) in counts {
                usage
                    .entry(sample)
                    .or_default()
                    .push(json!({"track_id":track.id,"name":track.name,"region_count":count}));
            }
        }
        Ok(json!(self.doc.assets.iter().map(|a|{
            let staged=self.staged.iter().any(|(_,v,_)|v.id==a.id);
            json!({"asset_id":a.id,"name":a.name,"origin":a.origin,"staged":staged,"missing":!staged && !self.root.join(&a.path).is_file(),"available":staged || media.get(&a.name).is_some(),"used_by":usage.remove(a.name.as_str()).unwrap_or_default()})
        }).collect::<Vec<_>>()))
    }
    /// Read the indexed library source recorded on this exact project asset (including staged imports).
    pub fn asset_details(&self, id: &str, analysis: bool, slice: Option<usize>) -> Result<Value> {
        let asset = self
            .doc
            .assets
            .iter()
            .find(|a| a.id == id)
            .ok_or("Unknown project asset ID")?;
        if analysis && asset.processing.is_some() {
            let w = self.bound_workspace()?;
            let mut v = if self.staged.iter().any(|(_, a, _)| a.id == id) {
                json!({"analysis_source":"project_render","audio_file_analysis_status":"pending_commit","audio_file_analysis":null})
            } else {
                let cache = w
                    .render_analysis
                    .as_ref()
                    .ok_or("Project analysis unavailable")?;
                super::library::analysis_view(
                    cache.detail(&self.root.join(&asset.path))?,
                    slice,
                    slice.is_none(),
                )?
            };
            v["asset_id"] = json!(id);
            v["name"] = json!(asset.name);
            return Ok(v);
        }
        let origin = asset.origin.as_ref().ok_or(
            "Project asset has no indexed library origin; no cached library record is available",
        )?;
        let w = self.bound_workspace()?;
        let mut v = if analysis {
            w.library_analysis_view(origin, slice, slice.is_none())?
        } else {
            w.library_sample_metadata(origin)?
        };
        v["asset_id"] = json!(id);
        v["name"] = json!(asset.name);
        v["origin"] = json!(origin);
        Ok(v)
    }
    pub fn import(&mut self, source: Source, track: Option<&str>) -> Result<Value> {
        let w = self.workspace.lock().unwrap();
        self.check_scope(track, &source)?;
        let path = w.catalog.indexed_path(&source)?;
        self.used.push((source.clone(), track.map(str::to_owned)));
        if let Some(a) = self.doc.assets.iter().find(|a| {
            a.origin.as_ref() == Some(&source)
                && (w
                    .song()
                    .ok()
                    .is_some_and(|s| s.media.get(&a.name).is_some())
                    || self.staged.iter().any(|(_, v, _)| v.id == a.id))
        }) {
            return Ok(json!({"asset_id":a.id,"name":a.name,"origin":a.origin}));
        }
        drop(w);
        let dir = self.root.join("Samples");
        if dir.canonicalize().ok().as_ref() != Some(&dir) {
            return Err("Invalid project Samples directory".into());
        }
        let mut asset = self.doc.asset(
            path.file_name()
                .and_then(|v| v.to_str())
                .ok_or("Invalid filename")?,
        );
        asset.origin = Some(source);
        let mut tmp = tempfile::Builder::new()
            .suffix(&format!(
                ".{}",
                path.extension().unwrap_or_default().to_string_lossy()
            ))
            .tempfile_in(dir)
            .map_err(|e| e.to_string())?;
        std::io::copy(
            &mut fs::File::open(path).map_err(|e| e.to_string())?,
            &mut tmp,
        )
        .map_err(|e| e.to_string())?;
        tmp.as_file().sync_all().map_err(|e| e.to_string())?;
        let audio = document::decode(tmp.path())?;
        self.staged.push((tmp, asset.clone(), audio));
        self.doc.assets.push(asset.clone());
        Ok(json!({"asset_id":asset.id,"name":asset.name,"origin":asset.origin}))
    }
    pub fn place(
        &self,
        song: &mut SampleArrangement,
        duration: &mut f64,
        track: &str,
        asset: &str,
        starts: &[f64],
        length: Option<f64>,
    ) -> Result<Vec<String>> {
        let a = self
            .doc
            .assets
            .iter()
            .find(|a| a.id == asset)
            .ok_or("Unknown project asset ID")?;
        let w = self.workspace.lock().unwrap();
        let data = self
            .staged
            .iter()
            .find(|(_, v, _)| v.id == asset)
            .map(|(_, _, d)| d)
            .or_else(|| w.current.as_ref()?.media.get(&a.name));
        let Some(AudioData::Preloaded(data)) = data else {
            return Err("Relink the missing sample".into());
        };
        let len = length.unwrap_or(data.samples.len() as f64 / data.sample_rate as f64);
        super::append_sample_regions(song, duration, track, &a.name, starts, len)
    }
    pub fn commit(
        &mut self,
        w: &mut Workspace,
        song: &SampleArrangement,
        duration: f64,
    ) -> Result<bool> {
        if w.session != self.session || w.song()?.bytes != self.original {
            return Err("Project changed. Draft discarded.".into());
        }
        // Approval or catalog changes during a media transaction require a fresh turn.
        if !std::sync::Arc::ptr_eq(&self.base_catalog, &w.catalog) {
            return Err("Library changed during this turn. Retry the edit.".into());
        }
        for (s, _) in &self.used {
            w.catalog.indexed_path(s)?;
        }
        for s in &self.rolled_sources {
            w.catalog.indexed_path(s)?;
        }
        let mut next = self.doc.clone();
        next.master_gain_db = song.master_gain_db.unwrap_or(next.master_gain_db);
        next.arrangement = next.translate(song, true)?;
        for t in &self.doc.arrangement.tracks {
            if !song.tracks.iter().any(|kept| kept.id == t.id) {
                next.pools.remove_track(&t.id);
            }
        }
        next.duration_seconds = duration;
        let cat = (!std::sync::Arc::ptr_eq(&self.catalog, &self.base_catalog))
            .then(|| self.catalog.clone());
        next.validate()?;
        if json!(next) == json!(w.song()?.doc) {
            return Ok(false);
        }
        let mut before = w.revision()?;
        if !self.staged.is_empty() {
            before.assets = Some(w.song()?.doc.assets.clone());
        }
        let mut renders = vec![];
        let mut published = vec![];
        let mut audio = vec![];
        let result = (|| {
            for (tmp, p) in self.patches.drain(..) {
                tmp.persist_noclobber(&p).map_err(|e| e.to_string())?;
                published.push(p);
            }
            for (tmp, a, data) in self.staged.drain(..) {
                let dest = self.root.join(a.path);
                tmp.persist_noclobber(&dest).map_err(|e| e.to_string())?;
                if a.processing.is_some() {
                    renders.push(dest.clone());
                }
                published.push(dest);
                audio.push((a.name, data));
            }
            if let Some(c) = &cat {
                c.persist(&w.prefs)?;
            }
            w.current.as_mut().unwrap().save(next)
        })();
        if let Err(e) = result {
            for p in published {
                let _ = fs::remove_file(p);
            }
            return Err(e);
        }
        if let Some(cache) = &w.render_analysis {
            for path in renders {
                cache.schedule(path);
            }
        }
        for (n, d) in audio {
            w.song()?.media.insert(n, d);
        }
        if let Some(c) = cat {
            w.catalog = c;
        }
        w.undo.push(before);
        w.redo.clear();
        w.reload = true;
        Ok(true)
    }
}
impl Workspace {
    pub(crate) fn citation_details(
        &self,
        c: &crate::agent::Citation,
    ) -> Result<(Value, Option<String>)> {
        let song = self.song()?;
        let asset = if let Some(id) = &c.asset_id {
            song.doc.assets.iter().find(|a| &a.id == id)
        } else {
            let mut matching = song
                .doc
                .assets
                .iter()
                .filter(|a| !c.folder && c.source.is_some() && a.origin == c.source);
            matching.next().filter(|_| matching.next().is_none())
        };
        let src = c.source.as_ref();
        let lib = src.and_then(|s| self.catalog.get(&s.library).ok());
        let meta = src
            .filter(|_| !c.folder)
            .and_then(|s| self.library_sample_metadata(s).ok());
        let library_online = src.is_some_and(|s| !c.folder && self.catalog.indexed_path(s).is_ok());
        let count = src.zip(lib).filter(|_| c.folder).and_then(|(s, l)| {
            (l.root.join(&s.path).is_dir()
                && (s.path.is_empty() || l.folders.contains(&s.path))
                && self.catalog.owns(l, &s.path))
            .then(|| {
                let prefix = format!("{}/", s.path);
                l.files
                    .iter()
                    .filter(|f| {
                        (s.path.is_empty() || f.starts_with(&prefix)) && self.catalog.owns(l, f)
                    })
                    .count()
            })
        });
        let duration = asset
            .and_then(|a| song.media.get(&a.name))
            .and_then(|data| match data {
                AudioData::Preloaded(d) => Some(d.duration_in_seconds()),
                _ => None,
            });
        Ok((
            json!({"library_name":lib.map(|l|&l.name),"path":src.map(|s|&s.path),"can_audition":!c.folder && if c.asset_id.is_some() {duration.is_some()} else {library_online},"library_available":count.is_some()||meta.is_some(),"project_path":asset.map(|a|&a.path),"duration_seconds":duration,"sample_count":count,"metadata":meta}),
            asset.map(|a| a.name.clone()),
        ))
    }
    pub fn agent_folder_choices(&self, query: &str, limit: usize) -> Value {
        let q = query.to_lowercase();
        let mut rows = vec![];
        for s in self.media_tree() {
            let Ok(l) = self.catalog.get(&s.library) else {
                continue;
            };
            let label = if self
                .catalog
                .libraries
                .iter()
                .filter(|x| x.name == l.name)
                .count()
                > 1
            {
                format!("{} [{}]", l.name, l.id)
            } else {
                l.name.clone()
            };
            let label = if s.path.is_empty() {
                label
            } else {
                format!("{label}/{}", s.path)
            };
            let lc = label.to_lowercase();
            let leaf = lc.rsplit('/').next().unwrap();
            let rank = if q.is_empty() {
                if !s.path.is_empty() {
                    continue;
                }
                0
            } else if q.ends_with('/') {
                if lc.rsplit_once('/').map(|(p, _)| p) != Some(q.trim_end_matches('/')) {
                    continue;
                }
                0
            } else if leaf == q {
                0
            } else if leaf.starts_with(&q) {
                1
            } else if lc.contains(&q) {
                2
            } else {
                continue;
            };
            rows.push((rank, label, s));
        }
        rows.sort();
        json!(
            rows.into_iter()
                .filter(|(_, _, source)| self.catalog.validate_pool_folder(source).is_ok())
                .take(limit)
                .map(|(_, label, s)| json!({"label":label,"library":s.library,"path":s.path}))
                .collect::<Vec<_>>()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    #[test]
    fn unavailable_pool_retry_is_scoped_to_the_target() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for folder in ["Lost/Kicks", "Available/Kicks"] {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join("beat.wav"), []).unwrap();
        }
        let mut w = Workspace::new(root.join("prefs")).unwrap();
        w.open(document::new_project(&root.join("Song")).unwrap())
            .unwrap();
        let lost = w.register_library(&root.join("Lost")).unwrap();
        let good = w.register_library(&root.join("Available")).unwrap();
        fs::rename(root.join("Lost"), root.join("Moved")).unwrap();
        let matches = w.agent_folder_choices("Kicks", 1);
        assert_eq!(matches[0]["library"], good);
        assert!(
            w.agent_folder_choices("Lost/", 10)
                .as_array()
                .unwrap()
                .is_empty()
        );
        let base = w.song().unwrap().doc.arrangement.clone();
        let track = base.tracks[0].id.clone();
        let mut draft = crate::agent::Draft::new(base.clone(), 16., false);
        let shared = Arc::new(Mutex::new(w));
        draft.media = Some(MediaDraft::new(shared.clone(), vec![]).unwrap());
        let pool = |id: &str| json!({"track_id":track,"folders":[{"library":id,"path":"Kicks"}]});
        assert!(draft.call("set_library_pool", &pool(&lost)).is_err());
        draft
            .call("set_library_pool", &json!({"folders":[]}))
            .unwrap();
        assert!(draft.changes(&base).unwrap_err().contains(&track));
        draft.call("set_library_pool", &pool(&good)).unwrap();
        draft.changes(&base).unwrap();
        let mut w = shared.lock().unwrap();
        assert!(
            draft
                .media
                .unwrap()
                .commit(&mut w, &draft.song, draft.duration)
                .unwrap()
        );
        assert_eq!(
            w.song().unwrap().doc.pools.tracks[&track].scopes[0].library,
            good
        );
        w.replay(false).unwrap();
        assert!(!w.song().unwrap().doc.pools.tracks.contains_key(&track));
    }
    #[test]
    fn staged_song_pool_beat_and_imports_share_one_revision() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let drums = root.join("Pack/Drums");
        fs::create_dir_all(&drums).unwrap();
        // Mono, 8 kHz, 0.1 seconds of signed 16-bit PCM.
        let mut wave = b"RIFF".to_vec();
        wave.extend(1636u32.to_le_bytes());
        wave.extend(b"WAVEfmt ");
        wave.extend(16u32.to_le_bytes());
        wave.extend(1u16.to_le_bytes());
        wave.extend(1u16.to_le_bytes());
        wave.extend(8000u32.to_le_bytes());
        wave.extend(16000u32.to_le_bytes());
        wave.extend(2u16.to_le_bytes());
        wave.extend(16u16.to_le_bytes());
        wave.extend(b"data");
        wave.extend(1600u32.to_le_bytes());
        wave.resize(1644, 0);
        let tags = include_bytes!("../../../fframes-media/tests/fixtures/apple-tags.bplist");
        wave.extend(b"adLD");
        wave.extend((tags.len() as u32).to_le_bytes());
        wave.extend(tags);
        if tags.len() % 2 != 0 {
            wave.push(0);
        }
        let size = (wave.len() - 8) as u32;
        wave[4..8].copy_from_slice(&size.to_le_bytes());
        fs::write(drums.join("kick.wav"), wave).unwrap();
        let mut w = Workspace::new(root.join("prefs")).unwrap();
        w.open(document::new_project(&root.join("Song")).unwrap())
            .unwrap();
        let lib = w.register_library(&root.join("Pack")).unwrap();
        let source = Source {
            library: lib.clone(),
            path: "Drums/kick.wav".into(),
        };
        w.set_pool(
            None,
            Some(vec![Source {
                library: lib,
                path: "Drums".into(),
            }]),
        )
        .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            w.finish_scans();
            if w.library_sample_metadata(&source).unwrap()["audio_file_metadata_status"] == "ready"
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "file metadata did not become ready"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let before = json!(w.song().unwrap().doc);
        let mut song = w.song().unwrap().doc.arrangement.clone();
        let mut duration = w.song().unwrap().doc.duration_seconds;
        let track = song.tracks[0].id.clone();
        // The native window consumes the initial open/reload before starting a turn.
        w.begin_generation();
        let shared = Arc::new(Mutex::new(w));
        let mut draft = MediaDraft::new(shared.clone(), vec![]).unwrap();
        assert_eq!(draft.folders("Pack/")[0]["path"], "Drums");
        let id = draft.import(source.clone(), None).unwrap()["asset_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let w_library = source.library.clone();
        assert_eq!(draft.import(source, None).unwrap()["asset_id"], id);
        for plan in [true, false] {
            let mut agent = crate::agent::Draft::new(song.clone(), duration, plan);
            agent.media = Some(draft);
            let candidate = agent
                .call(
                    "get_library_sample_metadata",
                    &json!({"source":{"library":w_library,"path":"Drums/kick.wav"}}),
                )
                .unwrap();
            assert_eq!(
                candidate["audio_file_metadata"]["apple"]["tag_groups"]["Effects"][0]["label"],
                "Test Effect"
            );
            for (tool, field, other) in [
                (
                    "get_project_asset_analysis",
                    "audio_file_analysis",
                    "audio_file_metadata",
                ),
                (
                    "get_project_asset_metadata",
                    "audio_file_metadata",
                    "audio_file_analysis",
                ),
            ] {
                assert!(
                    agent.call(tool, &json!({"asset_id":"kick.wav"})).is_err(),
                    "filename must not be used as an ID"
                );
                let data = agent.call(tool, &json!({"asset_id":id})).unwrap();
                if tool == "get_project_asset_metadata" {
                    assert_eq!(
                        data[field]["apple"]["tag_groups"]["Effects"][0]["label"],
                        "Test Effect"
                    );
                }
                assert_eq!(data["asset_id"], id);
                assert_eq!(data["origin"]["path"], "Drums/kick.wav");
                assert!(data.get(field).is_some() && data.get(other).is_none());
            }
            assert!(agent.affected.is_empty());
            draft = agent.media.take().unwrap();
        }
        song.tracks[0].state.locked = true;
        assert!(
            draft
                .place(&mut song, &mut duration, &track, &id, &[0.], None)
                .is_err()
        );
        song.tracks[0].state.locked = false;
        let starts = (0..16).map(|i| i as f64 * 0.5).collect::<Vec<_>>();
        let ids = draft
            .place(&mut song, &mut duration, &track, &id, &starts, None)
            .unwrap();
        assert_eq!(ids.len(), 16);
        let staged_assets = draft.assets(&song).unwrap();
        assert_eq!(staged_assets[0]["staged"], true);
        assert_eq!(staged_assets[0]["missing"], false);
        assert_eq!(staged_assets[0]["used_by"][0]["region_count"], 16);
        let mut w = shared.lock().unwrap();
        assert_eq!(json!(w.song().unwrap().doc), before);
        let history = w.undo.len();
        assert!(draft.commit(&mut w, &song, duration).unwrap());
        let after = json!(w.song().unwrap().doc);
        assert_eq!(after["pools"], before["pools"]);
        assert_eq!(w.undo.len(), history + 1);
        w.replay(false).unwrap();
        assert_eq!(json!(w.song().unwrap().doc), before);
        w.replay(true).unwrap();
        assert_eq!(json!(w.song().unwrap().doc), after);
    }
}

#[cfg(test)]
#[test]
fn draft_analysis_and_atomic_roll() {
    use std::sync::{Arc, Mutex};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let pack = root.join("pack");
    fs::create_dir(&pack).unwrap();
    let x = (0..44100)
        .map(|i| {
            if i < 3800 {
                0.4 * (i as f32 * 0.08).sin()
            } else {
                0.
            }
        })
        .collect::<Vec<_>>();
    fs::write(
        pack.join("snare.wav"),
        fframes::encode_wav(&x, &x, 44100, false),
    )
    .unwrap();
    let mut w = Workspace::new(root.join("prefs")).unwrap();
    w.open(document::new_project(&root.join("Song")).unwrap())
        .unwrap();
    let lib = w.register_library(&pack).unwrap();
    w.set_pool(
        None,
        Some(vec![Source {
            library: lib.clone(),
            path: String::new(),
        }]),
    )
    .unwrap();
    w.begin_generation();
    let song = w.song().unwrap().doc.arrangement.clone();
    let track = &song.tracks[0].id;
    let before = json!(w.song().unwrap().doc);
    let shared = Arc::new(Mutex::new(w));
    let source = json!({"library":lib,"path":"snare.wav"});
    let mut d = crate::agent::Draft::new(song.clone(), 32., true);
    d.media = Some(MediaDraft::new(shared.clone(), vec![]).unwrap());
    assert!(d.call("batch_edit_regions", &json!({})).is_err());
    assert_eq!(
        d.call("analyze_rhythm_grid", &json!({"source":source,"bpm":120}))
            .unwrap()["total_steps"],
        8
    );
    assert!(
        d.call(
            "analyze_rhythm_grid",
            &json!({"source":{"library":lib,"path":"../snare.wav"},"bpm":120})
        )
        .is_err()
    );
    assert!(d.call("analyze_mix", &json!({"end_seconds":2})).unwrap()["integrated_lufs"].is_null());
    d.plan = false;
    let asset = d
        .call("import_library_sample", &json!({"source":source}))
        .unwrap()["asset_id"]
        .clone();
    let edits=(0..16).map(|i|json!({"asset_id":asset,"track_id":track,"start_quarters":i as f64/4.,"duration_seconds":0.125,"gain_db":i-18,"pan":if i%2==0{-0.25}else{0.25},"effects":[{"highpass":{"hz":100+i,"q":0.707}}]})).collect::<Vec<_>>();
    let batch = json!({"batch_id":"snare","edits":edits});
    let mut bad = batch.clone();
    bad["edits"][5]["pan"] = json!(3.);
    assert!(
        d.call("batch_edit_regions", &bad)
            .unwrap_err()
            .contains("edits[5]")
    );
    assert!(d.song.tracks[0].regions.is_empty());
    assert!(d.changes(&song).is_err());
    d.song.tracks[0].state.locked = true;
    assert!(d.call("batch_edit_regions", &batch).is_err());
    d.song.tracks[0].state.locked = false;
    let ids = d.call("batch_edit_regions", &batch).unwrap()["region_ids"].clone();
    assert_eq!(ids.as_array().unwrap().len(), 16);
    let a = d.call("analyze_mix", &json!({"end_seconds":2})).unwrap();
    let grid = d
        .call("analyze_rhythm_grid", &json!({"region_id":ids[0]}))
        .unwrap();
    let changes = ids
        .as_array()
        .unwrap()
        .iter()
        .map(|id| json!({"region_id":id,"gain_db":-30}))
        .collect::<Vec<_>>();
    d.call(
        "batch_edit_regions",
        &json!({"batch_id":"adjust","edits":changes}),
    )
    .unwrap();
    let b = d.call("analyze_mix", &json!({"end_seconds":2})).unwrap();
    assert!(a["integrated_lufs"].as_f64().unwrap() > b["integrated_lufs"].as_f64().unwrap() + 10.);
    let lower = d
        .call("analyze_rhythm_grid", &json!({"region_id":ids[0]}))
        .unwrap();
    assert!(grid["rms_dbfs"][0].as_f64().unwrap() > lower["rms_dbfs"][0].as_f64().unwrap() + 11.);
    assert!(d.changes(&song).is_ok());
    let mut w = shared.lock().unwrap();
    assert_eq!(json!(w.song().unwrap().doc), before);
    let n = w.undo.len();
    d.media
        .as_mut()
        .unwrap()
        .commit(&mut w, &d.song, d.duration)
        .unwrap();
    assert_eq!(w.undo.len(), n + 1);
    let after = json!(w.song().unwrap().doc);
    w.replay(false).unwrap();
    assert_eq!(json!(w.song().unwrap().doc), before);
    w.replay(true).unwrap();
    assert_eq!(
        json!(document::Loaded::open(&root.join("Song")).unwrap().doc),
        after
    );
}

#[test]
fn rhythm_roll_combinations_use_the_scoped_editor_operation() {
    use std::sync::{Arc, Mutex};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let pack = root.join("Pack");
    fs::create_dir_all(pack.join("Allowed")).unwrap();
    for (i, path) in [
        "Allowed/Kick A 120bpm.wav",
        "Allowed/Kick B 120bpm.wav",
        "Kick C 120bpm.wav",
    ]
    .iter()
    .enumerate()
    {
        let x: Vec<_> = (0..88200)
            .map(|n| {
                let t = (n % 22050) as f32;
                (t * (0.016 + i as f32 * 0.003)).sin() * (-t / 2200.).exp() * 0.5
            })
            .collect();
        let mut wav = fframes::encode_wav(&x, &x, 44100, false);
        let tags = include_bytes!("../../../fframes-media/tests/fixtures/apple-tags.bplist");
        wav.extend(b"adLD");
        wav.extend((tags.len() as u32).to_le_bytes());
        wav.extend(tags);
        if tags.len() % 2 != 0 {
            wav.push(0)
        }
        let size = (wav.len() - 8) as u32;
        wav[4..8].copy_from_slice(&size.to_le_bytes());
        fs::write(pack.join(path), wav).unwrap();
    }
    let mut w = Workspace::new(root.join("prefs")).unwrap();
    w.open(document::new_project(&root.join("Song")).unwrap())
        .unwrap();
    let lib = w.register_library(&pack).unwrap();
    w.set_pool(
        None,
        Some(vec![Source {
            library: lib.clone(),
            path: "Allowed".into(),
        }]),
    )
    .unwrap();
    let start = std::time::Instant::now();
    while w.library_work_pending() {
        w.finish_scans();
        assert!(start.elapsed().as_secs() < 30);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    w.begin_generation();
    let song = w.song().unwrap().doc.arrangement.clone();
    let track = &song.tracks[0].id;
    let shared = Arc::new(Mutex::new(w));
    for mask in 0..16 {
        let mut d = crate::agent::Draft::new(song.clone(), 32., true);
        d.media = Some(MediaDraft::new(shared.clone(), vec![]).unwrap());
        assert_eq!(
            d.call("get_track_roll_source", &json!({"track_id":track}))
                .unwrap()["filters"]["rhythm"],
            false
        );
        assert!(
            d.call("audition_library_match", &json!({"mode":"stop"}))
                .is_err()
        );
        assert!(
            d.call(
                "set_library_rhythm_timing",
                &json!({"source":"fake","bpm":130})
            )
            .is_err()
        );
        d.plan = false;
        let asset = d
            .call(
                "import_library_sample",
                &json!({"source":{"library":lib,"path":"Allowed/Kick A 120bpm.wav"}}),
            )
            .unwrap()["asset_id"]
            .clone();
        d.call("batch_edit_regions",&json!({"batch_id":"loops","edits":[{"asset_id":asset,"track_id":track,"start_quarters":0},{"asset_id":asset,"track_id":track,"start_quarters":4}]})).unwrap();
        for (i, filter) in ["rhythm", "filename", "tags", "character"]
            .iter()
            .enumerate()
        {
            let enabled = mask & (1 << i) != 0;
            d.call(
                "set_track_roll_filter",
                &json!({"track_id":track,"filter":filter,"enabled":enabled}),
            )
            .unwrap();
            assert_eq!(
                d.call("get_track_roll_source", &json!({"track_id":track}))
                    .unwrap()["filters"][*filter],
                enabled
            );
        }
        d.call(
            "roll_regions",
            &json!({"track_id":track,"entire_track":true}),
        )
        .unwrap_or_else(|e| panic!("mask {mask}: {e}"));
        assert!(
            d.song.tracks[0]
                .regions
                .iter()
                .all(|r| r.sample == "Kick B 120bpm.wav"),
            "mask {mask}"
        );
    }
}
