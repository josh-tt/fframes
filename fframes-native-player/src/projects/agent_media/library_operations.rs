use super::*;
use crate::projects::{
    inspection::detail,
    library::{PoolEdit, included},
    matching,
    roll::RollBatch,
};
use std::sync::Arc;

impl MediaDraft {
    pub fn roll_analysis_status(&self) -> Result<Value> {
        Ok(self.bound_workspace()?.roll_analysis_status())
    }
    pub fn analyze_roll_source(
        &self,
        id: &str,
        filter: crate::projects::library::RollFilter,
    ) -> Result<Value> {
        let asset = self
            .doc
            .assets
            .iter()
            .find(|a| a.id == id)
            .ok_or("Unknown project asset")?;
        let path = if let Some((tmp, _, _)) = self.staged.iter().find(|(_, a, _)| a.id == id) {
            tmp.path().to_path_buf()
        } else {
            document::checked_file(&self.root, asset)?
        };
        let task = self
            .bound_workspace()?
            .analysis_task(path, id.into(), filter)?;
        // Agent calls already run on a worker. Keep temporary draft imports alive.
        task.run()
    }

    pub(super) fn rules(
        &self,
        track: Option<&str>,
        mentions: bool,
    ) -> (&str, &[Source], &[Source], bool) {
        if mentions && let Some(s) = self.scopes() {
            return ("request", s, &[], true);
        }
        let (mode, inc, approved) = self.catalog.pool_rules(&self.doc.pools, track);
        let a = track
            .and_then(|t| self.doc.pools.tracks.get(t))
            .unwrap_or(&self.doc.pools.song);
        (mode, inc, &a.exclusions, approved)
    }
    pub(super) fn pool_view(&self, w: &Workspace, t: Option<&str>, mentions: bool) -> Value {
        let (mode, inc, exc, approved) = self.rules(t, mentions);
        w.catalog.describe_pool(mode, t, inc, exc, approved)
    }
    pub(super) fn check_scope(&self, t: Option<&str>, s: &Source) -> Result<()> {
        let (_, inc, exc, ok) = self.rules(t, true);
        if !ok
            || !crate::projects::library::safe(&s.path)
            || !included(inc, exc, &s.library, &s.path)
        {
            return Err("Sample outside the effective pool".into());
        }
        Ok(())
    }
    fn unlocked(song: &SampleArrangement, t: Option<&str>) -> Result<()> {
        if let Some(id) = t
            && song
                .tracks
                .iter()
                .find(|t| t.id == id)
                .ok_or("Unknown track")?
                .state
                .locked
        {
            return Err("Track is locked".into());
        }
        Ok(())
    }
    pub fn set_track_roll_state(
        &mut self,
        song: &SampleArrangement,
        tracks: &[String],
        change: &crate::projects::library::RollChange,
    ) -> Result<bool> {
        if let crate::projects::library::RollChange::Folder { folder, .. } = change
            && !self.bound_workspace()?.tree().contains(folder)
        {
            return Err("Unknown registered folder".into());
        }
        let mut cat = self.catalog.clone();
        let mut pools = self.doc.pools.clone();
        let changed = Workspace::prepare_track_roll_state(song, &mut cat, &mut pools, tracks, change)?;
        if changed {
            self.catalog = cat;
            self.doc.pools = pools;
        }
        Ok(changed)
    }
    pub fn replace_pool(
        &mut self,
        song: &SampleArrangement,
        t: Option<&str>,
        folders: Option<Vec<Source>>,
    ) -> Result<bool> {
        Self::unlocked(song, t)?;
        if t.is_none() && folders.is_none() {
            return Err("Only a track can inherit".into());
        }
        Workspace::prepare_pool(
            Arc::make_mut(&mut self.catalog),
            &mut self.doc.pools,
            t,
            PoolEdit::Replace(folders),
        )
    }
    pub fn include_folder(
        &mut self,
        song: &SampleArrangement,
        t: Option<&str>,
        folder: Source,
        on: bool,
    ) -> Result<bool> {
        Self::unlocked(song, t)?;
        if !self.bound_workspace()?.tree().contains(&folder) {
            return Err("Unknown library folder".into());
        }
        Workspace::prepare_pool(
            Arc::make_mut(&mut self.catalog),
            &mut self.doc.pools,
            t,
            PoolEdit::Folder(folder, on),
        )
    }
    pub fn set_semantic_roll(
        &mut self,
        song: &SampleArrangement,
        track: &str,
        settings: crate::projects::semantic::Settings,
    ) -> Result<bool> {
        Self::unlocked(song, Some(track))?;
        settings.validate()?;
        let changed = self.doc.pools.semantic_roll.get(track) != Some(&settings);
        if changed {
            self.doc.pools.semantic_roll.insert(track.into(), settings);
        }
        Ok(changed)
    }
    pub fn configure_tags(
        &self,
        id: &str,
        files: bool,
        hits: bool,
        experimental: bool,
        acoustic: bool,
    ) -> Result<Value> {
        let id = self.whole_library_ref(id)?;
        let mut w = self.bound_workspace()?;
        let (p, c, play) = (
            w.prefs.clone(),
            w.catalog.clone(),
            w.semantic.playback.clone(),
        );
        let models = serde_json::from_value(w.derived.status()["libraries"][id]["models"].clone())
            .unwrap_or_default();
        let config = crate::projects::derived_tags::Config {
            files,
            hits,
            experimental,
            acoustic,
            models,
        };
        w.derived.start(
            p,
            c,
            play,
            crate::projects::derived_tags::Action::Configure {
                library: id.into(),
                config,
            },
        )?;
        Ok(json!({"library":id,"status":"queued"}))
    }
    pub fn configure_harmony(&self, id: &str, on: bool) -> Result<Value> {
        let id = self.whole_library_ref(id)?;
        let mut w = self.bound_workspace()?;
        let s = w.harmonic_action(&json!({"op":if on{"enable"}else{"disable"},"library":id}))?;
        Ok(json!({"library":id,"enabled":on,"running":s["running"]}))
    }
    pub fn control_library_indexing(
        &self,
        id: &str,
        group: super::super::index_control::Group,
        op: super::super::index_control::Operation,
    ) -> Result<Value> {
        let id = self.whole_library_ref(id)?;
        let mut w = self.bound_workspace()?;
        w.scoped_indexing(Some(id), group, op)?;
        let h = w.catalog.holds.read().unwrap();
        Ok(json!({"global_paused":h.global,"local_holds":h.libraries.get(id),"library":id}))
    }
    pub fn retry_library_analysis(&self, id: &str, group: &str) -> Result<Value> {
        let id = self.whole_library_ref(id)?;
        self.bound_workspace()?.retry_library_failed(id, group)
    }
    fn whole_library_ref<'a>(&'a self, input: &str) -> Result<&'a str> {
        let (_, inc, exc, approved) = self.rules(None, true);
        let id = self.library_ref(input, inc)?;
        if !approved || !included(inc, exc, id, "") || exc.iter().any(|s| s.library == id) {
            return Err("This operation needs the entire library in the approved pool. Folder-scoped sample searches remain available.".into());
        }
        Ok(id)
    }
    pub fn semantic_library(
        &self,
        library: Option<&str>,
        configure: Option<(bool, bool)>,
    ) -> Result<Value> {
        let mut w = self.bound_workspace()?;
        let library = library.map(|key| self.whole_library_ref(key)).transpose()?;
        let mut state = w.semantic.status();
        if let Some(id) = library {
            if let Some((files, hits)) = configure {
                let c = w.catalog.clone();
                let prefs = w.prefs.clone();
                w.semantic.start(
                    prefs,
                    c,
                    crate::projects::semantic::Action::Index {
                        library: id.into(),
                        files,
                        hits,
                    },
                )?;
                return Ok(json!({"status":"queued","library":id,"files":files,"hits":hits}));
            }
            state["library_status"] = state["libraries"][id].clone();
            let mut tags = w.derived.status()["libraries"][id].clone();
            if let Some(t) = tags.as_object_mut() {
                t.remove("models");
            }
            state["tags"] = tags;
        }
        Ok(
            json!({"library_id":library,"harmonic":{"installed":w.harmonic.installed,"library":library.map(|l|w.harmonic.status()["libraries"][l].clone())},"global_paused":w.catalog.holds.read().unwrap().global,"local_holds":library.and_then(|id|w.catalog.holds.read().unwrap().libraries.get(id).cloned()),"visible_stages":library.and_then(|id|w.browser.as_ref().and_then(|b|b.entries.iter().find(|r|r.source.library==id && r.source.path.is_empty()).map(|r|w.stage_report(b,r)))),"status":state["status"],"installed":state["installed"],"revision":state["revision"],"library_status":state["library_status"],"tags":state["tags"]}),
        )
    }
    pub fn roll(
        &mut self,
        song: &mut SampleArrangement,
        tracks: &[String],
        entire: bool,
        ids: &[String],
        skip: bool,
    ) -> Result<Value> {
        let t = tracks.first().ok_or("Missing track")?;
        let mut doc = self.doc.clone();
        doc.arrangement = doc.translate(song, true)?;
        let (prefs, names, cache, media) = {
            let w = self.bound_workspace()?;
            (
                w.prefs.clone(),
                w.analysis.names.clone(),
                w.roll_cache.clone(),
                w.song()?.media.clone(),
            )
        };
        let batch = RollBatch {
            cache,
            session: self.session.clone(),
            original: vec![],
            doc,
            root: self.root.clone(),
            catalog: self.catalog.clone(),
            names,
            media,
            prefs,
            missing: Default::default(),
            pending: self
                .staged
                .iter()
                .map(|(tmp, a, _)| (a.id.clone(), tmp.path().into()))
                .collect(),
        };
        let out = if tracks.len() > 1 || skip {
            batch.prepare_tracks(tracks, skip)?
        } else {
            batch.input(t, entire, ids)?.prepare()?
        };
        if out.result["changes"].as_array().is_some_and(Vec::is_empty) {
            return Ok(out.result);
        }
        *song = out.doc.translate(&out.doc.arrangement, false)?;
        for (tmp, _, name, data) in out.staged {
            let a = out
                .doc
                .assets
                .iter()
                .find(|a| a.name == name)
                .ok_or("Missing staged Roll asset")?;
            self.staged.push((tmp, a.clone(), data));
        }
        self.doc = out.doc;
        self.rolled_sources.extend(out.chosen);
        Ok(out.result)
    }
    pub fn start_matches(
        &mut self,
        song: &SampleArrangement,
        mut q: matching::Query,
    ) -> Result<Value> {
        let track = q.track.clone();
        if q.scope.is_some() || q.song_pool && track.is_some() {
            return Err("Use the song, a track, or a library mention".into());
        }
        if let Some(id) = &track
            && !song.tracks.iter().any(|t| &t.id == id)
        {
            return Err("Unknown track".into());
        }
        let (source, offset) = match (&q.source, &q.region) {
            (Some(spec), None) if !q.source_hit => {
                let s = Source::parse(spec)?;
                if !q.all_libraries || self.scopes().is_some() {
                    self.check_scope(track.as_deref(), &s)?;
                }
                (s, None)
            }
            (None, Some(id)) if q.slice.is_none() => {
                let (t, r) = song
                    .tracks
                    .iter()
                    .find_map(|t| t.regions.iter().find(|r| &r.id == id).map(|r| (t, r)))
                    .ok_or("Unknown region")?;
                if !q.all_libraries && !q.song_pool && q.track.is_none() {
                    q.track = Some(t.id.clone());
                }
                let s = self
                    .doc
                    .assets
                    .iter()
                    .find(|a| a.name == r.sample)
                    .and_then(|a| a.origin.clone())
                    .ok_or("Region has no indexed library origin")?;
                (s, q.source_hit.then_some(r.mix.offset as f64))
            }
            (None, None) if q.text_only() => (Source::default(), None),
            _ => return Err("Choose one library source or region".into()),
        };
        let all = matching::roots(&self.catalog);
        let (_, inc, exc, ok) = if q.all_libraries && self.scopes().is_none() {
            ("all", all.as_slice(), &[][..], true)
        } else {
            self.rules(q.track.as_deref(), true)
        };
        if !ok {
            return Err("Pool needs local approval".into());
        }
        let (inc, exc) = (inc.to_vec(), exc.to_vec());
        let (cat, prefs) = {
            let w = self.bound_workspace()?;
            if !q.text_only() {
                w.catalog.indexed_path(&source)?;
            }
            (w.catalog.clone(), w.prefs.clone())
        };
        self.bound_workspace()?
            .agent_matches
            .scoped(q, source, offset, inc, exc, cat, prefs)
    }
    pub fn match_command(&self, cmd: crate::session::SessionCommand) -> Result<Value> {
        let prefs = {
            let w = self.bound_workspace()?;
            match &cmd {
                crate::session::SessionCommand::AuditionLibraryMatch { id, mode, result }
                    if mode != "stop" =>
                {
                    let v = w.agent_matches.status(id)?;
                    for val in [
                        (!v["reference"].is_null() && mode != "candidate")
                            .then_some(&v["reference"]),
                        result
                            .and_then(|i| v["results"].get(i))
                            .map(|r| &r["interval"]),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        let s: Source = serde_json::from_value(val["source"].clone())
                            .map_err(|_| "Search result unavailable")?;
                        if let Some(scopes) = self.scopes()
                            && !included(scopes, &[], &s.library, &s.path)
                        {
                            return Err("Outside mentioned folders".into());
                        }
                    }
                }
                crate::session::SessionCommand::SetLibraryRhythmTiming { source, .. } => {
                    let s = Source::parse(source)?;
                    if let Some(scopes) = self.scopes()
                        && !included(scopes, &[], &s.library, &s.path)
                    {
                        return Err("Outside mentioned folders".into());
                    }
                }
                crate::session::SessionCommand::AuditionLibraryMatch { .. } => {}
                _ => return Err("Unsupported match command".into()),
            }
            w.prefs.clone()
        };
        crate::session::request_bound(
            &prefs,
            Some(std::process::id()),
            Some(self.session.clone()),
            cmd,
        )
        .map_err(|e| e.to_string())
    }
    pub fn match_result(&self, id: &str, cancel: bool) -> Result<Value> {
        let _w = self.bound_workspace()?;
        if cancel {
            _w.agent_matches.cancel(id)?;
        }
        _w.agent_matches.status(id)
    }
    pub fn inspect(
        &mut self,
        source: Source,
        t: Option<&str>,
        req: detail::Request,
    ) -> Result<Value> {
        self.check_scope(t, &source)?;
        if req.page > 1000000
            || req.component > 128
            || req.start.is_some_and(|v| v < 0.)
            || req.end.zip(req.start).is_some_and(|(e, s)| e <= s)
        {
            return Err("Invalid detail bounds".into());
        }
        let (p, prefs, stamp) = {
            let w = self.bound_workspace()?;
            let l = w.catalog.get(&source.library)?;
            (
                w.catalog.indexed_path(&source)?,
                w.prefs.clone(),
                l.file_stamps
                    .as_ref()
                    .and_then(|m| m.get(&source.path))
                    .copied()
                    .ok_or("Missing index stamp")?,
            )
        };
        let key = json!([source, stamp, req]);
        if self.detail_key.as_ref() != Some(&key) {
            self.detail.submit(source, p, prefs, stamp, req)?;
            self.detail_key = Some(key);
        }
        self.detail.poll();
        let mut state = self.detail.state.clone();
        if let Some(bounds) = state["bounds"].as_array_mut() {
            let total = bounds.len();
            bounds.truncate(256);
            state["total_slices"] = json!(total);
        }
        Ok(state)
    }
}
