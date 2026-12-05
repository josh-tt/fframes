use super::*;
use crate::projects::{
    inspection::detail,
    library::{TrackRollSource, included},
    matching,
    roll::RollInput,
};
use std::sync::Arc;

impl MediaDraft {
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
        json!({"mode":mode,"track_id":t,"approved":approved,"exclusions":exc,"scopes":inc.iter().map(|s|{let l=w.catalog.get(&s.library).ok();json!({"library":s.library,"path":s.path,"name":l.map(|l|&l.name),"online":l.is_some_and(|l|l.root.join(&s.path).is_dir())})}).collect::<Vec<_>>()})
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
            folders,
            vec![],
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
        if !self.rules(t, false).3 {
            return Err("Approve the pool before editing its folders".into());
        }
        let a = t
            .and_then(|id| self.doc.pools.tracks.get(id))
            .unwrap_or(&self.doc.pools.song);
        let Some((inc, exc)) = a.with_folder(folder, on) else {
            return Ok(false);
        };
        Workspace::prepare_pool(
            Arc::make_mut(&mut self.catalog),
            &mut self.doc.pools,
            t,
            Some(inc),
            exc,
        )
    }
    pub fn set_roll_source(
        &mut self,
        song: &SampleArrangement,
        t: &str,
        source: TrackRollSource,
    ) -> Result<bool> {
        Self::unlocked(song, Some(t))?;
        if self
            .doc
            .pools
            .track_roll_sources
            .get(t)
            .copied()
            .unwrap_or_default()
            == source
        {
            return Ok(false);
        }
        if source == TrackRollSource::AssignedPool {
            self.doc.pools.track_roll_sources.remove(t);
        } else {
            self.doc.pools.track_roll_sources.insert(t.into(), source);
        }
        Ok(true)
    }
    pub fn roll(
        &mut self,
        song: &mut SampleArrangement,
        t: &str,
        entire: bool,
        ids: &[String],
    ) -> Result<Value> {
        let mut doc = self.doc.clone();
        doc.arrangement = doc.translate(song, true)?;
        let input = RollInput::from_document(
            self.session.clone(),
            vec![],
            doc,
            self.root.clone(),
            t,
            entire,
            ids,
            self.catalog.clone(),
            self.bound_workspace()?.song()?.media.clone(),
            self.staged
                .iter()
                .map(|(tmp, a, _)| (a.id.clone(), tmp.path().into()))
                .collect(),
        )?;
        let out = input.prepare()?;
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
                self.check_scope(track.as_deref(), &s)?;
                (s, None)
            }
            (None, Some(id)) if q.slice.is_none() => {
                let (t, r) = song
                    .tracks
                    .iter()
                    .find_map(|t| t.regions.iter().find(|r| &r.id == id).map(|r| (t, r)))
                    .ok_or("Unknown region")?;
                if !q.song_pool && q.track.is_none() {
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
            _ => return Err("Choose one library source or region".into()),
        };
        let (_, inc, exc, ok) = self.rules(q.track.as_deref(), true);
        if !ok {
            return Err("Pool needs local approval".into());
        }
        let (inc, exc) = (inc.to_vec(), exc.to_vec());
        let (cat, prefs) = {
            let w = self.bound_workspace()?;
            w.catalog.indexed_path(&source)?;
            (w.catalog.clone(), w.prefs.clone())
        };
        self.matches.scoped(q, source, offset, inc, exc, cat, prefs)
    }
    pub fn match_result(&self, id: &str, cancel: bool) -> Result<Value> {
        let _w = self.bound_workspace()?;
        if cancel {
            self.matches.cancel(id)?;
        }
        self.matches.status(id)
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
