//! Project-owned imports remain temporary until the complete chat edit commits.
pub(super) mod jobs;
mod library_operations;
mod summaries;
pub(crate) use super::file_metadata::FileStamp;
use super::{
    Shared, Workspace,
    document::{self, Document, Result},
    library::Source,
};
use fframes::{AudioData, SampleArrangement};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::PathBuf};
pub(crate) struct MediaDraft {
    settings: crate::agent::settings::AgentSettings,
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
    #[cfg(test)]
    pub fn new(workspace: Shared, mentions: Vec<Source>) -> Result<Self> {
        Self::with_settings(
            workspace,
            mentions,
            crate::agent::settings::AgentSettings::preset(true),
        )
    }
    pub fn with_settings(
        workspace: Shared,
        mentions: Vec<Source>,
        settings: crate::agent::settings::AgentSettings,
    ) -> Result<Self> {
        let w = workspace.lock().unwrap();
        let song = w.song()?;
        Ok(Self {
            workspace: workspace.clone(),
            settings,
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
    pub(crate) fn indexed_stamp(&self, source: &Source) -> Option<FileStamp> {
        self.catalog
            .get(&source.library)
            .ok()?
            .file_stamps
            .as_ref()?
            .get(&source.path)
            .copied()
    }
    pub(crate) fn planned_sample(
        &self,
        source: &Source,
        stamp: FileStamp,
        track: Option<&str>,
    ) -> Result<Value> {
        self.check_scope(track, source)?;
        let w = self.bound_workspace()?;
        let path = w.catalog.indexed_path(source)?;
        if self.indexed_stamp(source) != Some(stamp) || FileStamp::read(&path) != Some(stamp) {
            return Err("Sample changed since selection. Search again.".into());
        }
        let mut row = json!(source);
        let db = super::derived_features::open(&w);
        super::derived_features::attach(&w, db.as_ref(), source, &mut row, Some(&mut 0));
        Ok(row)
    }
    pub fn folders(&self, query: &str, offset: usize, limit: usize) -> Result<Value> {
        let w = self.bound_workspace()?;
        let (_, scopes, exclusions, approved) = self.rules(None, true);
        let (total, mut rows) = w.folder_page(query, offset, limit, true);
        let mut counts = BTreeMap::new();
        for row in &rows {
            counts.insert(
                (
                    row["library"].as_str().unwrap(),
                    row["path"].as_str().unwrap(),
                ),
                0usize,
            );
        }
        if approved {
            for l in &w.catalog.libraries {
                if !scopes.iter().any(|s| s.library == l.id) {
                    continue;
                }
                for f in &l.files {
                    if !w.catalog.owns(l, f)
                        || !super::library::included(scopes, exclusions, &l.id, f)
                    {
                        continue;
                    }
                    let mut path = f.as_str();
                    loop {
                        path = path.rsplit_once('/').map_or("", |v| v.0);
                        if let Some(n) = counts.get_mut(&(l.id.as_str(), path)) {
                            *n += 1;
                        }
                        if path.is_empty() {
                            break;
                        }
                    }
                }
            }
        }
        let totals: Vec<_> = rows
            .iter()
            .map(|r| counts[&(r["library"].as_str().unwrap(), r["path"].as_str().unwrap())])
            .collect();
        for (row, n) in rows.iter_mut().zip(totals) {
            row["eligible_samples"] = json!(n);
        }
        let end = offset.saturating_add(rows.len());
        Ok(json!({"results":rows,"total":total,"next_offset":(end<total).then_some(end)}))
    }
    pub fn pool(&self, track: Option<&str>) -> Result<Value> {
        let w = self.bound_workspace()?;
        Ok(self.pool_view(&w, track, false))
    }
    /// Plain names only select among the effective pool's libraries. IDs take precedence.
    fn library_ref<'a>(&'a self, input: &str, scopes: &[Source]) -> Result<&'a str> {
        let key = input.trim();
        if let Ok(l) = self.catalog.get(key) {
            return Ok(&l.id);
        }
        let mut found = self.catalog.libraries.iter().filter(|l| {
            scopes.iter().any(|s| s.library == l.id) && l.name.eq_ignore_ascii_case(key)
        });
        let l=found.next().ok_or("Unknown library name or ID in this pool. Use get_library_pool to see available names and IDs.")?;
        if found.next().is_some() {
            return Err("Multiple libraries in this pool have that name. Use a library ID from get_library_pool.".into());
        }
        Ok(&l.id)
    }
    pub fn agent_search(
        &self,
        library: Option<&str>,
        track: Option<&str>,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value> {
        let w = self.bound_workspace()?;
        let (mode, inc, exc, approved) = self.rules(track, true);
        let inc = self.narrow_library(library, inc, approved)?;
        let inc = inc.as_ref();
        w.search_rules(
            inc,
            exc,
            approved,
            query,
            offset,
            limit,
            self.catalog.describe_pool(mode, track, inc, exc, approved),
            (self.settings.search_metadata, self.settings.rhythm),
            None,
        )
    }
    pub(crate) fn sound_pages(
        &self,
        library: Option<&str>,
        requests: &[super::library::SearchPage],
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<Vec<Value>> {
        let w = self.bound_workspace()?;
        let (_, inc, exc, approved) = self.rules(None, true);
        let scopes = self.narrow_library(library, inc, approved)?;
        w.search_pages(
            &scopes,
            exc,
            approved,
            requests,
            Value::Null,
            (true, true),
            Some(stop),
        )
    }
    fn narrow_library<'a>(
        &self,
        library: Option<&str>,
        inc: &'a [Source],
        approved: bool,
    ) -> Result<std::borrow::Cow<'a, [Source]>> {
        let Some(input) = library else {
            return Ok(std::borrow::Cow::Borrowed(inc));
        };
        let id = self.library_ref(input, inc)?;
        let narrowed = inc
            .iter()
            .filter(|s| s.library == id)
            .cloned()
            .collect::<Vec<_>>();
        if !approved || narrowed.is_empty() {
            return Err("Library is outside the approved search pool".into());
        }
        Ok(std::borrow::Cow::Owned(narrowed))
    }
    pub(crate) fn harmony(
        &self,
        song: &SampleArrangement,
        selection: &std::collections::BTreeSet<String>,
        a: &Value,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<Value> {
        let w = self.bound_workspace()?;
        if let Some(s) = a.get("source") {
            self.check_scope(
                a["track_id"].as_str(),
                &serde_json::from_value(s.clone()).map_err(|e| e.to_string())?,
            )?;
        }
        let mut targets =
            super::harmonic::targets(&self.doc, &self.root, &self.catalog, song, selection, a)?;
        if a.get("source").is_none() {
            for t in &mut targets {
                if let Some((file, _, _)) = self
                    .staged
                    .iter()
                    .find(|(_, asset, _)| asset.name == t.name)
                {
                    t.file = file.path().to_owned()
                }
            }
        }
        let p = w.prefs.clone();
        drop(w);
        super::harmonic::analyze(&p, &targets, stop)?.page(a)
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
        if name == "analyze_energy_map" {
            drop(w);
            return snap.energy(a.clone(), stop, false);
        }
        if name == "listen_to_mix" {
            drop(w);
            return snap.listen(a.clone(), stop);
        }
        if name == "analyze_mix" {
            drop(w);
            if let Some(rows) = a.get("requests").and_then(Value::as_array) {
                return snap.mix_batch(rows, stop, self.settings.workers.limit());
            }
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
    /// Resolve loop timing from the full asset, independently of the search request.
    pub(crate) fn loop_bpm(&self, id: &str, seconds: f64) -> Option<f64> {
        let asset = self.doc.assets.iter().find(|a| a.id == id)?;
        self.bound_workspace().ok()?.loop_bpm(asset, seconds)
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
    pub fn window_command(&self, command: crate::session::SessionCommand) -> Result<Value> {
        use crate::session::SessionCommand::*;
        if !matches!(
            command,
            GetSessionState
                | GetVisibleArrangement
                | GetTrackStringInfo { .. }
                | ListLanes { .. }
                | GetAgentActivity { .. }
                | ListAgentTurnRegions { .. }
                | SetTrackHeaders { .. }
                | SetLayout {
                    library_width: Some(_),
                    header_width: None,
                    inspector_width: None,
                    picture_fraction: None
                }
                | SetInspector { .. }
                | SetSnapPlayhead { .. }
        ) {
            return Err("Not a supported Agent window command".into());
        }
        // Release the workspace lock before calling the window thread.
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
            json!({"tab":w.media_tab(),"browser":w.browser.as_ref().map(|b|json!({"location":b.location,"breadcrumbs":b.breadcrumbs,"layout":b.layout,"assignment_target":if b.track.is_some(){"track"}else{"song"},"track_id":b.track,"query":b.query,"kind":b.kind}))}),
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
    pub fn refresh_library(&self, id: &str) -> Result<Value> {
        let mut w = self.bound_workspace()?;
        let key = w.refresh_library(id)?;
        Ok(json!({"library_id":key,"state":w.scan_status[&key]["state"]}))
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
            json!({"track_id":track,"semantic":self.doc.pools.semantic_roll.get(track).cloned().unwrap_or_default(),"filters":self.doc.pools.roll_filters(track),"character":self.doc.pools.character_roll_tracks.contains(track),"roll_source":self.doc.pools.track_roll_sources.get(track).copied().unwrap_or_default()}),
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
        let db = (self.settings.project_details || self.settings.rhythm)
            .then(|| super::derived_features::open(&w))
            .flatten();
        let mut rows = Vec::new();
        for a in &self.doc.assets {
            let staged = self.staged.iter().any(|(_, v, _)| v.id == a.id);
            let mut row = json!({"asset_id":a.id,"name":a.name,"origin":a.origin,"staged":staged,"missing":!staged && !self.root.join(&a.path).is_file(),"available":staged || media.get(&a.name).is_some(),"used_by":usage.remove(a.name.as_str()).unwrap_or_default()});
            if !self.settings.project_details && !self.settings.rhythm {
                rows.push(row);
                continue;
            }
            let mut extra = json!({});
            if a.processing.is_some() {
                if !staged
                    && let Some(cache) = &w.render_analysis
                    && let Ok(data) = cache.detail(&self.root.join(&a.path))
                {
                    super::derived_features::render(&data, &mut extra);
                }
            } else if let Some(origin) = &a.origin {
                super::derived_features::attach(&w, db.as_ref(), origin, &mut extra, None);
            }
            super::derived_features::include(
                &mut row,
                extra,
                self.settings.project_details,
                self.settings.rhythm,
            );
            rows.push(row);
        }
        Ok(Value::Array(rows))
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
    /// Import only appends to these lists. Dropping newly staged files removes their temporary copies.
    pub(crate) fn import_checkpoint(&self) -> (usize, usize, usize) {
        (self.doc.assets.len(), self.staged.len(), self.used.len())
    }
    pub(crate) fn restore_imports(&mut self, (assets, staged, used): (usize, usize, usize)) {
        self.doc.assets.truncate(assets);
        self.staged.truncate(staged);
        self.used.truncate(used);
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
        let bank = w.song()?.media.clone();
        drop(w);
        let dir = self.root.join("Samples");
        if dir.canonicalize().ok().as_ref() != Some(&dir) {
            return Err("Invalid project Samples directory".into());
        }
        let mut asset = self.doc.asset_avoiding(
            path.file_name()
                .and_then(|v| v.to_str())
                .ok_or("Invalid filename")?,
            |key| bank.get(key).is_some(),
        );
        asset.loop_bpm = document::import_tempo(&path, &asset.name);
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
    /// Stereo RMS and peak of the imported source, before region gain.
    pub(crate) fn source_levels(&self, name: &str) -> Result<(f64, f64)> {
        let w = self.bound_workspace()?;
        let audio = self
            .staged
            .iter()
            .find(|(_, a, _)| a.name == name)
            .map(|(_, _, d)| d)
            .or_else(|| w.current.as_ref()?.media.get(name));
        let Some(AudioData::Preloaded(data)) = audio else {
            return Err("Missing loop audio".into());
        };
        let (l, r) = data.channels();
        let mut sum = 0.;
        let mut peak = 0_f64;
        for &x in l.iter().chain(r) {
            let x = f64::from(x);
            sum += x * x;
            peak = peak.max(x.abs());
        }
        let rms = (sum / (l.len() + r.len()) as f64).sqrt();
        if !rms.is_finite() || rms <= 0. {
            return Err(format!("Silent or invalid source: {name}"));
        }
        Ok((rms, peak))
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
        super::append_sample_regions(
            song,
            duration,
            track,
            &a.name,
            starts,
            len,
            if length.is_none() {
                w.loop_bpm(a, len)
            } else {
                None
            },
        )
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
        // A draft can explicitly import a library source that already has
        // a Roll copy. Treat that reuse like a regular project import.
        let imported: std::collections::HashSet<_> =
            self.used.iter().map(|(source, _)| source).collect();
        let mut promoted = false;
        for asset in &mut next.assets {
            if asset.roll_sha256.is_some()
                && asset.origin.as_ref().is_some_and(|s| imported.contains(s))
            {
                asset.roll_sha256 = None;
                promoted = true;
            }
        }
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
        if promoted || !self.staged.is_empty() {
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
        w.current.as_mut().unwrap().remember_roll_files(&published);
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
        Value::Array(self.folder_page(query, 0, limit, false).1)
    }
    fn folder_page(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
        count_all: bool,
    ) -> (usize, Vec<Value>) {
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
        let mut valid = rows
            .into_iter()
            .filter(|(_, _, s)| self.catalog.validate_pool_folder(s).is_ok());
        let mut total = 0;
        let mut page = Vec::new();
        for (_, label, s) in valid.by_ref() {
            if total >= offset && page.len() < limit {
                page.push(json!({"label":label,"library":s.library,"path":s.path}));
            }
            total += 1;
            if !count_all && page.len() == limit {
                break;
            }
        }
        (total, page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    #[test]
    fn plan_named_library_without_mention_respects_song_pool() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let mut w = Workspace::new(root.join("prefs")).unwrap();
        w.open(document::new_project(&root.join("Song")).unwrap())
            .unwrap();
        let mut ids = Vec::new();
        for rel in [
            "one/native-access-content",
            "two/Other",
            "three/native-access-content",
        ] {
            let dir = root.join(rel);
            fs::create_dir_all(dir.join("Drums")).unwrap();
            fs::write(dir.join("Drums/Kick.wav"), []).unwrap();
            ids.push(w.register_library(&dir).unwrap());
        }
        let src = |i: usize, path: &str| Source {
            library: ids[i].clone(),
            path: path.into(),
        };
        w.set_pool(None, Some(vec![src(0, ""), src(1, "")]))
            .unwrap();
        w.begin_generation();
        let song = w.song().unwrap().doc.arrangement.clone();
        let shared = Arc::new(Mutex::new(w));
        let draft = || {
            let mut p = crate::agent::Draft::new(song.clone(), 16., true);
            p.media = Some(MediaDraft::new(shared.clone(), vec![]).unwrap());
            p
        };
        let mut p = draft();
        let key = "native-access-content";
        let report = p
            .call("get_semantic_library", &json!({"library_id":key}))
            .unwrap();
        assert_eq!(report["library_id"], ids[0]);
        let page = p
            .call(
                "search_library_samples",
                &json!({"library_id":key,"query":"kick"}),
            )
            .unwrap();
        assert_eq!(page["total"], 1);
        assert_eq!(
            p.call("get_semantic_library", &json!({"library_id":"missing"}))
                .unwrap_err()
                .contains("Unknown library"),
            true
        );
        shared
            .lock()
            .unwrap()
            .set_pool(None, Some(vec![src(0, "Drums")]))
            .unwrap();
        let mut p = draft();
        assert!(
            p.call("get_semantic_library", &json!({"library_id":key}))
                .unwrap_err()
                .contains("entire library")
        );
        assert_eq!(
            p.call(
                "search_library_samples",
                &json!({"library_id":key,"query":"kick"})
            )
            .unwrap()["total"],
            1
        );
        shared
            .lock()
            .unwrap()
            .set_pool(None, Some(vec![src(0, ""), src(2, "")]))
            .unwrap();
        let mut p = draft();
        assert!(
            p.call("get_semantic_library", &json!({"library_id":key}))
                .unwrap_err()
                .contains("Multiple libraries")
        );
        assert_eq!(
            p.call("get_semantic_library", &json!({"library_id":ids[0]}))
                .unwrap()["library_id"],
            ids[0]
        );
    }
    #[test]
    fn semantic_agent_modes_and_approved_library_boundary() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let pack = root.join("Pack");
        fs::create_dir_all(pack.join("Allowed")).unwrap();
        let mut w = Workspace::new(root.join("prefs")).unwrap();
        w.open(document::new_project(&root.join("Song")).unwrap())
            .unwrap();
        let id = w.register_library(&pack).unwrap();
        w.begin_generation();
        let song = w.song().unwrap().doc.arrangement.clone();
        let track = &song.tracks[0].id;
        let shared = Arc::new(Mutex::new(w));
        let mut plan = crate::agent::Draft::new(song.clone(), 16., true);
        plan.media = Some(MediaDraft::new(shared.clone(), vec![]).unwrap());
        let settings = json!({"track_id":track,"settings":{"enabled":true,"strength":72,"description":"short drum"}});
        assert_eq!(
            plan.call("get_semantic_library", &json!({})).unwrap()["installed"],
            false
        );
        assert_eq!(
            plan.call("set_semantic_roll", &settings).unwrap_err(),
            "Plan is read-only"
        );
        let mut edit = crate::agent::Draft::new(song.clone(), 16., false);
        edit.media = Some(
            MediaDraft::new(
                shared.clone(),
                vec![Source {
                    library: id.clone(),
                    path: "Allowed".into(),
                }],
            )
            .unwrap(),
        );
        assert!(
            edit.call(
                "configure_semantic_library",
                &json!({"library_id":id,"files":true,"hits":false})
            )
            .is_err()
        );
        let opts =
            json!({"library_id":id,"files":true,"hits":false,"experimental":true,"acoustic":false});
        let retry = json!({"library_id":id,"group":"audio"});
        assert!(edit.call("retry_library_analysis", &retry).is_err());
        assert_eq!(
            plan.call("retry_library_analysis", &retry).unwrap_err(),
            "Plan is read-only"
        );
        assert!(edit.call("configure_derived_tags", &opts).is_err());
        assert_eq!(
            plan.call("configure_derived_tags", &opts).unwrap_err(),
            "Plan is read-only"
        );
        let mut approved = crate::agent::Draft::new(song.clone(), 16., false);
        approved.media = Some(
            MediaDraft::new(
                shared.clone(),
                vec![Source {
                    library: id.clone(),
                    path: String::new(),
                }],
            )
            .unwrap(),
        );
        assert_eq!(
            approved.call("retry_library_analysis", &retry).unwrap()["queued"],
            0
        );
        {
            use super::super::index_control::{Group, Operation};
            shared
                .lock()
                .unwrap()
                .scoped_indexing(None, Group::All, Operation::Pause)
                .unwrap();
            assert_eq!(
                plan.call("get_semantic_library", &json!({})).unwrap()["global_paused"],
                true
            );
            let hold = json!({"library_id":id,"group":"tags","operation":"pause"});
            assert!(edit.call("control_library_indexing", &hold).is_err());
            assert!(plan.call("control_library_indexing", &hold).is_err());
            assert_eq!(
                approved.call("control_library_indexing", &hold).unwrap()["local_holds"],
                json!(["tags"])
            );
            shared
                .lock()
                .unwrap()
                .scoped_indexing(None, Group::All, Operation::Resume)
                .unwrap();
            let read = approved
                .call("get_semantic_library", &json!({"library_id":id}))
                .unwrap();
            assert_eq!(read["global_paused"], false);
            assert_eq!(read["local_holds"], json!(["tags"]));
            approved
                .call(
                    "control_library_indexing",
                    &json!({"library_id":id,"group":"tags","operation":"resume"}),
                )
                .unwrap();
        }
        assert_eq!(
            approved.call("configure_derived_tags", &opts).unwrap()["status"],
            "queued"
        );
        while shared
            .lock()
            .unwrap()
            .derived
            .busy
            .load(std::sync::atomic::Ordering::Acquire)
        {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            approved
                .call("get_semantic_library", &json!({"library_id":id}))
                .unwrap()["tags"]["experimental"],
            true
        );
        edit.call("set_semantic_roll", &settings).unwrap();
        assert_eq!(
            edit.call("get_track_roll_source", &json!({"track_id":track}))
                .unwrap()["semantic"]["strength"],
            72
        );
        let mut w = shared.lock().unwrap();
        assert!(
            edit.media
                .unwrap()
                .commit(&mut w, &edit.song, edit.duration)
                .unwrap()
        );
        assert_eq!(
            w.song().unwrap().doc.pools.semantic_roll[track].amount(),
            72
        );
        w.replay(false).unwrap();
        assert!(
            !w.song()
                .unwrap()
                .doc
                .pools
                .semantic_roll
                .contains_key(track)
        );
        w.replay(true).unwrap();
        assert_eq!(
            w.song().unwrap().doc.pools.semantic_roll[track].amount(),
            72
        );
    }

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
        assert_eq!(
            draft.folders("Pack/", 0, 500).unwrap()["results"][0]["path"],
            "Drums"
        );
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
    let grids=d.call("analyze_rhythm_grid",&json!({"requests":[{"source":source,"bpm":120},{"source":{"library":lib,"path":"../snare.wav"},"bpm":120}]})).unwrap();
    assert_eq!(grids["results"][0]["total_steps"], 8);
    assert!(grids["results"][1]["error"].is_string());
    for args in [
        json!({"requests":[]}),
        json!({"requests":[{"requests":[{}]}]}),
        json!({"requests":[{}],"cycle":true}),
        json!({"requests":vec![json!({});65]}),
    ] {
        assert!(d.call("analyze_mix", &args).is_err());
    }
    let mixes=d.call("analyze_mix",&json!({"requests":[{"track_ids":[track],"end_seconds":2},{"start_seconds":3,"end_seconds":4}]})).unwrap();
    assert_eq!(mixes["results"][0]["duration_seconds"], 2.);
    assert_eq!(mixes["results"][1]["duration_seconds"], 1.);
    d.plan = false;
    let asset = d
        .call("import_library_sample", &json!({"source":source}))
        .unwrap()["asset_id"]
        .clone();
    let analyze = json!({"asset_id":asset,"filter":"character"});
    assert_eq!(
        d.call("get_roll_analysis", &json!({})).unwrap()["status"],
        "idle"
    );
    d.plan = true;
    assert!(d.call("analyze_roll_source", &analyze).is_err());
    d.plan = false;
    assert_eq!(
        d.call("analyze_roll_source", &analyze).unwrap()["status"],
        "ready"
    );
    assert_eq!(
        d.call("get_roll_analysis", &json!({})).unwrap()["asset_id"],
        asset
    );
    assert!(
        super::roll_analysis::character(&root.join("prefs"), &pack.join("snare.wav")).is_some()
    );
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
    for plan in [true, false] {
        d.plan = plan;
        let map = d
            .call("analyze_energy_map", &json!({"end_seconds":2}))
            .unwrap();
        assert!(map["bars"][0]["rms_dbfs"].is_number());
        assert_eq!(map["scope"], a["scope"]);
    }
    // Staged audio must be audible to every worker. A bad scope cannot
    // discard other reports or change their order.
    let scoped = json!({"track_ids":[track],"start_seconds":0.25,"end_seconds":1.5});
    let expected = d.call("analyze_mix", &scoped).unwrap();
    let heard = d.call("listen_to_mix", &scoped).unwrap();
    assert_eq!(heard["scope"], expected["scope"]);
    assert_eq!(heard["audio"]["mimeType"], "audio/wav");
    use base64::{Engine, engine::general_purpose::STANDARD};
    let wav = STANDARD
        .decode(heard["audio"]["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(&wav[..4], b"RIFF");
    assert_eq!(wav.len(), 44 + 55_125 * 4);
    assert!(
        wav[44..]
            .chunks_exact(2)
            .any(|frame| { i16::from_le_bytes([frame[0], frame[1]]).unsigned_abs() > 2 })
    );
    let reports = d
        .call(
            "analyze_mix",
            &json!({"requests":[
                scoped, {"track_ids":["missing"]}, {"end_seconds":2}, scoped
            ]}),
        )
        .unwrap();
    assert_eq!(
        reports["results"],
        json!([expected, {"error":"Unknown track missing"}, a, expected])
    );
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
    verify_roll_combinations(false);
}

#[cfg(all(test, unix))]
#[test]
#[ignore = "requires the installed model in FFRAMES_SEMANTIC_TEST_HOME"]
fn real_semantic_roll_combinations_use_the_scoped_editor_operation() {
    verify_roll_combinations(true);
}

#[cfg(test)]
fn verify_roll_combinations(semantic: bool) {
    use std::sync::{Arc, Mutex};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let pack = root.join("Pack");
    fs::create_dir_all(pack.join("Allowed")).unwrap();
    for (i, path) in [
        "Allowed/Digging Deep Kick 01 120bpm.wav",
        "Allowed/Digging Deep Kick 02 120bpm.wav",
        "Digging Deep Kick 03 120bpm.wav",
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
    if semantic {
        #[cfg(unix)]
        {
            let home = PathBuf::from(std::env::var_os("FFRAMES_SEMANTIC_TEST_HOME").unwrap());
            std::os::unix::fs::symlink(
                home.join("semantic-models"),
                w.prefs.join("semantic-models"),
            )
            .unwrap();
        }
        w.semantic
            .start(
                w.prefs.clone(),
                w.catalog.clone(),
                super::semantic::Action::Index {
                    library: lib.clone(),
                    files: true,
                    hits: false,
                },
            )
            .unwrap();
        let until = std::time::Instant::now();
        while w.semantic.busy() {
            assert!(until.elapsed().as_secs() < 60);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(w.semantic.status()["libraries"][&lib]["vectors"], 3);
        let mut op = |value: Value| {
            w.derived
                .start(
                    w.prefs.clone(),
                    w.catalog.clone(),
                    w.semantic.playback.clone(),
                    serde_json::from_value(value).unwrap(),
                )
                .unwrap();
            while w.derived.busy.load(std::sync::atomic::Ordering::Acquire) {
                assert!(until.elapsed().as_secs() < 90);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(
                w.derived.status()["status"],
                "idle",
                "{}",
                w.derived.status()
            );
        };
        op(json!({"op":"configure","library":lib,"config":{"files":true,"experimental":true}}));
        for i in 1..=2 {
            op(
                json!({"op":"correct","source":{"library":lib,"path":format!("Allowed/Digging Deep Kick {i:02} 120bpm.wav")},"term":"kick","accept":true}),
            );
        }
    }
    w.begin_generation();
    let song = w.song().unwrap().doc.arrangement.clone();
    let track = &song.tracks[0].id;
    let shared = Arc::new(Mutex::new(w));
    let result = shared
        .lock()
        .unwrap()
        .search_pool(None, None, "", 0, 1)
        .unwrap();
    let summary = &result["results"][0]["derived"];
    assert_eq!(summary["family"], "digging deep");
    assert_eq!(summary["folder_name"], "allowed");
    assert!(result["results"][0]["measurements"]["maximum_frame_loudness_db"].is_number());
    assert_eq!(summary["dominant_band_hz"].as_array().unwrap().len(), 2);
    assert_eq!(summary["rhythm"]["accents"][0].as_str().unwrap().len(), 16);
    assert_eq!(summary["rhythm"]["complete"], true);
    assert_eq!(
        summary["rhythm"]["band_accents"]["low"][0]
            .as_str()
            .unwrap()
            .len(),
        16
    );
    {
        let w = shared.lock().unwrap();
        let source = Source {
            library: lib.clone(),
            path: "Allowed/Digging Deep Kick 01 120bpm.wav".into(),
        };
        let cached = || {
            let db = super::derived_features::open(&w).unwrap();
            let data: String = db
                .query_row(
                    "SELECT data FROM derived_features WHERE library=? AND path=?",
                    rusqlite::params![source.library, source.path],
                    |r| r.get(0),
                )
                .unwrap();
            serde_json::from_str::<Value>(&data).unwrap()
        };
        let original = cached();
        assert_eq!(original["rhythm"], summary["rhythm"]);
        assert_eq!(
            w.analysis.names[&lib][&source.path].0.as_deref(),
            Some("digging deep")
        );
        w.set_rhythm_timing(&source, Some(120.), Some(0.125))
            .unwrap();
        assert_eq!(cached()["rhythm"]["origin_seconds"], 0.125);
        assert_ne!(cached()["rhythm"]["accents"], original["rhythm"]["accents"]);
        w.set_rhythm_timing(&source, None, None).unwrap();
        assert_eq!(cached(), original);
        let db = rusqlite::Connection::open(w.prefs.join("audio-file-analysis.sqlite")).unwrap();
        let tx = db.unchecked_transaction().unwrap();
        tx.execute(
            "DELETE FROM records WHERE library=? AND path=?",
            rusqlite::params![source.library, source.path],
        )
        .unwrap();
        assert_eq!(
            tx.query_row(
                "SELECT count(*) FROM derived_features WHERE library=? AND path=?",
                rusqlite::params![source.library, source.path],
                |r| r.get::<_, usize>(0)
            )
            .unwrap(),
            0
        );
        tx.rollback().unwrap();
    }
    for plan in [true, false] {
        let mut d = crate::agent::Draft::new(song.clone(), 32., plan);
        d.media = Some(MediaDraft::new(shared.clone(), vec![]).unwrap());
        let first = json!({"library":lib,"path":"Allowed/Digging Deep Kick 01 120bpm.wav"});
        let second = json!({"library":lib,"path":"Allowed/Digging Deep Kick 02 120bpm.wav"});
        let bad = json!({"requests":[{"source":first},{"source":{"library":lib,"path":"Digging Deep Kick 03 120bpm.wav"}}]});
        assert!(d.call("import_library_sample", &bad).is_err());
        assert_eq!(d.media.as_ref().unwrap().import_checkpoint(), (0, 0, 0));
        assert!(!d.media_edit && !d.structural_edit);
        let good = json!({"requests":[{"source":first},{"source":second},{"source":first}]});
        let imported = d.call("import_library_sample", &good);
        if plan {
            assert!(imported.is_err());
        } else {
            let mut imported = imported.unwrap();
            d.cite_result("import_library_sample", &mut imported);
            let items = &imported["results"];
            assert_eq!(items[0]["origin"], first);
            assert_eq!(items[1]["origin"], second);
            assert_eq!(items[0]["asset_id"], items[2]["asset_id"]);
            assert!(items[1]["citation"].is_string());
            assert_eq!(d.media.as_ref().unwrap().import_checkpoint(), (2, 2, 3));
        }
        let mut pages=d.call("search_library_samples",&json!({"requests":[{"query":"Kick 02","limit":1},{"track_id":"missing"},{"query":"Kick 03"},{"query":"Kick 01","track_id":track}]})).unwrap();
        d.cite_result("search_library_samples", &mut pages);
        let rows = &pages["results"];
        assert_eq!(
            rows[0]["results"][0]["path"],
            "Allowed/Digging Deep Kick 02 120bpm.wav"
        );
        assert!(rows[1]["error"].is_string());
        assert_eq!(rows[2]["total"], 0);
        assert!(rows[3]["results"][0]["citation"].is_string());
        assert_ne!(
            rows[0]["results"][0]["citation"],
            rows[3]["results"][0]["citation"]
        );
        let q = json!({"source":format!("{lib}/Allowed/Digging Deep Kick 01 120bpm.wav"),"preset":"similar_rhythm","k":1});
        assert!(
            d.call(
                "find_library_matches",
                &json!({"requests":vec![q.clone();9]})
            )
            .is_err()
        );
        let jobs=d.call("find_library_matches",&json!({"requests":[q,{"source":format!("{lib}/Digging Deep Kick 03 120bpm.wav")},q]})).unwrap();
        let jobs = &jobs["results"];
        assert!(jobs[1]["error"].is_string());
        let ids = json!({"requests":[{"id":jobs[0]["id"]},{"id":jobs[2]["id"]}]});
        let start = std::time::Instant::now();
        let mut done = loop {
            let reports = d.call("get_library_matches", &ids).unwrap();
            if reports["results"]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| !matches!(v["status"].as_str(), Some("queued" | "running")))
            {
                break reports;
            }
            assert!(start.elapsed().as_secs() < 10);
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        d.cite_result("get_library_matches", &mut done);
        for (i, report) in done["results"].as_array().unwrap().iter().enumerate() {
            assert_eq!(report["status"], "complete", "{report}");
            assert_eq!(report["id"], ids["requests"][i]["id"]);
            assert_eq!(
                report["results"][0]["origin"]["path"],
                "Allowed/Digging Deep Kick 02 120bpm.wav"
            );
            assert!(report["results"][0]["citation"].is_string());
        }
        let cancelled = d.call("cancel_library_matches", &ids).unwrap();
        assert_eq!(cancelled["results"][0]["id"], jobs[0]["id"]);
    }
    if semantic {
        let mut plan = crate::agent::Draft::new(song.clone(), 32., true);
        plan.media = Some(
            MediaDraft::new(
                shared.clone(),
                vec![Source {
                    library: lib.clone(),
                    path: "Allowed".into(),
                }],
            )
            .unwrap(),
        );
        let job=plan.call("find_library_matches",&json!({"semantic":{"enabled":true,"strength":100,"description":"bass drum"},"property_filter":"auto:BD","all_libraries":true,"use_analysis":false})).unwrap();
        let start = std::time::Instant::now();
        loop {
            let mut report = plan
                .call("get_library_matches", &json!({"id":job["id"]}))
                .unwrap();
            if !matches!(report["status"].as_str(), Some("queued" | "running")) {
                plan.cite_result("get_library_matches", &mut report);
                assert_eq!(report["status"], "complete", "{report}");
                assert_eq!(report["results"].as_array().unwrap().len(), 2);
                assert!(report["results"].as_array().unwrap().iter().all(|r| {
                    r["origin"]["path"]
                        .as_str()
                        .unwrap()
                        .starts_with("Allowed/")
                }));
                break;
            }
            assert!(start.elapsed().as_secs() < 30);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    for mask in 0..128 {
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
                &json!({"source":{"library":lib,"path":"Allowed/Digging Deep Kick 01 120bpm.wav"}}),
            )
            .unwrap()["asset_id"]
            .clone();
        if mask == 0 {
            let rows = d.call("list_project_assets", &json!({})).unwrap();
            assert_eq!(rows[0]["derived"]["family"], "digging deep");
            let media = d.media.as_mut().unwrap();
            let saved = media.settings;
            media.settings = crate::agent::settings::AgentSettings::preset(false);
            let basic = media.assets(&d.song).unwrap();
            assert_eq!(basic[0]["asset_id"], rows[0]["asset_id"]);
            for key in ["derived", "measurements", "metadata", "file_properties"] {
                assert!(basic[0].get(key).is_none());
            }
            let page = media.agent_search(None, None, "Kick 01", 0, 1).unwrap();
            assert!(page["results"][0]["path"].is_string());
            assert!(page["results"][0].get("derived").is_none());
            media.settings = saved;
            assert!(rows[0]["measurements"]["sample_peak_dbfs"].is_number());
            assert!(rows[0]["metadata"].is_object());
            for tool in ["get_project_asset_analysis", "get_project_asset_metadata"] {
                let batch = d
                    .call(
                        tool,
                        &json!({"requests":[{"asset_id":asset},{"asset_id":"missing"}]}),
                    )
                    .unwrap();
                assert_eq!(batch["results"][0]["asset_id"], asset);
                assert!(batch["results"][1]["error"].is_string());
            }
        }
        d.call(
            "rename_track",
            &json!({"track_id":track,"name":"Foundation Kick"}),
        )
        .unwrap();
        d.call("batch_edit_regions",&json!({"batch_id":"loops","edits":[{"asset_id":asset,"track_id":track,"start_quarters":0},{"asset_id":asset,"track_id":track,"start_quarters":4}]})).unwrap();
        for (i, filter) in [
            "rhythm",
            "filename",
            "tags",
            "character",
            "family",
            "folder-name",
            "track-name",
        ]
        .iter()
        .enumerate()
        {
            let enabled = mask & (1 << i) != 0;
            d.call(
                "set_track_roll_state",
                &json!({"track_ids":[track],"change":{"action":"filter","filter":filter,"enabled":enabled}}),
            )
            .unwrap();
            assert_eq!(
                d.call("get_track_roll_source", &json!({"track_id":track}))
                    .unwrap()["filters"][*filter],
                enabled
            );
        }
        if mask == 0 {
            let mut change = |action: Value| {
                d.call(
                    "set_track_roll_state",
                    &json!({"track_ids":[track],"change":action}),
                )
                .unwrap()["changed"]
                    .as_bool()
                    .unwrap()
            };
            assert!(change(
                json!({"action":"auto-tags","choice":"same-subtype"})
            ));
            assert!(change(json!({"action":"reset-filters"})));
            assert!(!change(json!({"action":"reset-filters"})));
            assert_eq!(
                d.call("get_track_roll_source", &json!({"track_id":track}))
                    .unwrap()["semantic"]["same_subtype"],
                false
            );
        }
        if semantic {
            d.call("set_semantic_roll",&json!({"track_id":track,"settings":{"enabled":mask!=0,"same_type":mask%2==0,"required_tags":"auto:kick","strength":65,"description":if mask==63{"a short bass drum"}else{""}}})).unwrap();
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
                .all(|r| r.sample == "Digging Deep Kick 02 120bpm.wav"),
            "mask {mask}"
        );
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires FFRAMES_MIX_BENCH_PROJECT pointing to a disposable song copy"]
fn benchmark_track_mix_reports() {
    let root = tempfile::tempdir().unwrap();
    let mut w = Workspace::new(root.path().join("prefs")).unwrap();
    let path = PathBuf::from(std::env::var_os("FFRAMES_MIX_BENCH_PROJECT").unwrap());
    let open = std::time::Instant::now();
    let loaded = document::Loaded::open(&path).unwrap();
    let song = loaded
        .doc
        .translate(&loaded.doc.arrangement, false)
        .unwrap();
    let duration = loaded.doc.duration_seconds;
    if std::env::var_os("FFRAMES_PROFILE_EDITS").is_some() {
        use fframes::{AudioMixOptions, AudioMixer, AudioTimelineSamples, MediaProvider, TimeBase};
        let bank = loaded.media.as_ref();
        let total = (duration * 44100.) as usize;
        let resolved = song
            .append_to(fframes::AudioMap(None))
            .resolve_with_scenes::<AudioTimelineSamples>(
                None,
                &TimeBase {
                    fps: 30,
                    sample_rate: 44100,
                },
                |k| Ok(bank.resolve_audio(k).unwrap().duration_in_seconds() as f64),
            )
            .unwrap();
        let mut mixer = AudioMixer::new(
            resolved.as_ref(),
            Some(bank),
            44100,
            0..total,
            total,
            AudioMixOptions::default(),
        );
        let mut r = song
            .tracks
            .iter()
            .flat_map(|t| &t.regions)
            .find(|r| r.mix.timing.pitch_cents.is_none())
            .unwrap()
            .clone();
        let alt = song
            .tracks
            .iter()
            .flat_map(|t| &t.regions)
            .find(|x| x.sample != r.sample)
            .unwrap()
            .sample
            .clone();
        for op in [
            "gain", "move", "trim", "swap", "effect", "pan", "fade", "track", "mute", "solo",
            "tempo", "master",
        ] {
            match op {
                "gain" => r.mix.gain_db -= 1.,
                "move" => r.start += 0.1,
                "trim" => r.duration *= 0.9,
                "swap" => r.sample = alt.clone(),
                "effect" => r
                    .mix
                    .effects
                    .push(fframes::Effect::Highpass { hz: 120., q: 0.71 }),
                "pan" => r.mix.pan = 0.4,
                "fade" => r.mix.fade_in = 0.01,
                "tempo" => r.mix.rate *= 1.05,
                _ => {}
            }
            let start = std::time::Instant::now();
            match op {
                "track" => mixer.update_mix(&[(song.tracks[0].id.clone(), -4., 0.2)], None, None),
                "master" => mixer.update_mix(&[], Some(-6.), None),
                "mute" | "solo" => {
                    let mut a = song.clone();
                    a.tracks[0].state.muted = op == "mute";
                    a.tracks[0].state.solo = op == "solo";
                    mixer.set_muted_regions(&a.muted_regions())
                }
                _ => mixer.update_regions(&[(r.id.clone(), r.clone())].into(), Some(bank)),
            }
            let update = start.elapsed();
            mixer.render(
                (r.start * 44100.) as usize,
                &mut [0.; 1024],
                &mut [0.; 1024],
            );
            eprintln!("{op} update={update:?} first_buffer={:?}", start.elapsed());
        }
        return;
    }
    w.open(loaded).unwrap();
    w.begin_generation();
    let rows: Vec<_> = song
        .tracks
        .iter()
        .map(|t| json!({"track_ids":[t.id]}))
        .collect();
    let mut draft = crate::agent::Draft::new(song, duration, true);
    draft.media =
        Some(MediaDraft::new(std::sync::Arc::new(std::sync::Mutex::new(w)), vec![]).unwrap());
    draft.media.as_mut().unwrap().settings.workers =
        crate::agent::settings::worker_override().unwrap_or_default();
    if std::env::var_os("FFRAMES_PROFILE_MIX").is_some() {
        eprintln!(
            "load={:?} workers={}",
            open.elapsed(),
            draft.media.as_ref().unwrap().settings.workers.limit()
        );
        let group: Vec<_> = draft
            .song
            .tracks
            .iter()
            .take(4)
            .map(|t| t.id.clone())
            .collect();
        let mut reference = None;
        for (label, args) in [
            ("master", json!({})),
            ("repeat", json!({})),
            ("group", json!({"track_ids":group})),
            ("edit", json!({})),
        ] {
            if label == "edit" {
                draft
                    .song
                    .tracks
                    .iter_mut()
                    .flat_map(|t| &mut t.regions)
                    .next()
                    .unwrap()
                    .mix
                    .gain_db -= 3.;
            }
            let t = std::time::Instant::now();
            let r = draft.call("analyze_mix", &args).unwrap();
            eprintln!("{label}={:?}", t.elapsed());
            if label == "master" {
                reference = Some(r)
            } else if label == "repeat" {
                assert_eq!(reference.as_ref().unwrap(), &r)
            }
            if label == "edit" {
                draft.song = draft.base.clone();
            }
        }
    }
    let args = json!({"requests":rows});
    let start = std::time::Instant::now();
    let result = draft.call("analyze_mix", &args).unwrap();
    eprintln!("{} tracks in {:?}", rows.len(), start.elapsed());
    assert_eq!(result["results"].as_array().unwrap().len(), rows.len());
    for (report, row) in result["results"].as_array().unwrap().iter().zip(&rows) {
        assert_eq!(report["scope"]["track_ids"], row["track_ids"]);
        assert_eq!(report["duration_seconds"], duration);
    }
    if let Some(file) = std::env::var_os("FFRAMES_MIX_BENCH_REPORT") {
        fs::write(file, serde_json::to_vec(&result).unwrap()).unwrap();
    }
}

#[cfg(test)]
#[test]
fn harmonic_scopes_and_search() {
    use std::sync::{Arc, Mutex};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let pack = root.join("pack");
    fs::create_dir(&pack).unwrap();
    let audio = (0..44100)
        .map(|i| {
            let t = i as f32 / 44100.;
            [60., 64., 67.]
                .iter()
                .map(|n| {
                    0.14 * (-t).exp()
                        * (std::f32::consts::TAU * t * 440. * 2f32.powf((n - 69.) / 12.)).sin()
                })
                .sum::<f32>()
        })
        .collect::<Vec<_>>();
    fs::write(
        pack.join("major.wav"),
        fframes::encode_wav(&audio, &audio, 44100, false),
    )
    .unwrap();
    let mut w = Workspace::new(root.join("prefs")).unwrap();
    w.open(document::new_project(&root.join("Song")).unwrap())
        .unwrap();
    let id = w.register_library(&pack).unwrap();
    w.begin_generation();
    let song = w.song().unwrap().doc.arrangement.clone();
    let before = w.song().unwrap().bytes.clone();
    let source = json!({"source":{"library":id,"path":"major.wav"}});
    let toggle = json!({"library_id":id,"enabled":true});
    let shared = Arc::new(Mutex::new(w));
    let draft = |plan, mentions| {
        let mut d = crate::agent::Draft::new(song.clone(), 16., plan);
        d.media = Some(MediaDraft::new(shared.clone(), mentions).unwrap());
        d
    };
    let mut blocked = draft(false, vec![]);
    assert!(blocked.call("analyze_harmony", &source).is_err());
    assert!(blocked.call("configure_harmonic_library", &toggle).is_err());
    let scopes = vec![Source {
        library: id.clone(),
        path: String::new(),
    }];
    let mut plan = draft(true, scopes.clone());
    let mut edit = draft(false, scopes);
    assert_eq!(
        plan.call("configure_harmonic_library", &toggle)
            .unwrap_err(),
        "Plan is read-only"
    );
    assert!(
        plan.call("analyze_harmony", &source)
            .unwrap_err()
            .contains("Install")
    );
    shared
        .lock()
        .unwrap()
        .harmonic_action(&json!({"op":"install"}))
        .unwrap();
    edit.call("configure_harmonic_library", &toggle).unwrap();
    for _ in 0..500 {
        if !shared.lock().unwrap().harmonic.busy() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10))
    }
    for d in [&mut plan, &mut edit] {
        let r = d.call("analyze_harmony", &source).unwrap();
        assert_eq!(r["items"][0]["label"], "C", "{r}");
        for (term, num) in [
            ("chord:C contains-note:C4", 1),
            ("chord:Cm", 0),
            ("contains-note:F4", 0),
        ] {
            let found = d
                .call("search_library_samples", &json!({"query":term}))
                .unwrap();
            assert_eq!(found["total"], num, "{found}");
        }
    }
    let find = |d: &mut crate::agent::Draft| {
        d.call("find_compatible_sounds", &json!({})).unwrap()["results"][0][7].clone()
    };
    let summary = find(&mut plan);
    assert_eq!(summary[6], "C4-G4 C");
    assert_eq!(summary, find(&mut edit));
    let asset = edit.call("import_library_sample", &source).unwrap();
    let track = edit.song.tracks[0].id.clone();
    let original = edit.base.clone();
    for (i, (field, bad)) in [
        ("asset_id", "Bass F# Ose MNRK.wav"),
        ("track_id", "mistyped-track"),
        ("asset_id", "Chord F#m Hayley 2.wav"),
    ]
    .into_iter()
    .enumerate()
    {
        let hit =
            json!({"asset_id":asset["asset_id"],"track_id":track,"start_seconds":[2. * i as f64]});
        let mut wrong = hit.clone();
        wrong[field] = json!(bad);
        let before = json!(edit.song);
        for _ in 0..2 {
            assert!(
                edit.call("place_sample_regions", &wrong)
                    .unwrap_err()
                    .contains(field)
            );
        }
        assert_eq!(json!(edit.song), before);
        assert!(edit.changes(&original).unwrap_err().contains(bad));
        if i == 0 {
            let mut other = hit.clone();
            other["start_seconds"] = json!([6.]);
            edit.call("place_sample_regions", &other).unwrap();
            assert!(edit.changes(&original).unwrap_err().contains(bad));
        }
        edit.call("place_sample_regions", &hit).unwrap();
        assert_eq!(edit.changes(&original).unwrap().len(), i + 2);
    }
    let rows = edit.call("list_regions", &json!({})).unwrap();
    assert_eq!(rows[0]["analysis"], summary);
    assert!(rows[1].get("analysis").is_none());
    assert_eq!(
        edit.call("list_regions", &json!({"offset":1})).unwrap()[0]["analysis"],
        summary
    );
    assert_eq!(
        edit.call(
            "analyze_harmony",
            &json!({"asset_id":asset["asset_id"],"notes":true,"limit":1})
        )
        .unwrap()["next_offset"],
        1
    );
    let w = shared.lock().unwrap();
    assert_eq!(w.song().unwrap().bytes, before);
}
