use super::*;
use crate::projects::{MenuAction, Shared, document};
use crate::session::{Reply, SessionCommand};
use serde_json::json;
pub(super) struct PendingRoll {
    worker: std::thread::JoinHandle<Result<crate::projects::PreparedRoll, String>>,
    reply: Option<std::sync::mpsc::Sender<Reply>>,
}
pub(crate) struct Resume {
    session: String,
    state: crate::studio::TimelineViewState,
    view: crate::studio::TimelineViewMode,
    selection: std::collections::BTreeSet<String>,
    seconds: f64,
    playing: bool,
    cycle: Option<std::ops::Range<f64>>,
    enabled: bool,
    snap: fframes::SnapDivision,
    beats: bool,
    quant: crate::SectionLaunchQuantization,
    detail: Option<String>,
    highlight: Option<String>,
    layout: bool,
    scroll: f32,
    list_scroll: f32,
    auto: bool,
    locate: bool,
    inspector: f32,
}
impl App<'_, '_> {
    pub(super) fn start_roll(
        &mut self,
        track: String,
        entire: bool,
        regions: Vec<String>,
        reply: Option<std::sync::mpsc::Sender<Reply>>,
    ) -> Result<(), String> {
        if self.pending_roll.is_some() {
            return Err("A Roll is already being prepared".into());
        }
        let ws = self
            .config
            .studio
            .workspace
            .as_ref()
            .ok_or("Open a song first")?;
        let job = ws.lock().unwrap().roll_input(&track, entire, &regions)?;
        self.pending_roll = Some(PendingRoll {
            worker: std::thread::spawn(move || job.prepare()),
            reply,
        });
        Ok(())
    }
    pub(super) fn finish_ready_roll(&mut self) {
        if !self
            .pending_roll
            .as_ref()
            .is_some_and(|r| r.worker.is_finished())
        {
            return;
        }
        let pending = self.pending_roll.take().unwrap();
        let result = (|| {
            let prepared = pending.worker.join().map_err(|_| "Roll worker stopped")??;
            let host = self
                .config
                .studio
                .workspace
                .clone()
                .ok_or("Project closed")?;
            let mut ws = host.lock().unwrap();
            let result = ws.finish_roll(prepared)?;
            self.install_source_swap(&ws)?;
            Ok(result)
        })();
        self.region_save_error = result.as_ref().err().cloned();
        self.needs_redraw = true;
        if let Some(reply) = pending.reply {
            let _ = reply.send(result);
        }
    }
    pub(super) fn install_source_swap(
        &mut self,
        w: &crate::projects::Workspace,
    ) -> Result<(), String> {
        let song = w.song()?;
        let project = song.doc.translate(&song.doc.arrangement, false)?;
        let studio = &mut self.config.studio;
        #[cfg(feature = "audio")]
        if let Some(audio) = self.audio {
            let old: std::collections::HashMap<_, _> = studio
                .arrangement
                .tracks
                .iter()
                .flat_map(|t| &t.regions)
                .map(|r| (&r.id, &r.sample))
                .collect();
            audio.swap_sources(
                project
                    .tracks
                    .iter()
                    .flat_map(|t| &t.regions)
                    .filter(|r| old.get(&r.id) != Some(&&r.sample))
                    .cloned(),
            );
        }
        studio.project_media = crate::studio::ProjectMedia::from_provider(self.config.media);
        for a in &song.doc.assets {
            studio.project_media.declare(&a.name, &a.id);
        }
        studio.install_edit(project, self.config.media);
        self.needs_redraw = true;
        Ok(())
    }
    pub(crate) fn capture_workspace(&self, session: String) -> Resume {
        let s = &self.config.studio;
        Resume {
            session,
            state: s.state.clone(),
            view: s.view_mode(),
            selection: s.selection.clone(),
            seconds: self.transport_seconds(),
            playing: self.clock.is_playing(),
            cycle: s.cycle_range.clone(),
            enabled: self.cycle_enabled,
            snap: s.snap,
            beats: s.beat_ruler,
            quant: s.launch_quantization,
            detail: s.media_detail.clone(),
            highlight: s.media_highlight.clone(),
            layout: s.media_grid,
            scroll: s.media_scroll,
            list_scroll: s.media_list_scroll,
            auto: s.media_auto_preview,
            locate: s.media_locate_region,
            inspector: s.inspector_scroll,
        }
    }
    pub(crate) fn set_workspace(&mut self, w: Option<Shared>, resume: Option<Resume>) {
        let s = &mut self.config.studio;
        let mut seek = None;
        if let Some(ws) = &w {
            let mut ws = ws.lock().unwrap();
            s.file_menu = ws.current.is_none();
            if let Some(song) = &ws.current {
                for a in &song.doc.assets {
                    s.project_media.declare(&a.name, &a.id);
                }
                if let Some(r) = resume.filter(|r| r.session == ws.session) {
                    s.state = r.state;
                    s.select_lane_view(r.view);
                    if s.selected_row().is_none() {
                        s.select_track(0);
                    }
                    s.snap = r.snap;
                    s.beat_ruler = r.beats;
                    s.launch_quantization = r.quant;
                    s.media_detail = r.detail;
                    s.media_highlight = r.highlight;
                    s.media_grid = r.layout;
                    s.media_scroll = r.scroll;
                    s.media_list_scroll = r.list_scroll;
                    s.media_auto_preview = r.auto;
                    s.media_locate_region = r.locate;
                    s.inspector_scroll = r.inspector;
                    s.cycle_range = r.cycle.and_then(|v| {
                        let end = v.end.min(s.duration_seconds());
                        (end > v.start).then_some(v.start..end)
                    });
                    self.cycle_enabled = r.enabled && s.cycle_range.is_some();
                    let selected = r
                        .selection
                        .into_iter()
                        .filter(|id| {
                            s.arrangement
                                .tracks
                                .iter()
                                .any(|t| t.regions.iter().any(|r| r.id == *id))
                        })
                        .collect();
                    s.set_region_selection(selected);
                    seek = Some((r.seconds, r.playing));
                }
                if let Some(row) = ws
                    .track
                    .take()
                    .as_deref()
                    .and_then(|id| s.row_for_track(id))
                {
                    s.select_track(row);
                }
                if let Some(id) = ws.selection.take() {
                    s.set_region_selection([id].into());
                }
            }
        }
        s.workspace = w;
        if let Some((t, playing)) = seek {
            self.seek_seconds(t, playing);
        }
    }
    pub(super) fn check_project_request(
        &self,
        id: Option<&str>,
        cmd: &SessionCommand,
    ) -> Result<(), String> {
        use SessionCommand::*;
        if let Some(w) = &self.config.studio.workspace {
            let w = w.lock().unwrap();
            if w.reload {
                return Err("Project is changing. Read get-project again.".into());
            }
            let read = matches!(
                cmd,
                GetProject
                    | GetLibrarySampleMetadata { .. }
                    | GetLibraryAnalysisCapabilities
                    | GetLibrarySampleAnalysis { .. }
                    | ListLibraries
                    | GetLibraryBrowser
                    | GetLibraryPool { .. }
                    | GetTrackRollSource { .. }
                    | SearchLibrary { .. }
                    | GetSessionState
                    | GetVisibleArrangement
                    | GetInteraction
                    | ListRegions { .. }
                    | ListProjectMedia
                    | GetRegionProperties
                    | ListLanes { .. }
            );
            if (!read || id.is_some()) && id != Some(w.session.as_str()) {
                return Err(
                    "Wrong document session. Read get-project and pass its session_id.".into(),
                );
            }
        }
        Ok(())
    }
    pub(super) fn project_command(&mut self, cmd: SessionCommand) -> Reply {
        use SessionCommand::*;
        let host = self
            .config
            .studio
            .workspace
            .clone()
            .ok_or("This preview does not host portable projects")?;
        let mut w = host.lock().unwrap();
        let mut created = None;
        use crate::projects::library::{Source, parse};
        match cmd {
            RollRegions {
                track,
                entire_track,
                region,
            } => {
                drop(w);
                self.start_roll(track, entire_track, region, None)?;
                return Ok(json!({"preparing":true}));
            }
            GetLibraryAnalysisCapabilities => {
                return serde_json::from_str(include_str!("../../analysis_capabilities.json"))
                    .map_err(|e| e.to_string());
            }
            GetLibrarySampleAnalysis {
                library,
                path,
                slice,
                summary_only,
            } => {
                if slice.is_some() && summary_only {
                    return Err("Choose one slice or a whole-file summary".into());
                }
                let mut result = w.library_sample_analysis(&Source { library, path })?;
                if let Some(data) = result["audio_file_analysis"].as_object_mut() {
                    if let Some(index) = slice {
                        let s = data
                            .get_mut("slices")
                            .and_then(|s| s.get_mut(index))
                            .ok_or("Slice index unavailable for this record")?
                            .take();
                        data.remove("slices");
                        data.remove("families");
                        data.insert("slice".into(), s);
                    } else if summary_only {
                        data.remove("slices");
                    }
                }
                return Ok(result);
            }
            GetLibrarySampleMetadata { library, path } => {
                return w.library_sample_metadata(&Source { library, path });
            }
            RefreshLibrary { library } => {
                let root = w.catalog.get(&library)?.root.clone();
                created = Some(w.start_scan(&root)?);
            }
            RegisterLibrary { path } => {
                created = Some(w.start_scan(&path)?);
                w.refresh_browser()?;
            }
            GetLibraryBrowser => return Ok(self.library_browser_info(&w)),
            NavigateLibraryFolder { folder } => {
                w.navigate_folder(folder.as_deref().map(Source::parse).transpose()?)?;
                self.config.studio.library_search_focused = false;
            }
            SetLibraryLayout { layout } => {
                let b = w.browser.as_mut().ok_or("Open Libraries first")?;
                b.layout = layout;
            }
            SetLibraryPoolMenu { open } => {
                let b = w.browser.as_mut().ok_or("Open Libraries first")?;
                b.show_pool_menu(open);
            }
            SetPoolFolderIncluded {
                track,
                folder,
                included,
            } => {
                w.set_folder_included(track.as_deref(), Source::parse(&folder)?, included)?;
                w.refresh_browser()?;
                self.config.studio.timeline_revision += 1;
                self.needs_redraw = true;
                return w.pool_info(track.as_deref(), None);
            }
            AuditionLibrarySample {
                sample,
                track,
                scope,
            } => {
                #[cfg(not(feature = "audio"))]
                return Err("Audio unavailable".into());
                #[cfg(feature = "audio")]
                {
                    let audio = self.audition_output.ok_or("Audio unavailable")?;
                    if let Some(key) = sample {
                        let source = Source::parse(&key)?;
                        let scopes = parse(&scope)?;
                        let path = w.candidate_path(
                            track.as_deref(),
                            (!scopes.is_empty()).then_some(scopes.as_slice()),
                            &source,
                        )?;
                        let sample =
                            fframes::media::PreloadedAudioData::decode_raw_file_stereo(None, &path)
                                .map_err(|e| format!("{e:?}"))?;
                        audio.audition(Some(&sample));
                        if let Some(b) = w.browser.as_mut()
                            && b.entries.iter().any(|e| e.source == source)
                        {
                            b.selected = Some(source.clone());
                        }
                        w.auditioning = Some(source);
                    } else {
                        audio.audition(None);
                        w.auditioning = None;
                    }
                }
            }
            ListLibraries => return Ok(w.list_libraries()),
            GetTrackRollSource { track } => {
                return Ok(json!({"track_id":track, "roll_source":w.track_roll_source(&track)?}));
            }
            SetTrackRollSource { track, source } => {
                w.set_track_roll_source(&track, source)?;
                if let Some(b) = &mut w.browser
                    && b.track.as_ref() == Some(&track)
                {
                    b.track_roll_source = Some(source);
                }
                self.needs_redraw = true;
                self.config.studio.timeline_revision += 1;
                return Ok(json!({"track_id":track, "roll_source":w.track_roll_source(&track)?}));
            }
            GetLibraryPool { track } => return w.pool_info(track.as_deref(), None),
            SearchLibrary {
                track,
                scope,
                query,
                offset,
                limit,
            } => {
                let s = parse(&scope)?;
                return w.search_pool(
                    track.as_deref(),
                    (!s.is_empty()).then_some(s.as_slice()),
                    &query,
                    offset,
                    limit,
                );
            }
            SetLibraryPool {
                track,
                scope,
                inherit,
            } => {
                if inherit && (track.is_none() || !scope.is_empty()) {
                    return Err("Inherit takes a track and no scopes".into());
                }
                w.set_pool(
                    track.as_deref(),
                    if inherit { None } else { Some(parse(&scope)?) },
                )?;
                w.refresh_browser()?;
                self.config.studio.timeline_revision += 1;
                self.needs_redraw = true;
                return w.pool_info(track.as_deref(), None);
            }
            ImportLibrarySample {
                track,
                scope,
                library,
                path,
            } => {
                let s = parse(&scope)?;
                created = Some(w.import_candidate(
                    track.as_deref(),
                    (!s.is_empty()).then_some(s.as_slice()),
                    Source { library, path },
                )?);
            }
            SetMediaTab { tab } => {
                let libraries = match tab.as_str() {
                    "project" => false,
                    "libraries" => true,
                    _ => return Err("Unknown media tab".into()),
                };
                w.select_media_tab(libraries)?;
                self.config.studio.library_search_focused = false;
                self.config.studio.file_menu = false;
                if !self.config.studio.state.media_open {
                    self.config.studio.state.media_open = true;
                    self.refresh_lane_view();
                }
            }
            SetLibraryViewport {
                scroll,
                search_focus,
            } => {
                if !self.config.studio.state.media_open || w.browser.is_none() {
                    return Err("Open Libraries first".into());
                }
                let limit = self
                    .studio_layout()
                    .map_or(0., |l| l.library_scroll_limit(w.browser.as_ref().unwrap()));
                if let Some(y) = scroll {
                    if !y.is_finite() || y < 0. {
                        return Err("Invalid library scroll".into());
                    }
                    w.browser.as_mut().unwrap().scroll = y.min(limit);
                }
                if let Some(focus) = search_focus {
                    self.config.studio.library_search_focused = focus;
                    self.media_focused = focus;
                }
            }
            SetLibraryBrowser { open, track, query } => {
                w.library_browser(open, track, query)?;
                if !self.config.studio.state.media_open {
                    self.config.studio.state.media_open = true;
                    self.refresh_lane_view();
                }
                if !open {
                    self.config.studio.library_search_focused = false;
                }
                if open {
                    self.config.studio.file_menu = false;
                }
            }

            SetRollMenu { track } => {
                if let Some(id) = track {
                    let s = &self.config.studio;
                    if !matches!(
                        s.view_mode(),
                        crate::studio::TimelineViewMode::Regions
                            | crate::studio::TimelineViewMode::Tracks
                    ) || s.file_menu
                    {
                        return Err("Open the Regions or Tracks view to show a track menu".into());
                    }
                    let row = s.row_for_track(&id).ok_or("Unknown track")?;
                    let index = s
                        .arrangement
                        .tracks
                        .iter()
                        .position(|t| t.id == id)
                        .ok_or("Unknown track")?;
                    self.select_track(row);
                    self.config.studio.roll_menu = Some(index);
                } else {
                    self.config.studio.roll_menu = None;
                }
            }
            GetProject => {}
            SetFileMenu { open } => {
                if open {
                    w.browser = None;
                }
                self.config.studio.file_menu = open || w.current.is_none();
                self.needs_redraw = true;
            }
            NewProject { folder } => {
                let song = document::new_project(&folder)?;
                w.open(song)?;
            }
            OpenProject { path } => {
                let song = document::Loaded::open(&path)?;
                w.open(song)?;
            }
            SaveProjectAs { folder } => {
                let song = document::save_as(w.song()?, &folder)?;
                w.open(song)?;
            }
            RemoveRecentProject { id } => {
                w.remove_recent(&id)?;
                #[cfg(any(target_os = "macos", windows))]
                if let Some(menu) = self.native_menu.as_mut() {
                    menu.update_recent(&w);
                }
            }
            LocateRecentProject { id, path } => w.locate_recent(&id, &path)?,
            ImportAudio { path } => created = Some(w.import(&path, None)?),
            RelinkAsset { asset_id, path } => created = Some(w.import(&path, Some(&asset_id))?),
            AddAudioTrack { name } => created = Some(w.add_track(name)?),
            PlaceRegion {
                asset_id,
                track_id,
                seconds,
            } => created = Some(w.place(&asset_id, &track_id, seconds)?),
            _ => return Err("Unknown project command".into()),
        }
        self.needs_redraw = true;
        let mut value = w.info();
        value["library_audition"] = json!(w.auditioning);
        value["media_pane"] = json!({"open":self.config.studio.state.media_open,"tab":if w.browser.is_some(){"libraries"}else{"project"},"library_scroll":w.browser.as_ref().map_or(0.,|b|b.scroll),"library_search_focused":self.config.studio.library_search_focused});
        value["library_browser"] = self.library_browser_info(&w);
        value["roll_menu_track"] = json!(
            self.config
                .studio
                .roll_menu
                .and_then(|i| self.config.studio.arrangement.tracks.get(i))
                .map(|t| &t.id)
        );
        #[cfg(feature = "audio")]
        {
            value["audio_unfilled_frames"] = json!(self.audio.map(|audio| audio.unfilled_frames()));
        }
        value["preview_generation"] = json!(self.generation);
        value["roll_preparing"] = json!(self.pending_roll.is_some());
        value["file_menu_open"] = json!(self.config.studio.file_menu);
        value["created_id"] = json!(created);
        Ok(value)
    }
    fn library_browser_info(&self, w: &crate::projects::Workspace) -> serde_json::Value {
        let mut value = json!(w.browser);
        if let Some(b) = &w.browser {
            value["track_target_label"] = json!(self.config.studio.library_track_target_label(b));
        }
        value
    }
    pub(super) fn project_menu_action(&mut self, a: MenuAction) {
        use MenuAction::*;
        use SessionCommand as C;
        let Some(host) = self.config.studio.workspace.clone() else {
            return;
        };
        let chooser = || rfd::FileDialog::new().add_filter("Project document", &["json"]);
        let dest = || {
            rfd::FileDialog::new()
                .set_title("Choose a new project folder name")
                .set_file_name("Untitled Song")
                .save_file()
        };
        let source = || {
            rfd::FileDialog::new()
                .add_filter(
                    "Audio",
                    &[
                        "wav", "wave", "bwf", "aif", "aiff", "flac", "mp3", "m4a", "ogg", "aac",
                        "mp2", "pcm",
                    ],
                )
                .pick_file()
        };
        let cmd =
            match a {
                TrackRollSource(i, source) => {
                    self.config
                        .studio
                        .arrangement
                        .tracks
                        .get(i)
                        .map(|t| C::SetTrackRollSource {
                            track: t.id.clone(),
                            source,
                        })
                }
                HeaderDice(i) | RollAll(i) | RollSelected(i) | HeaderLibraries(i)
                | HeaderRollMenu(i) => {
                    let s = &self.config.studio;
                    let Some(track) = s.arrangement.tracks.get(i) else {
                        return;
                    };
                    let id = track.id.clone();
                    let selected: Vec<_> = track
                        .regions
                        .iter()
                        .filter(|r| s.selection.contains(&r.id))
                        .map(|r| r.id.clone())
                        .collect();
                    match a {
                        HeaderLibraries(_) => Some(C::SetLibraryBrowser {
                            open: true,
                            track: Some(id),
                            query: String::new(),
                        }),
                        HeaderRollMenu(_) => Some(C::SetRollMenu { track: Some(id) }),
                        _ => {
                            let entire = matches!(a, RollAll(_))
                                || (matches!(a, HeaderDice(_)) && selected.is_empty());
                            Some(C::RollRegions {
                                track: id,
                                entire_track: entire,
                                region: if entire { vec![] } else { selected },
                            })
                        }
                    }
                }
                LibrarySearch => Some(C::SetLibraryViewport {
                    scroll: None,
                    search_focus: Some(true),
                }),
                ProjectTab | LibrariesTab => Some(C::SetMediaTab {
                    tab: if a == ProjectTab {
                        "project"
                    } else {
                        "libraries"
                    }
                    .into(),
                }),
                SongLibraries | TrackLibraries | LibraryTrackTarget => {
                    let active = || {
                        self.config
                            .studio
                            .active_arrangement_track()
                            .map(|t| t.id.clone())
                    };
                    let track = match a {
                        TrackLibraries => active(),
                        LibraryTrackTarget => host
                            .lock()
                            .unwrap()
                            .browser
                            .as_ref()
                            .and_then(|b| b.track.clone())
                            .or_else(active),
                        _ => None,
                    };
                    Some(C::SetLibraryBrowser {
                        open: true,
                        track,
                        query: host
                            .lock()
                            .unwrap()
                            .browser
                            .as_ref()
                            .map_or_else(String::new, |b| b.query.clone()),
                    })
                }
                SpliceFolder => {
                    let home = std::env::var_os("HOME")
                        .or_else(|| std::env::var_os("USERPROFILE"))
                        .map(std::path::PathBuf::from);
                    let mut d = rfd::FileDialog::new().set_title("Link Splice Download Folder");
                    if let Some(h) = home {
                        let p = h.join("Splice");
                        d = d.set_directory(if p.is_dir() { p } else { h });
                    }
                    d.pick_folder().map(|path| C::RegisterLibrary { path })
                }
                OpenLibraryFolder(_) | LibraryBreadcrumb(_) | LibraryBack
                | SetFolderIncluded(_) | LibraryPoolMenu | LibraryLayout(_) | ReplaceSongPool
                | ReplaceTrackPool | LibraryListen(_) | LibraryImport(_) | StopListen
                | InheritSongPool | ClearLibraryPool => {
                    use crate::projects::library::LibraryLayout as Layout;
                    let mut w = host.lock().unwrap();
                    let Some(b) = w.browser.as_mut() else { return };
                    match a {
                        OpenLibraryFolder(i) => b.entries.get(i).map(|v| {
                            b.selected = Some(v.source.clone());
                            C::NavigateLibraryFolder {
                                folder: Some(v.source.spec()),
                            }
                        }),
                        LibraryBreadcrumb(i) => {
                            b.breadcrumbs.get(i).map(|(s, _)| C::NavigateLibraryFolder {
                                folder: s.as_ref().map(|s| s.spec()),
                            })
                        }
                        LibraryBack => b.breadcrumbs.iter().rev().nth(1).map(|(s, _)| {
                            C::NavigateLibraryFolder {
                                folder: s.as_ref().map(|s| s.spec()),
                            }
                        }),
                        SetFolderIncluded(i) => {
                            b.entries.get(i).map(|v| C::SetPoolFolderIncluded {
                                folder: v.source.spec(),
                                track: b.track.clone(),
                                included: v.membership != Some("full"),
                            })
                        }
                        LibraryPoolMenu => Some(C::SetLibraryPoolMenu { open: !b.pool_menu }),
                        LibraryLayout(grid) => Some(C::SetLibraryLayout {
                            layout: if grid { Layout::Grid } else { Layout::List },
                        }),
                        StopListen => Some(C::AuditionLibrarySample {
                            sample: None,
                            track: None,
                            scope: vec![],
                        }),
                        LibraryListen(i) | LibraryImport(i) => b.entries.get(i).map(|v| {
                            let s = &v.source;
                            b.selected = Some(s.clone());
                            let scope = vec![s.library.clone()];
                            if matches!(a, LibraryListen(_)) {
                                C::AuditionLibrarySample {
                                    sample: Some(s.spec()),
                                    scope,
                                    track: b.track.clone(),
                                }
                            } else {
                                C::ImportLibrarySample {
                                    library: s.library.clone(),
                                    path: s.path.clone(),
                                    scope,
                                    track: b.track.clone(),
                                }
                            }
                        }),
                        ReplaceTrackPool | ReplaceSongPool => {
                            let track = if a == ReplaceTrackPool {
                                let Some(t) = b.track.clone().or_else(|| {
                                    self.config
                                        .studio
                                        .active_arrangement_track()
                                        .map(|t| t.id.clone())
                                }) else {
                                    return;
                                };
                                Some(t)
                            } else {
                                None
                            };
                            b.location.as_ref().map(|s| C::SetLibraryPool {
                                track,
                                scope: vec![s.spec()],
                                inherit: false,
                            })
                        }
                        ClearLibraryPool | InheritSongPool => Some(C::SetLibraryPool {
                            track: b.track.clone(),
                            scope: vec![],
                            inherit: a == InheritSongPool,
                        }),
                        _ => unreachable!(),
                    }
                }
                LibraryRefresh => host
                    .lock()
                    .unwrap()
                    .browser
                    .as_ref()
                    .and_then(|b| b.location.as_ref())
                    .map(|s| C::RefreshLibrary {
                        library: s.library.clone(),
                    }),
                LibraryRegister => rfd::FileDialog::new()
                    .set_title("Register or rescan an audio library")
                    .pick_folder()
                    .map(|path| C::RegisterLibrary { path }),
                Menu | Dismiss => Some(C::SetFileMenu { open: a == Menu }),
                New => dest().map(|folder| C::NewProject { folder }),
                Open => chooser().pick_file().map(|path| C::OpenProject { path }),
                SaveAs => dest().map(|folder| C::SaveProjectAs { folder }),
                AddTrack => Some(C::AddAudioTrack { name: None }),
                Import => source().map(|path| C::ImportAudio { path }),
                Recent(i) | Forget(i) => {
                    let recent = host.lock().unwrap().recents.get(i).cloned();
                    recent.and_then(|r| {
                        if matches!(a, Forget(_)) {
                            Some(C::RemoveRecentProject { id: r.id })
                        } else if r.path.is_file() {
                            Some(C::OpenProject { path: r.path })
                        } else {
                            chooser()
                                .set_title("Locate this recent project")
                                .pick_file()
                                .map(|path| C::LocateRecentProject { id: r.id, path })
                        }
                    })
                }
                #[cfg(any(target_os = "macos", windows))]
                SampleActions => {
                    let s = &self.config.studio;
                    let key = s.media_detail.as_ref().or(s.media_highlight.as_ref());
                    let available = s
                        .project_media
                        .entries(&s.arrangement)
                        .iter()
                        .any(|e| Some(&e.key) == key && !e.missing);
                    if let Some(win) = &self.window {
                        super::native_menu::NativeMenu::sample(
                            win,
                            available
                                && s.active_arrangement_track()
                                    .is_some_and(|t| !t.state.locked),
                        );
                    }
                    None
                }
                Place | Relink => {
                    let s = &self.config.studio;
                    let key = s.media_detail.as_ref().or(s.media_highlight.as_ref());
                    let w = host.lock().unwrap();
                    let id = w
                        .current
                        .as_ref()
                        .and_then(|song| song.doc.assets.iter().find(|a| Some(&a.name) == key))
                        .map(|a| a.id.clone());
                    drop(w);
                    id.and_then(|asset_id| {
                        if a == Relink {
                            source().map(|path| C::RelinkAsset { asset_id, path })
                        } else {
                            s.active_arrangement_track().map(|t| C::PlaceRegion {
                                asset_id,
                                track_id: t.id.clone(),
                                seconds: self.transport_seconds(),
                            })
                        }
                    })
                }
            };
        if let Some(cmd) = cmd {
            if let Err(e) = self.project_command(cmd) {
                self.region_save_error = Some(e.clone());
                rfd::MessageDialog::new()
                    .set_title("Project")
                    .set_description(e)
                    .show();
            }
        }
    }
}
