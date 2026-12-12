use super::*;

impl App<'_, '_> {
    pub(super) fn session_command(
        &mut self,
        command: crate::session::SessionCommand,
    ) -> crate::session::Reply {
        use crate::session::SessionCommand::*;
        use serde_json::json;
        match &command {
            GetAgentSettings => return Ok(crate::agent::settings::state()),
            SetAgentSettings { key, value } => {
                let result = crate::agent::settings::set(key, value);
                #[cfg(any(target_os = "macos", windows))]
                if let Some(menu) = &mut self.native_menu {
                    menu.sync_agent();
                }
                return result;
            }
            _ => (),
        }
        if matches!(
            command,
            GetAgentChat
                | SearchRegionsBySampleName { .. }
                | GetAgentActivity { .. }
                | ListAgentTurnRegions { .. }
                | AgentMediaCitation { .. }
                | SearchAgentLibraryFolders { .. }
                | SetAgentComposer { .. }
                | SendAgentMessage { .. }
                | EditQueuedAgentMessage { .. }
                | RemoveQueuedAgentMessage { .. }
                | ImplementAgentPlan { .. }
                | UndoAgentTurn { .. }
                | StopAgentTurn
                | ResumeAgentQueue
        ) {
            return self.agent_command(command);
        }
        self.advance_section_launch();
        if matches!(command, GetSessionState) {
            self.config.studio.update_sample_stage(self.config.media);
        }
        let studio = &self.config.studio;
        let active = studio.active_arrangement_track().map(|t| t.id.as_str());
        let interaction = || {
            #[cfg(target_os = "macos")]
            if let Some(e) = &self.tag_editor {
                return json!({"kind":"metadata","field":"roll-tags","id":e.track,"text":e.field.stringValue().to_string()});
            }
            if let Some(d) = &studio.header_sweep {
                return json!({"kind":"track_sweep","button":format!("{:?}",d.button),"enabled":d.enabled,"track_ids":d.ids});
            }
            if let Some(d) = &studio.mixer_drag {
                return json!({"kind":"mixer_drag","field":d.kind,"track_id":d.id,"value":d.value});
            }
            if let Some(drag) = &studio.cycle_drag {
                return json!({"kind":"cycle_drag","mode":format!("{:?}",drag.mode),"active":drag.active,"anchor_seconds":drag.anchor_seconds,"pending":drag.pending.as_ref().map(|r|json!({"start_seconds":r.start,"end_seconds":r.end})),"effective_snap":self.effective_snap().label()});
            }
            if let Some(value) = &studio.metadata_input {
                return json!({"kind":"metadata","field":value.0,"id":value.1,"text":value.2});
            }
            if let Some(edit) = &studio.grid_edit {
                return match edit {
                    GridEdit::Text { field, text, .. } => {
                        json!({"kind":"grid","field":field,"text":text})
                    }
                    GridEdit::Drag { field, pending, .. } => {
                        json!({"kind":"grid_drag","field":field,"pending":pending})
                    }
                };
            }
            if let Some((row, value)) = &studio.property_input {
                return json!({"kind":"region_property","row":row,"text":value});
            }
            if let Some(value) = &studio.gain_input {
                return json!({"kind":"gain","text":value});
            }
            if let Some(m) = &studio.marquee {
                return json!({"kind":"marquee","origin":[m.origin.x,m.origin.y],"end":[m.end.x,m.end.y],"additive":m.additive});
            }
            if let Some(Control::Region(row, col)) = self.drag {
                if let Some(left) = studio.trim_left {
                    return json!({"kind":"trim","left":left,"delta_seconds":studio.drag_seconds,"selected_region_ids":studio.selection});
                }
                return studio.drag_destination(row, col);
            }
            if let Some(control) = self.drag {
                return json!({"kind":format!("{control:?}"),"delta_seconds":studio.drag_seconds,"track_shift":studio.drag_tracks,"selected_region_ids":studio.selection});
            }
            serde_json::Value::Null
        };
        match command {
            ListProjectMedia => {
                return Ok(
                    json!({"query":studio.project_media.query,"matching_keys":studio.project_media.visible(&studio.arrangement).iter().map(|e| &e.key).collect::<Vec<_>>(),"samples":studio.project_media.entries(&studio.arrangement),"open":studio.state.media_open,"layout":if studio.media_grid {"grid"}else{"list"},"scroll":studio.media_scroll,"sample_key":studio.media_detail,"keyboard_focus":self.media_focused && self.studio_open && studio.state.media_open,"highlighted_key":studio.media_highlight,"expanded_track_ids":studio.media_expanded,"auto_preview":studio.media_auto_preview,"auditioning":studio.media_playing,"auditioning_region_id":studio.media_playing_region,"locate_region":studio.media_locate_region,"selection_anchor_region_id":studio.media_selection_anchor,"selected_region_ids":studio.selection,"visible_rows":self.studio_layout().filter(|_|self.studio_open && studio.state.media_open).map(|ui|ui.visible_media_rows(studio)).unwrap_or_default()}),
                );
            }
            GetInteraction => return Ok(interaction()),
            GetVisibleArrangement => {
                return Ok(self
                    .studio_layout()
                    .filter(|_| self.studio_open)
                    .map_or_else(
                        || json!({"open":false,"rows":[],"inspector":null}),
                        |ui| ui.visible_arrangement(studio),
                    ));
            }
            ListLanes {
                lane,
                at,
                start,
                end,
            } => return studio.list_lanes(lane, at, start, end),
            GetProject
            | GetLibrarySampleMetadata { .. }
            | GetAudioProcessing { .. }
            | GetSemanticLibrary
            | GetCorpusJob { .. }
            | ListAudioPlugins { .. }
            | InspectAudioPlugin { .. }
            | GetPluginClip { .. }
            | GetLibraryAnalysisCapabilities
            | FindLibraryMatches { .. }
            | GetLibraryMatches { .. }
            | AnalyzeEnergyMap { .. }
            | AnalyzeMix { .. }
            | AnalyzeHarmony { .. }
            | AnalyzeRhythmGrid { .. }
            | GetLibrarySampleAnalysis { .. }
            | ListLibraries
            | GetLibraryBrowser
            | GetLibraryPool { .. }
            | GetRollAnalysis
            | GetTrackRollSource { .. }
            | SearchLibrary { .. }
            | GetTrackStringInfo { .. }
            | GetSessionState
            | ListRegions { .. }
            | GetRegionProperties
            | SetEnergyMapView { .. }
            | SetHarmonicView { .. }
            | SetArrangeOverviewVisible { .. }
            | SetArrangeOverviewStyle { .. }
            | SetNormalizeDisplay { .. } => {}
            _ if !interaction().is_null() => {
                return Err(format!("busy: {}", interaction()["kind"]));
            }
            _ => {}
        }
        match command {
            GetAgentSettings
            | SetAgentSettings { .. }
            | GetAgentChat
            | SearchRegionsBySampleName { .. }
            | GetAgentActivity { .. }
            | ListAgentTurnRegions { .. }
            | AgentMediaCitation { .. }
            | SearchAgentLibraryFolders { .. }
            | SetAgentComposer { .. }
            | SendAgentMessage { .. }
            | EditQueuedAgentMessage { .. }
            | RemoveQueuedAgentMessage { .. }
            | ImplementAgentPlan { .. }
            | UndoAgentTurn { .. }
            | StopAgentTurn
            | ResumeAgentQueue => unreachable!(),
            ListProjectMedia | GetVisibleArrangement | GetInteraction | ListLanes { .. } => {
                unreachable!()
            }
            GetProject
            | GetLibrarySampleMetadata { .. }
            | GetAudioProcessing { .. }
            | GetSemanticLibrary
            | GetCorpusJob { .. }
            | GetLibraryAnalysisCapabilities
            | FindLibraryMatches { .. }
            | GetLibraryMatches { .. }
            | AnalyzeEnergyMap { .. }
            | AnalyzeMix { .. }
            | AnalyzeHarmony { .. }
            | AnalyzeRhythmGrid { .. }
            | GetLibrarySampleAnalysis { .. }
            | ListLibraries
            | GetLibraryBrowser
            | GetLibraryPool { .. }
            | GetRollAnalysis
            | GetTrackRollSource { .. }
            | SearchLibrary { .. }
            | ShowAudioProcessingResult { .. }
            | SetAudioProcessingBrowser { .. }
            | ListAudioPlugins { .. }
            | InspectAudioPlugin { .. }
            | GetPluginClip { .. }
            | RemoveSamplePlugin { .. }
            | SetPluginInterpolation { .. }
            | SetPluginAutomation { .. }
            | RenderAudioPlugin { .. }
            | RunAudioProcessing { .. }
            | AuditionAudioProcessing { .. }
            | ApplyAudioProcessing { .. }
            | CancelAudioProcessing { .. }
            | SemanticLibrary { .. }
            | RunCorpusOperation { .. }
            | CancelCorpusJob { .. }
            | SetCorpusBrowser { .. }
            | SetLibraryInspectionDetail { .. }
            | SetLibraryInspection { .. }
            | AuditionLibraryInspection { .. }
            | SelectLibraryMatchResult { .. }
            | CancelLibraryMatches { .. }
            | SetLibraryMatchSearch { .. }
            | SetLibraryRhythmTiming { .. }
            | AuditionLibraryMatch { .. }
            | SetMediaTab { .. }
            | SetLibraryViewport { .. }
            | NavigateLibraryFolder { .. }
            | SetLibraryLayout { .. }
            | SetPoolFolderIncluded { .. }
            | SetLibraryPoolMenu { .. }
            | AuditionLibrarySample { .. }
            | SetRollMenu { .. }
            | RollRegions { .. }
            | RollTracks { .. }
            | DetectMetadataSources { .. }
            | PreviewMetadataSource { .. }
            | AttachMetadataSource { .. }
            | RefreshLibrary { .. }
            | RemoveLibrary { .. }
            | RelocateLibrary { .. }
            | RequestLibraryAction { .. }
            | RegisterLibrary { .. }
            | SetSemanticRoll { .. }
            | AnalyzeRollSource { .. }
            | SetTrackRollState { .. }
            | SetLibraryPool { .. }
            | ImportLibrarySample { .. }
            | SetLibraryBrowser { .. }
            | NewProject { .. }
            | OpenProject { .. }
            | CleanUpProject { .. }
            | SaveProjectAs { .. }
            | RemoveRecentProject { .. }
            | LocateRecentProject { .. }
            | ImportAudio { .. }
            | RelinkAsset { .. }
            | AddAudioTracks { .. }
            | AddAudioTrack { .. }
            | PlaceRegion { .. }
            | SetFileMenu { .. } => return self.project_command(command),
            SetProjectMedia {
                query,
                open,
                layout,
                scroll,
            } => {
                if layout
                    .as_deref()
                    .is_some_and(|v| !matches!(v, "grid" | "list"))
                    || scroll.is_some_and(|v| !v.is_finite() || v < 0.)
                {
                    return Err("Invalid media browser layout or scroll".into());
                }
                if let Some(q) = query {
                    self.config.studio.set_media_query(q);
                }
                self.set_project_media_view(open, layout.as_deref().map(|v| v == "grid"), scroll);
                return self.session_command(ListProjectMedia);
            }
            BrowseProjectMedia { direction } => {
                if !matches!(direction.as_str(), "next" | "previous") {
                    return Err("Expected next or previous".into());
                }
                if let Some(w) = &studio.workspace {
                    w.lock().unwrap().select_media_tab(false)?;
                }
                let entries = studio.project_media.visible(&studio.arrangement);
                let current = entries
                    .iter()
                    .position(|e| Some(&e.key) == studio.media_highlight.as_ref());
                let index = match current {
                    Some(i) if direction == "next" => (i + 1).min(entries.len() - 1),
                    Some(i) => i.saturating_sub(1),
                    None => 0,
                };
                let key = entries.get(index).map(|e| e.key.clone());
                let detail = studio.media_detail.is_some();
                let auto = studio.media_auto_preview;
                self.set_project_media_view(Some(true), None, None);
                self.media_focused = true;
                self.track_list_focused = false;
                if let Some(key) = key {
                    let s = &mut self.config.studio;
                    let scroll = if detail {
                        s.media_list_scroll
                    } else {
                        s.media_scroll
                    };
                    let next = self.studio_layout().map_or(scroll, |l| {
                        l.reveal_media_sample(&self.config.studio, index, scroll)
                    });
                    if detail {
                        self.config.studio.media_list_scroll = next;
                    } else {
                        self.config.studio.media_scroll = next;
                    }
                    if current != Some(index) {
                        if detail {
                            return self.session_command(InspectProjectMedia { key: Some(key) });
                        }
                        self.config.studio.media_highlight = Some(key.clone());
                        if auto {
                            let available = self
                                .config
                                .media
                                .and_then(|m| m.resolve_audio(&key))
                                .is_some();
                            self.audition_media(available.then_some(key))?;
                        }
                    }
                }
                self.needs_redraw = true;
                return self.session_command(ListProjectMedia);
            }
            InspectProjectMedia { key } => {
                let available = if let Some(k) = &key {
                    if !studio
                        .project_media
                        .entries(&studio.arrangement)
                        .iter()
                        .any(|e| &e.key == k)
                    {
                        return Err("Unknown project sample".into());
                    }
                    self.config.media.and_then(|m| m.resolve_audio(k)).is_some()
                } else {
                    false
                };
                if let Some(w) = &studio.workspace {
                    w.lock().unwrap().select_media_tab(false)?;
                }
                let s = &mut self.config.studio;
                if key.is_some() {
                    if s.media_detail.is_none() {
                        s.media_list_scroll = s.media_scroll;
                    }
                    s.media_scroll = 0.;
                    s.media_highlight = key.clone();
                } else if s.media_detail.is_some() {
                    s.media_scroll = s.media_list_scroll;
                }
                s.media_selection_anchor = None;
                if s.sample_stage.open
                    && let Some(k) = &key
                    && let Some(id) = s
                        .project_media
                        .entries(&s.arrangement)
                        .iter()
                        .find(|e| &e.key == k)
                        .and_then(|e| e.asset_id.clone())
                {
                    s.sample_stage.show(Some(json!({"asset":id})));
                }
                s.media_detail = key.clone();
                s.media_expanded = s
                    .project_media
                    .entries(&s.arrangement)
                    .iter()
                    .find(|e| Some(&e.key) == key.as_ref())
                    .into_iter()
                    .flat_map(|e| e.tracks.iter().map(|t| t.track_id.clone()))
                    .collect();
                let auto = s.media_auto_preview;
                self.set_project_media_view(Some(true), None, None);
                if auto && key.is_some() {
                    self.audition_media(key.filter(|_| available))?;
                }
                return self.session_command(ListProjectMedia);
            }
            AuditionProjectMedia { key } => {
                self.audition_media(key)?;
                return self.session_command(ListProjectMedia);
            }
            SetMediaAutoPreview { enabled } => {
                self.config.studio.media_auto_preview = enabled;
                self.needs_redraw = true;
                return self.session_command(ListProjectMedia);
            }
            SetMediaTrackExpanded { track_id, expanded } => {
                let e = studio
                    .project_media
                    .entries(&studio.arrangement)
                    .iter()
                    .find(|e| Some(&e.key) == studio.media_detail.as_ref())
                    .ok_or("Inspect a sample first")?;
                if !e.tracks.iter().any(|t| t.track_id == track_id) {
                    return Err("Track does not use the inspected sample".into());
                }
                if expanded {
                    self.config.studio.media_expanded.insert(track_id);
                } else {
                    self.config.studio.media_expanded.remove(&track_id);
                }
                self.set_project_media_view(None, None, Some(self.config.studio.media_scroll));
                return self.session_command(ListProjectMedia);
            }
            SetMediaLocateRegion { enabled } => {
                self.config.studio.media_locate_region = enabled;
                self.needs_redraw = true;
                return self.session_command(ListProjectMedia);
            }
            RevealRegion {
                id,
                selection,
                audition,
                locate,
            } => {
                let (track_id, region) = studio
                    .arrangement
                    .tracks
                    .iter()
                    .find_map(|t| {
                        t.regions
                            .iter()
                            .find(|r| r.id == id)
                            .map(|r| (t.id.clone(), r.clone()))
                    })
                    .ok_or("Unknown region ID")?;
                let (ids, anchor) = studio.reveal_selection(&id, selection)?;
                let s = &mut self.config.studio;
                s.select_lane_view(crate::studio::TimelineViewMode::Regions);
                let start = region.start;
                let row = s
                    .row_for_track(&track_id)
                    .ok_or("Track is unavailable in Regions")?;
                s.selected_section = None;
                s.state.inspector_open = true;
                s.inspector_scroll = 0.;
                s.set_region_selection(ids);
                s.media_selection_anchor = anchor;
                if s.state.viewport.page_to(
                    (start * self.config.fps as f64) as usize,
                    self.config.duration_in_frames,
                ) {
                    s.state.follow_playhead = false;
                }
                self.refresh_lane_view();
                self.select_track(row);
                if locate {
                    self.seek_seconds(start, self.clock.is_playing());
                }
                (self.config.on_selection)(
                    &self.config.studio.arrangement,
                    &self.config.studio.selection,
                );
                if audition {
                    #[cfg(feature = "audio")]
                    {
                        let audio = self.audition_output.ok_or("Audio output unavailable")?;
                        self.audition_media(None)?;
                        audio.audition_region(
                            &region,
                            self.config.media.ok_or("Project media unavailable")?,
                        )?;
                        self.config.studio.media_playing = Some(region.sample);
                        self.config.studio.media_playing_region = Some(region.id);
                    }
                    #[cfg(not(feature = "audio"))]
                    return Err("Audio output unavailable".into());
                }
            }
            SetViewport { start, span, lane } => {
                self.config.studio.state.viewport = crate::studio::TimelineViewport::restore(
                    start,
                    span,
                    lane,
                    self.config.duration_in_frames,
                )?;
                self.config.studio.state.follow_playhead = false;
                self.refresh_lane_view();
            }
            SetScroll {
                first_row,
                inspector,
            } => {
                let layout = self
                    .studio_layout()
                    .filter(|_| self.studio_open)
                    .ok_or("Arrange closed")?;
                if first_row == Some(0)
                    || inspector.is_some_and(|n| !n.is_finite() || layout.inspector().is_none())
                {
                    return Err("Invalid scroll or panel closed".into());
                }
                let max = layout.max_scroll(studio);
                let limit = layout.inspector_scroll_limit(studio);
                if let Some(n) = first_row {
                    self.config.studio.state.scroll.set_first((n - 1).min(max));
                }
                if let Some(n) = inspector {
                    self.config.studio.inspector_scroll = n.clamp(0., limit);
                }
                self.config.studio.timeline_revision += 1;
                self.needs_redraw = true;
                return self.session_command(GetVisibleArrangement);
            }
            InspectSection { id } => {
                if !studio.arrangement.sections.iter().any(|s| s.id == id) {
                    return Err("Unknown section".into());
                }
                self.config.studio.selected_section = Some(id);
                self.config.studio.state.inspector_open = true;
                self.refresh_lane_view();
            }
            SetMarkerSource { source } => {
                let scenes = match source.as_str() {
                    "scenes" if !studio.video_scenes.is_empty() => true,
                    "sections" if !studio.arrangement.sections.is_empty() => false,
                    _ => return Err("Unavailable marker source".into()),
                };
                self.config.studio.show_video_scenes = scenes;
                self.config.studio.selected_section = None;
                self.config.studio.refresh_metadata();
            }
            CreateArrangementSection {
                name,
                start_bar,
                start_seconds,
            } => {
                let id = self.create_arrangement_section(&name, start_bar, start_seconds)?;
                return Ok(
                    json!({"section_id":id,"arrangement_sections":self.config.studio.arrangement.sections}),
                );
            }
            SelectTracks { ids } => self.select_tracks(&ids)?,
            DeleteSelectedTracks { confirm_regions } => {
                let ids = studio.selected_track_ids();
                let removed = self.delete_tracks(|n| {
                    crate::edit_history::ArrangementEdit::confirm_track_regions(n, confirm_regions)
                })?;
                self.needs_redraw = true;
                return Ok(json!({"removed_track_ids":ids,"removed_region_ids":removed}));
            }
            MoveSelectedTracks { direction } => {
                let ids = studio.selected_track_ids();
                let changed = self.move_selected_tracks(direction)?;
                return Ok(json!({"track_ids":ids,"direction":direction,"changed":changed}));
            }
            MoveTrack { id, position } => {
                let changed = self.move_track(&id, position)?;
                return Ok(json!({"track_id":id,"position":position,"changed":changed}));
            }
            RenameTrack { id, name } => self.edit_metadata("track", &id, &name)?,
            RenameSection { id, name } => self.edit_metadata("section", &id, &name)?,
            MoveSectionBoundary { id, seconds } => {
                self.edit_metadata("boundary", &id, &seconds.to_string())?
            }
            Navigate { action } => self.navigate(&action)?,
            SetRegionMute { .. }
            | SetRegionReverse { .. }
            | SetRegionVoice { .. }
            | SetRegionDucking { .. }
            | SetRegionFadeCurve { .. } => {
                let (label, value) = match &command {
                    SetRegionMute { enabled } => ("Mute", enabled.to_string()),
                    SetRegionReverse { enabled } => ("Reverse", enabled.to_string()),
                    SetRegionVoice { enabled } => ("Voice", enabled.to_string()),
                    SetRegionDucking { enabled } => ("Ducking", enabled.to_string()),
                    SetRegionFadeCurve { curve } => ("Fade curve", curve.clone()),
                    _ => unreachable!(),
                };
                let row = studio
                    .property_rows()
                    .iter()
                    .position(|r| r.label == label)
                    .ok_or("Select regions first")?;
                if !self.apply_property(row, &value) {
                    return Err(self.region_save_error.clone().unwrap_or_default());
                }
            }
            GetTrackStringInfo { track } => {
                let i = studio
                    .arrangement
                    .tracks
                    .iter()
                    .position(|t| t.id == track)
                    .ok_or("Unknown track")?;
                return Ok(json!(studio.string_info(i, self.transport_seconds())));
            }
            GetSessionState => {
                let fps = self.config.fps as f64;
                let seconds = self.transport_seconds();
                let frame = ((seconds * fps).floor() as usize).min(self.last_frame());
                let hovered = self.hovered_string_index();
                let displayed = studio
                    .displayed_string_index(hovered)
                    .and_then(|i| studio.string_info(i, seconds));
                let musical = |seconds| studio.arrangement.music.map(|grid| grid.position(seconds));
                let (project_session, project_id) = studio
                    .workspace
                    .as_ref()
                    .map(|w| {
                        let w = w.lock().unwrap();
                        (
                            Some(w.session.clone()),
                            w.current.as_ref().map(|s| s.doc.id.clone()),
                        )
                    })
                    .unwrap_or_default();
                let tracks = studio
                    .arrangement
                    .tracks
                    .iter()
                    .enumerate()
                    .map(|(i, t)| json!({"id":t.id,"position":i+1,"name":t.name,"state":t.state}))
                    .collect::<Vec<_>>();
                let scenes=studio.video_scenes.iter().map(|s|json!({"name":s.name,"start_seconds":s.frames.start as f64/fps,"end_seconds":s.frames.end as f64/fps})).collect::<Vec<_>>();
                let sections=studio.arrangement.sections.iter().enumerate().map(|(i,s)|json!({"id":s.id,"name":s.name,"start_seconds":s.start,"end_seconds":studio.section_bounds(i).end})).collect::<Vec<_>>();
                return Ok(
                    json!({"master_gain_db":studio.arrangement.master_gain_db.unwrap_or(0.),"project_session":project_session,"project_id":project_id,"preview_pid":std::process::id(),"mix_visualizer":{"enabled":studio.state.mix_visualizer && !(self.studio_open && self.studio_layout().is_some_and(|l| l.sample_editor_expanded)),"style":if studio.state.string_style{"strings"}else{"rings"},"displayed_string":displayed.as_ref(),"hovered_string":displayed.as_ref().filter(|info|Some(info.track_number-1)==hovered),"track_peaks":studio.arrangement.tracks.iter().zip(&studio.state.string_levels).map(|(t,p)|(&t.id,p)).collect::<std::collections::BTreeMap<_,_>>(),"levels":studio.state.mix_levels,"gpu":self.presenter.as_ref().is_some_and(|p|p.is_gpu())},"active_track_id":active,"selected_track_ids":studio.selected_track_ids(),"selected_region_ids":studio.selection,
                    "duration_seconds":studio.duration_seconds(),"fps":fps,"available_views":studio.available_views(),"last_edit_error":self.region_save_error,"inspected_section_id":studio.selected_section,"marker_source":if studio.show_video_scenes || studio.arrangement.sections.is_empty(){"scenes"}else{"sections"},"toolbar_focus":self.toolbar_focus.and_then(crate::studio::transport_buttons::label),"keyboard_focus":if self.toolbar_focus.is_some(){json!("toolbar")}else if !interaction().is_null(){interaction()["kind"].clone()}else if self.track_list_focused{json!("track_list")}else{json!("window")},"music":studio.arrangement.music,"timeline":studio.arrangement.timing,"cycle_beats":studio.cycle_beats,"ruler":if studio.beat_ruler {"bars_beats"} else {"time"},"snap":studio.snap.label(),"snap_playhead":studio.state.snap_playhead,"effective_snap":self.effective_snap().label(),
                    "playhead_musical":musical(seconds),
                    "time_range_clipboard":studio.workspace.as_ref().and_then(|w|w.lock().unwrap().time_range_clipboard.as_ref().map(|c|json!({"start_seconds":c.range.start,"end_seconds":c.range.end,"region_count":c.count()}))),
                    "cycle":studio.cycle_range.as_ref().map(|r|json!({"start_frame":(r.start*fps).floor() as u64,"end_frame":(r.end*fps).ceil() as u64,
                    "start_musical":musical(r.start),"end_musical":musical(r.end),
                        "start_seconds":r.start,"end_seconds":r.end,"enabled":self.cycle_enabled})),
                    "sample_plugin_chain":studio.workspace.as_ref().and_then(|host|{
                        let w=host.lock().unwrap(); let b=w.sample_editor()?;
                        let recipe=if b.plugin_draft.is_object(){&b.plugin_draft}else{&b.processing_state["result"]["recipe"]};
                        Some(std::iter::once(recipe).chain(recipe["effects"].as_array().into_iter().flatten()).filter_map(|r|r["plugin"].as_str()).enumerate().map(|(i,id)|json!({"slot":i+1,"plugin":id})).collect::<Vec<_>>())
                    }).unwrap_or_default(),
                    "plugin_automation_lanes":studio.workspace.as_ref().and_then(|host|{
                        let w = host.lock().unwrap();
                        w.sample_editor().map(|b| json!(crate::projects::processing::plugins::automation_lanes(&b.plugin_draft)))
                    }),"energy_map_view":studio.energy_info(),"harmonic_view":studio.harmonic_info(),"audio_report":{"visible":studio.report.show,"kind":studio.report.state["kind"],"status":studio.report.state["status"]},"sample_editor_view":studio.sample_stage.info(),"sample_editor_expanded":self.studio_layout().is_some_and(|l| l.sample_editor_expanded),"sample_editor_height":studio.sample_stage.open.then(||self.studio_layout().map(|l|l.sample_editor_height())).flatten(),"sample_editor_details":studio.sample_stage.open && self.studio_layout().is_some_and(|l|l.sample_details_visible()),"viewport":studio.state.viewport,"packed_lane":studio.selected_lane_summary(),"can_undo":studio.history_available(Direction::Undo),"can_redo":studio.history_available(Direction::Redo),
                    "view":studio.view_mode().label(),"selected_row":studio.selected_row().map(|n|n+1),"follow":studio.state.follow_playhead,
                    "expand":studio.state.selected_track_height_expanded,"normalize_display":studio.state.track_waveform_display_normalized,"arrange_overview_visible":studio.state.overview_visible,"arrange_overview_style":studio.state.overview_style,"arrange_overview_frame_sizes":studio.overview_frame_sizes(),"inspector":studio.state.inspector_open,"inspector_visible":self.studio_open && self.studio_layout().and_then(|l|l.inspector()).is_some(),"track_headers_open":studio.state.track_headers_open,"track_headers_visible":self.studio_open && self.studio_layout().is_some_and(|l|l.track_headers_visible()),"agent_pane_open":studio.state.agent_open,
                    "fullscreen":self.is_fullscreen(),"focus_view":!self.studio_open,"controls_enabled":self.controls_enabled,
                    "layout":{"library_width":studio.state.library_width,"visible_library_width":self.studio_layout().and_then(|l|l.media_panel()).map(|r|r.width()),"header_width":studio.state.track_header_width,"inspector_width":studio.state.inspector_width,"picture_fraction":studio.state.preview_height_fraction,"visible_picture_height":self.studio_layout().filter(|l|self.studio_open && !l.sample_editor_expanded).map(|l|l.stage.height())},
                    "video_scenes":scenes,"arrangement_sections":sections,"sections":if sections.is_empty(){scenes}else{sections},
                    "section_launch_quantization":studio.launch_quantization,
                    "pending_section_launch":studio.pending_launch.as_ref().map(|p|json!({"section_id":p.section_id,"destination_seconds":p.destination,"remaining_seconds":(p.deadline-self.clock.exact_position()/self.clock.fps).max(0.)})),
                    "playing":self.clock.is_playing(),"playhead_frame":frame,"displayed_frame":self.playhead(),"playhead_seconds":seconds,
                    "tracks":tracks }),
                );
            }
            SetTimeline {
                setting,
                value,
                section_id,
            } => self.save_timeline(&setting, &value, section_id.as_deref())?,
            SetGrid {
                extend,
                bpm,
                numerator,
                denominator,
            } => {
                self.change_grid(
                    fframes::MusicalGrid {
                        bpm,
                        numerator,
                        denominator,
                    },
                    extend,
                )?;
            }
            SetTempo { bpm } => self.change_grid(
                fframes::MusicalGrid {
                    bpm,
                    ..studio.arrangement.music.unwrap_or_default()
                },
                false,
            )?,
            SetMeter {
                numerator,
                denominator,
            } => self.change_grid(
                fframes::MusicalGrid {
                    numerator,
                    denominator,
                    ..studio.arrangement.music.unwrap_or_default()
                },
                false,
            )?,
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
            SetSnapPlayhead { enabled } => self.set_snap_playhead(enabled),
            SetCycleRange {
                start,
                end,
                enabled,
            } => self.set_session_range(start, end, enabled)?,
            MoveCycle { seconds, snap } | ResizeCycle { seconds, snap, .. } => {
                if !seconds.is_finite() {
                    return Err("Expected finite seconds".into());
                }
                let mode = match &command {
                    MoveCycle { .. } => CycleDragMode::Move,
                    ResizeCycle { edge, .. } if edge == "in" => CycleDragMode::In,
                    ResizeCycle { edge, .. } if edge == "out" => CycleDragMode::Out,
                    _ => return Err("Expected in or out".into()),
                };
                let division = if snap {
                    self.effective_snap()
                } else {
                    fframes::SnapDivision::Off
                };
                let range = studio
                    .edited_cycle(mode, 0., seconds, division)
                    .ok_or("A marked range with positive duration is required")?;
                if studio.cycle_range.as_ref() != Some(&range) {
                    self.mark_cycle_at(Some(range), self.transport_seconds());
                }
            }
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
                    None,
                )?;
                self.config.studio.cycle_beats = true;
            }
            SetCycleSection { ref name } | SetCycleScene { ref name } => {
                let arrangement = matches!(command, SetCycleSection { .. })
                    && !studio.arrangement.sections.is_empty();
                if arrangement {
                    let i = studio
                        .arrangement
                        .sections
                        .iter()
                        .position(|s| &s.id == name || &s.name == name)
                        .ok_or("Unknown arrangement section")?;
                    let range = studio.section_bounds(i);
                    let beats = studio
                        .arrangement
                        .timing
                        .section_beats
                        .get(&studio.arrangement.sections[i].id)
                        .copied()
                        .unwrap_or(studio.arrangement.timing.beats);
                    self.mark_cycle_at(Some(range.clone()), range.start);
                    self.config.studio.cycle_beats = beats;
                    return self.session_command(GetSessionState);
                }

                let s = studio
                    .video_scenes
                    .iter()
                    .find(|s| &s.name == name || &s.full_name == name)
                    .ok_or("Unknown section")?;
                let fps = self.config.fps as f64;
                let start = s.frames.start;
                let end = s.frames.end.min(self.config.duration_in_frames);
                if start >= end {
                    return Err("Section is outside the timeline".into());
                }
                self.mark_cycle(Some(start as f64 / fps..end as f64 / fps), start);
            }
            CopySelectedRegions => self.copy_selected_regions()?,
            DeleteSelectedRegions => self.delete_selected_regions()?,
            DuplicateSelectedRegions => self.duplicate_selection(None)?,
            SelectAllRegions => self.select_all_regions()?,
            SelectRegionsInCycle => self.select_regions_in_cycle()?,
            CopyCycleRange => self.copy_marked_range()?,
            PasteAtPlayhead => self.paste_at_playhead()?,
            SetCycleToSelection => {
                let range = studio
                    .selected_region_cycle()
                    .ok_or("Select regions first")?;
                self.mark_cycle_at(Some(range), self.transport_seconds());
            }
            MarkIn | MarkOut => self.mark_cycle_edge(matches!(command, MarkIn))?,
            ClearCycle => self.mark_cycle_at(None, self.transport_seconds()),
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
            LaunchSection { id } => self.launch_section(&id)?,
            CancelSectionLaunch => self.cancel_section_launch(),
            SetSectionLaunchQuantization { quantization } => {
                self.set_launch_quantization(quantization)?
            }
            PlayFromCycleStart => self.seek_cycle_start(true)?,
            Seek {
                cycle_start: true,
                seconds: None,
                bar: None,
                beat: None,
                section: None,
            } => self.seek_cycle_start(self.clock.is_playing())?,
            Seek {
                cycle_start: true, ..
            } => return Err("Specify only one seek destination".into()),
            Seek {
                cycle_start: false,
                seconds,
                bar,
                beat,
                section,
            } => {
                let seconds = match (seconds, bar, beat, section) {
                    (Some(s), None, None, None) => s,
                    (None, None, None, Some(id)) => {
                        studio
                            .arrangement
                            .sections
                            .iter()
                            .find(|s| s.id == id)
                            .ok_or("Unknown section ID")?
                            .start
                    }
                    (None, Some(bar), Some(beat), None) => {
                        let g = studio
                            .arrangement
                            .music
                            .ok_or("Set the musical grid first")?;
                        if bar < 1 || !(1..=u64::from(g.numerator)).contains(&beat) {
                            return Err("Invalid bar or beat".into());
                        }
                        (bar - 1) as f64 * g.bar() + (beat - 1) as f64 * g.beat()
                    }
                    _ => return Err("Specify seconds, --bar and --beat, or --section".into()),
                };
                if !seconds.is_finite() || !(0.0..=studio.duration_seconds()).contains(&seconds) {
                    return Err("Seek is outside the timeline".into());
                }
                self.seek_seconds(seconds, self.clock.is_playing());
            }
            SelectTrackRegions { track } => {
                self.select_track_by_id_with_regions(&track)?;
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
                self.config.studio.selected_section = None;
                self.config.studio.set_region_selection(ids);
                (self.config.on_selection)(
                    &self.config.studio.arrangement,
                    &self.config.studio.selection,
                );
            }
            MoveRegions {
                copy,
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
                    studio.snap_time(seconds, self.effective_snap())
                } else {
                    seconds
                };
                let delta = target - r.start;
                self.region_save_error = None;
                if copy {
                    self.duplicate_selected(delta, track_shift)?;
                } else {
                    self.move_selected_regions(delta, track_shift);
                }
                if let Some(error) = &self.region_save_error {
                    return Err(error.clone());
                }
            }
            ListRegions {
                track_id,
                sample_key,
            } => {
                if let Some(id) = &track_id
                    && !studio.arrangement.tracks.iter().any(|t| &t.id == id)
                {
                    return Err("Unknown track".into());
                }
                let asset_ids = studio
                    .workspace
                    .as_ref()
                    .and_then(|w| {
                        w.lock().unwrap().current.as_ref().map(|s| {
                            s.doc
                                .assets
                                .iter()
                                .map(|a| (a.name.clone(), a.id.clone()))
                                .collect::<std::collections::HashMap<_, _>>()
                        })
                    })
                    .unwrap_or_default();
                let asset_ids = &asset_ids;
                let regions=studio.arrangement.tracks.iter().filter(|t|track_id.as_ref().is_none_or(|id| *id==t.id)).flat_map(|t|t.regions.iter().filter(|r|sample_key.as_ref().is_none_or(|k|&r.sample==k)).map(move |r|json!({"id":r.id,"track_id":t.id,"start":r.start,"duration":r.duration,"sample":r.sample,"asset_id":asset_ids.get(&r.sample)}))).collect::<Vec<_>>();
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
            SetRegionGain { db } | AdjustRegionGain { db } => {
                if !db.is_finite()
                    || studio.selection.is_empty()
                    || studio.arrangement.selection_locked(&studio.selection, 0)
                {
                    return Err("Select unlocked regions and supply a finite gain".into());
                }
                self.region_save_error = None;
                self.edit_region_gain(db, matches!(command, SetRegionGain { .. }));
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
                if !studio.history_available(direction) {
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
                self.config.studio.selected_section = None;
                self.select_track(row - 1);
            }
            SetFollow { enabled } => self.config.studio.state.follow_playhead = enabled,
            SetExpand { enabled } => {
                let row = studio.selected_row().ok_or("Select a row first")?;
                self.config.studio.state.selected_track_height_expanded = enabled;
                self.reveal_track_row(row);
            }
            SampleAutomation { action, value } => {
                return self.sample_automation(&action, value.as_deref());
            }
            SetSampleEditorView {
                height,
                expanded,
                parameter,
                stage,
                enabled,
                asset,
                editor,
            } => {
                let input =
                    if expanded.is_some() && asset.is_none() && !editor && studio.sample_stage.open
                    {
                        studio.sample_stage.input.clone()
                    } else if let Some(id) = asset {
                        if !studio
                            .project_media
                            .entries(&studio.arrangement)
                            .iter()
                            .any(|e| e.asset_id.as_ref() == Some(&id))
                        {
                            return Err("Unknown project asset".into());
                        }
                        Some(json!({"asset":id}))
                    } else if editor {
                        studio
                            .workspace
                            .as_ref()
                            .and_then(|w| {
                                w.lock()
                                    .unwrap()
                                    .sample_editor()
                                    .map(|b| b.processing_input.clone())
                            })
                            .filter(|v| !v.is_null())
                    } else {
                        None
                    };
                let s = &mut self.config.studio;
                if enabled {
                    if let Some(h) = height {
                        s.state.resize_lower_editor(h);
                    }
                    if let Some(expanded) = expanded {
                        s.sample_stage.expanded = expanded;
                    }
                    s.sample_stage.show(input);
                    s.update_sample_stage(self.config.media);
                    if let Some(key) = parameter {
                        let next = Some((stage.unwrap_or(0), key));
                        if next != s.sample_stage.focus {
                            s.sample_stage.selected = None;
                            s.sample_stage.shape_range = None;
                        }
                        s.sample_stage.focus = next;
                    }
                } else {
                    s.sample_stage = Default::default();
                }
                self.refresh_lane_view();
            }
            SetMixVisualizer { enabled, style } => {
                #[cfg(feature = "audio")]
                let available = self.audio.is_some();
                #[cfg(not(feature = "audio"))]
                let available = false;
                if enabled && !available {
                    return Err("Song audio output is unavailable".into());
                }
                if let Some(style) = style {
                    self.config.studio.state.string_style = match style.as_str() {
                        "strings" => true,
                        "rings" => false,
                        _ => return Err("Expected strings or rings".into()),
                    };
                }
                self.config.studio.state.mix_visualizer = enabled;
                self.config.studio.state.mix_levels = [0.; 3];
                self.needs_redraw = true;
            }
            SetEnergyMapView {
                visible,
                scope,
                mode,
                height,
                refresh,
            } => {
                let s = &mut self.config.studio;
                let previous = (s.state.energy_visible, s.state.energy_selected);
                s.state.energy_visible = visible;
                if let Some(scope) = scope {
                    s.state.energy_selected = scope == "selected";
                }
                if let Some(mode) = mode {
                    s.state.energy_mode = mode;
                }
                if let Some(height) = height {
                    s.state.energy_height = height;
                }
                if refresh || previous != (visible, s.state.energy_selected) {
                    s.energy_refresh();
                }
                self.refresh_lane_view();
            }
            SetHarmonicView { visible, height } => self.set_harmonic_view(visible, height),
            SetArrangeOverviewVisible { visible } => self.set_arrange_overview(Some(visible), None),
            SetArrangeOverviewStyle { style } => self.set_arrange_overview(None, Some(style)),
            SetNormalizeDisplay { enabled } => {
                self.config.studio.state.track_waveform_display_normalized = enabled
            }
            SetAgentPane { enabled } => self.set_agent_pane(enabled),
            SetTrackHeaders { enabled } => self.set_track_headers(enabled),
            SetInspector { enabled } => self.set_inspector(enabled),
            SetLayout {
                library_width,
                header_width,
                inspector_width,
                picture_fraction,
            } => {
                let layout = self.studio_layout().ok_or("Arrange view is closed")?;
                let width = layout.arrange_width();
                let inspector_limit = inspector_width.map(|w| layout.clamp_inspector_width(w));
                if width < 220.
                    || library_width.is_some_and(|n| !n.is_finite() || n < 176.)
                    || header_width.is_some_and(|n| !n.is_finite() || n < 48.)
                    || inspector_width.is_some_and(|n| !n.is_finite() || n < 156.)
                    || picture_fraction.is_some_and(|n| !(0.0..=1.).contains(&n))
                {
                    return Err("Invalid panel dimensions".into());
                }
                let header_width = header_width.map(|n| layout.clamp_header_width(n));
                let state = &mut self.config.studio.state;
                if let Some(n) = library_width {
                    if let Some(host) = &self.config.studio.workspace {
                        host.lock().unwrap().save_library_width(n)?;
                    }
                    state.library_width = Some(n);
                }
                if let Some(n) = header_width {
                    state.track_header_width = n;
                }
                if let Some(n) = inspector_limit {
                    state.inspector_width = n;
                }
                if let Some(fraction) = picture_fraction {
                    state.resize_preview(fraction);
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
            Zoom { action } => self.apply_zoom(action),
            SetTrackMix {
                track_id,
                gain_db,
                pan,
            } => {
                let id = track_id
                    .or_else(|| active.map(str::to_owned))
                    .ok_or("No active track")?;
                let mut next = self.config.studio.arrangement.clone();
                let t = next
                    .tracks
                    .iter_mut()
                    .find(|t| t.id == id)
                    .ok_or("Unknown track")?;
                let changed = t.state.set_mix(gain_db, pan)?;
                let state = t.state;
                if changed {
                    self.commit_mixer(next)?;
                }
                return Ok(json!({"track_id":id,"state":state,"changed":changed}));
            }
            SetMasterLevel { db } => {
                if !(-96.0..=24.0).contains(&db) {
                    return Err("Gain must be -96 to +24 dB".into());
                }
                let mut next = self.config.studio.arrangement.clone();
                let changed = next.master_gain_db.unwrap_or(0.) != db;
                if changed {
                    next.master_gain_db = Some(db);
                    self.commit_mixer(next)?;
                }
                return Ok(json!({"master_gain_db":db,"changed":changed}));
            }
            SetTrackState {
                track_id,
                track_ids,
                selected,
                patch,
            } => {
                if selected && (!track_ids.is_empty() || track_id.is_some()) {
                    return Err("Choose --selected or explicit track IDs".into());
                }
                if selected || !track_ids.is_empty() {
                    if track_id.is_some() {
                        return Err("Specify track_id or track_ids".into());
                    }
                    let ids = if selected {
                        studio.selected_track_ids()
                    } else {
                        track_ids.into_iter().collect()
                    };
                    let changed = self.set_track_states(&ids, patch)?;
                    let tracks = self
                        .config
                        .studio
                        .arrangement
                        .tracks
                        .iter()
                        .filter(|t| ids.contains(&t.id))
                        .map(|t| json!({"track_id":t.id,"state":t.state}))
                        .collect::<Vec<_>>();
                    return Ok(json!({"tracks":tracks,"changed":changed}));
                }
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

    fn set_session_range(
        &mut self,
        start: f64,
        end: f64,
        enabled: Option<bool>,
    ) -> Result<(), String> {
        if !start.is_finite()
            || !end.is_finite()
            || start < 0.
            || start >= end
            || end > self.config.studio.duration_seconds()
        {
            return Err("Cycle must be a nonempty range inside the timeline".into());
        }
        self.apply_cycle_range(start..end, enabled);
        Ok(())
    }
}
