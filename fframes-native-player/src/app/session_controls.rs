use super::*;

impl App<'_, '_> {
    pub(super) fn session_command(
        &mut self,
        command: crate::session::SessionCommand,
    ) -> crate::session::Reply {
        use crate::session::SessionCommand::*;
        use serde_json::json;
        let studio = &self.config.studio;
        let active = studio.active_arrangement_track().map(|t| t.id.as_str());
        match command {
            GetSessionState => {
                let frame = self.playhead();
                let fps = self.config.fps as f64;
                let seconds = self.transport_seconds();
                let musical = |seconds| studio.arrangement.music.map(|grid| grid.position(seconds));
                return Ok(
                    json!({"preview_pid":std::process::id(),"active_track_id":active,"selected_region_ids":studio.selection,
                    "music":studio.arrangement.music,"ruler":if studio.beat_ruler {"bars_beats"} else {"time"},"snap":studio.snap.label(),
                    "playhead_musical":musical(seconds),
                    "cycle":studio.cycle_range.as_ref().map(|r|json!({"start_frame":(r.start*fps).floor() as u64,"end_frame":(r.end*fps).ceil() as u64,
                    "start_musical":musical(r.start),"end_musical":musical(r.end),
                        "start_seconds":r.start,"end_seconds":r.end,"enabled":self.cycle_enabled})),
                    "viewport":studio.state.viewport,"packed_lane":studio.selected_lane_summary(),"can_undo":studio.history.available(Direction::Undo),"can_redo":studio.history.available(Direction::Redo),
                    "view":studio.view_mode().label(),"selected_row":studio.selected_row().map(|n|n+1),"follow":studio.state.follow_playhead,
                    "expand":studio.state.selected_track_height_expanded,"normalize_display":studio.state.track_waveform_display_normalized,"inspector":studio.state.inspector_open,
                    "fullscreen":self.is_fullscreen(),"focus_view":!self.studio_open,"controls_enabled":self.controls_enabled,
                    "layout":{"header_width":studio.state.track_header_width,"inspector_width":studio.state.inspector_width,"picture_fraction":studio.state.preview_height_fraction},
                    "sections":studio.index.scenes.iter().map(|s|json!({"name":s.name,"start_seconds":s.frames.start as f64/fps,"end_seconds":s.frames.end as f64/fps})).collect::<Vec<_>>(),
                    "playing":self.clock.is_playing(),"playhead_frame":frame,"playhead_seconds":seconds,
                    "tracks":studio.arrangement.tracks.iter().map(|t|json!({"id":t.id,"name":t.name,"state":t.state})).collect::<Vec<_>>() }),
                );
            }
            SetGrid {
                bpm,
                numerator,
                denominator,
            } => {
                if !studio.editable_arrangement {
                    return Err("Project has no editable arrangement".into());
                }
                let grid = fframes::MusicalGrid {
                    bpm,
                    numerator,
                    denominator,
                };
                grid.validate()?;
                if studio.arrangement.music != Some(grid) {
                    let mut project = studio.arrangement.clone();
                    project.music = Some(grid);
                    if !self.commit_arrangement(project, Vec::new()) {
                        return Err(self.region_save_error.clone().unwrap_or_default());
                    }
                }
            }
            SetRuler { ruler } => {
                let beats = match ruler.as_str() {
                    "time" => false,
                    "bars_beats" => true,
                    _ => return Err("Expected time or bars_beats".into()),
                };
                if beats && studio.arrangement.music.is_none() {
                    return Err("Set the musical grid first".into());
                }
                self.config.studio.beat_ruler = beats;
            }
            SetSnap { division } => {
                let snap = fframes::SnapDivision::ALL
                    .into_iter()
                    .find(|d| d.label().eq_ignore_ascii_case(&division))
                    .ok_or("Unknown snap division")?;
                if snap != fframes::SnapDivision::Off && studio.arrangement.music.is_none() {
                    return Err("Set the musical grid first".into());
                }
                self.config.studio.snap = snap;
            }
            SetCycleRange { start, end } => self.set_session_range(start, end)?,
            SetCycleBars { first, last } => {
                let grid = studio
                    .arrangement
                    .music
                    .ok_or("Set the musical grid first")?;
                if first == 0 || last < first {
                    return Err("Use one-based inclusive bars".into());
                }
                self.set_session_range(
                    f64::from(first - 1) * grid.bar(),
                    f64::from(last) * grid.bar(),
                )?;
            }
            SetCycleSection { name } => {
                let s = studio
                    .index
                    .scenes
                    .iter()
                    .find(|s| s.name == name || s.full_name == name)
                    .ok_or("Unknown section")?;
                let fps = self.config.fps as f64;
                let start = s.frames.start;
                let end = s.frames.end.min(self.config.duration_in_frames);
                if start >= end {
                    return Err("Section is outside the timeline".into());
                }
                self.mark_cycle(Some(start as f64 / fps..end as f64 / fps), start);
            }
            SetCycleToSelection => {
                let range = studio
                    .selected_region_cycle()
                    .ok_or("Select regions first")?;
                self.mark_cycle(Some(range), self.playhead());
            }
            MarkIn | MarkOut => self.mark_cycle_edge(matches!(command, MarkIn))?,
            ClearCycle => self.mark_cycle(None, self.playhead()),
            SetCycleEnabled { enabled } => {
                if enabled != self.cycle_enabled {
                    self.toggle_cycle();
                }
            }
            SetPlaying { playing } => {
                if playing != self.clock.is_playing() {
                    self.toggle_play();
                }
            }
            Seek { seconds } => {
                if !seconds.is_finite() || !(0.0..=studio.duration_seconds()).contains(&seconds) {
                    return Err("Seek is outside the timeline".into());
                }
                self.seek_to_frame((seconds * self.config.fps as f64).floor() as i64);
            }
            SelectRegions { ids } => {
                let ids: std::collections::BTreeSet<_> = ids.into_iter().collect();
                let found = studio
                    .arrangement
                    .tracks
                    .iter()
                    .flat_map(|t| &t.regions)
                    .filter(|r| ids.contains(&r.id))
                    .count();
                if found != ids.len() {
                    return Err("Unknown region ID".into());
                }
                self.config.studio.set_region_selection(ids);
                (self.config.on_selection)(
                    &self.config.studio.arrangement,
                    &self.config.studio.selection,
                );
            }
            MoveRegions {
                anchor,
                seconds,
                track_shift,
                snap,
            } => {
                if !seconds.is_finite() || !studio.selection.contains(&anchor) {
                    return Err("Supply a selected anchor and a finite time".into());
                }
                if studio
                    .arrangement
                    .selection_locked(&studio.selection, track_shift)
                {
                    return Err("The move includes a locked track".into());
                }
                let r = studio
                    .arrangement
                    .tracks
                    .iter()
                    .flat_map(|t| &t.regions)
                    .find(|r| r.id == anchor)
                    .ok_or("Unknown anchor")?;
                let target = if snap && seconds != r.start {
                    studio.snap_time(seconds)
                } else {
                    seconds
                };
                let delta = target - r.start;
                self.region_save_error = None;
                self.move_selected_regions(delta, track_shift);
                if let Some(error) = &self.region_save_error {
                    return Err(error.clone());
                }
            }
            ListRegions { track_id } => {
                if let Some(id) = &track_id
                    && !studio.arrangement.tracks.iter().any(|t| &t.id == id)
                {
                    return Err("Unknown track".into());
                }
                let regions=studio.arrangement.tracks.iter().filter(|t|track_id.as_ref().is_none_or(|id| *id==t.id)).flat_map(|t|t.regions.iter().map(move |r|json!({"id":r.id,"track_id":t.id,"start":r.start,"duration":r.duration,"sample":r.sample}))).collect::<Vec<_>>();
                return Ok(json!({"regions":regions}));
            }
            GetRegionProperties => {
                return Ok(
                    json!({"selected_region_ids":studio.selection,"regions":studio.arrangement.tracks.iter().flat_map(|t|&t.regions).filter(|r|studio.selection.contains(&r.id)).collect::<Vec<_>>(),
                    "rows":studio.property_rows().iter().enumerate().map(|(i,r)|json!({"index":i,"label":r.label,"value":r.value,"actionable":r.property.is_some()})).collect::<Vec<_>>()}),
                );
            }
            SetRegionProperty {
                index,
                label,
                value,
            } => {
                use crate::region_inspector::Property;
                if studio.selection.is_empty() {
                    return Err("Select regions first".into());
                }
                let row = studio
                    .property_rows()
                    .get(index)
                    .filter(|r| r.label == label)
                    .ok_or("Inspector row changed; read properties again")?;
                match row.property {
                    Some(Property::ChooseSource) => self
                        .config
                        .studio
                        .set_choosing_source(!studio.choosing_source),
                    Some(Property::UseSource) => {
                        if !self.apply_property(index, &label) {
                            return Err(self
                                .region_save_error
                                .clone()
                                .unwrap_or_else(|| "Sample change failed".into()));
                        }
                    }
                    Some(_) => {
                        if !self.apply_property(index, &value) {
                            return Err(self
                                .region_save_error
                                .clone()
                                .unwrap_or_else(|| "Property change failed".into()));
                        }
                    }
                    None => return Err("Inspector row is a heading".into()),
                }
            }
            SetRegionGain { db } => {
                if !db.is_finite()
                    || studio.selection.is_empty()
                    || studio.arrangement.selection_locked(&studio.selection, 0)
                {
                    return Err("Select unlocked regions and supply a finite gain".into());
                }
                self.region_save_error = None;
                self.edit_region_gain(db, true);
                if let Some(error) = &self.region_save_error {
                    return Err(error.clone());
                }
            }
            Undo | Redo => {
                let direction = if matches!(command, Undo) {
                    Direction::Undo
                } else {
                    Direction::Redo
                };
                if !studio.history.available(direction) {
                    return Err("No history entry available".into());
                }
                self.apply_history(direction);
                if let Some(error) = &self.region_save_error {
                    return Err(error.clone());
                }
            }
            SetView { view } => {
                use crate::studio::TimelineViewMode::*;
                let mode = [Regions, Tracks, Stems, PackedLanes]
                    .into_iter()
                    .find(|m| m.label() == view)
                    .ok_or("Unknown timeline view")?;
                self.config.studio.select_lane_view(mode);
                if self.config.studio.view_mode() != mode {
                    return Err("View unavailable in this project".into());
                }
                self.refresh_lane_view();
            }
            SelectRow { row } => {
                if row == 0 || row > studio.audio_rows() {
                    return Err("Row is outside the current view".into());
                }
                self.select_track(row - 1);
            }
            SetFollow { enabled } => self.config.studio.state.follow_playhead = enabled,
            SetExpand { enabled } => {
                let row = studio.selected_row().ok_or("Select a row first")?;
                self.config.studio.state.selected_track_height_expanded = enabled;
                self.select_track(row);
            }
            SetNormalizeDisplay { enabled } => {
                self.config.studio.state.track_waveform_display_normalized = enabled
            }
            SetInspector { enabled } => {
                self.config.studio.state.inspector_open = enabled;
                self.refresh_lane_view();
            }
            SetLayout {
                header_width,
                inspector_width,
                picture_fraction,
            } => {
                let width = self
                    .studio_layout()
                    .ok_or("Arrange view is closed")?
                    .stage
                    .width();
                if width < 220.
                    || header_width.is_some_and(|n| !n.is_finite() || n < 48.)
                    || inspector_width.is_some_and(|n| !n.is_finite() || n < 156.)
                    || picture_fraction.is_some_and(|n| !(0.0..=1.).contains(&n))
                {
                    return Err("Invalid panel dimensions".into());
                }
                let state = &mut self.config.studio.state;
                if let Some(n) = header_width {
                    state.track_header_width = n.min(width - 160.);
                }
                if let Some(n) = inspector_width {
                    state.inspector_width = n.min((width - 220.).max(156.));
                }
                if picture_fraction.is_some() {
                    state.preview_height_fraction = picture_fraction;
                }
                self.refresh_lane_view();
            }
            SetFullscreen { enabled } => {
                if self.is_fullscreen() != enabled {
                    self.toggle_fullscreen();
                }
            }
            SetFocusView { enabled } => {
                if self.studio_open == enabled {
                    self.toggle_studio();
                }
            }
            SetControlsVisible { enabled } => {
                self.controls_enabled = enabled;
            }
            Zoom { action } => {
                use crate::studio::ViewportAction::*;
                let action = match action.as_str() {
                    "in" => In,
                    "out" => Out,
                    "taller" => Taller,
                    "shorter" => Shorter,
                    "earlier" => PanEarlier,
                    "later" => PanLater,
                    "reset" => Reset,
                    _ => return Err("Unknown zoom action".into()),
                };
                self.apply_zoom(action);
            }
            SetTrackState { track_id, patch } => {
                let id = track_id
                    .or_else(|| active.map(str::to_owned))
                    .ok_or("No active arrangement track")?;
                let changed = self.set_track_state(&id, patch)?;
                let track = self
                    .config
                    .studio
                    .arrangement
                    .tracks
                    .iter()
                    .find(|t| t.id == id)
                    .expect("validated track ID");
                return Ok(json!({"track_id":id,"state":track.state,"changed":changed}));
            }
        }
        self.config.studio.timeline_revision += 1;
        self.needs_redraw = true;
        self.follow_motion();
        self.session_command(GetSessionState)
    }

    fn set_session_range(&mut self, start: f64, end: f64) -> Result<(), String> {
        if !start.is_finite()
            || !end.is_finite()
            || start < 0.
            || start >= end
            || end > self.config.studio.duration_seconds()
        {
            return Err("Cycle must be a nonempty range inside the timeline".into());
        }
        self.mark_cycle(Some(start..end), self.playhead());
        Ok(())
    }
}
