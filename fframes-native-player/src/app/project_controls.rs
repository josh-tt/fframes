mod roll_review;
use super::*;
use crate::projects::{MenuAction, Shared, document};
use crate::session::{Reply, SessionCommand};
use serde_json::json;
fn pick_library_folder(title: &str) -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
        use objc2_foundation::{MainThreadMarker, NSArray, NSString};
        let panel = NSOpenPanel::openPanel(MainThreadMarker::new()?);
        // Finder can present a .bundle directory as a selectable file package.
        panel.setTitle(Some(&NSString::from_str(title)));
        panel.setCanChooseFiles(true);
        #[allow(deprecated)]
        panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&[NSString::from_str(
            "bundle",
        )])));
        panel.setCanChooseDirectories(true);
        panel.setTreatsFilePackagesAsDirectories(true);
        panel.setMessage(Some(&NSString::from_str(
            "Choose a library folder, a .bundle package, or a folder inside one.",
        )));
        (panel.runModal() == NSModalResponseOK)
            .then(|| panel.URL()?.to_file_path())
            .flatten()
            .filter(|path| path.is_dir())
    }
    #[cfg(not(target_os = "macos"))]
    rfd::FileDialog::new().set_title(title).pick_folder()
}

fn confirm_library_removal(parent: &Window, name: &str) -> bool {
    rfd::MessageDialog::new().set_parent(parent).set_title(format!("Remove {name} from Libraries?"))
        .set_description("This removes the library from this computer’s catalog. Files on disk, project samples and song pool assignments are kept.")
        .set_buttons(rfd::MessageButtons::OkCancel).show() == rfd::MessageDialogResult::Ok
}

fn metadata_source_dialog(
    host: &Shared,
    parent: &Window,
    library: &str,
    source: Option<&str>,
) -> Result<Option<String>, String> {
    use rfd::{MessageButtons as B, MessageDialog as Dialog, MessageDialogResult as R};
    let mut path = None;
    let mut column = "path".to_owned();
    if source.is_none() {
        let Some(file) = rfd::FileDialog::new()
            .set_parent(parent)
            .set_title("Choose a CSV metadata source")
            .add_filter("CSV metadata", &["csv"])
            .pick_file()
        else {
            return Ok(None);
        };
        let mut cols = crate::projects::metadata_sources::headers(&file)?;
        cols.sort_by_key(|c| {
            !matches!(
                c.to_lowercase().as_str(),
                "path" | "relative_path" | "filename"
            )
        });
        let mut chosen = None;
        for col in &cols {
            let result=Dialog::new().set_parent(parent).set_title("Match CSV rows to samples")
                .set_description(format!("Use “{col}” as the file column? Use paths relative to this library, or filenames that are unique within it. Other columns become searchable metadata."))
                .set_buttons(B::YesNoCancelCustom("Use column".into(),"Next column".into(),"Cancel".into())).show();
            match result {
                R::Yes => {}
                R::Custom(ref v) if v == "Use column" => {}
                R::No => continue,
                R::Custom(ref v) if v == "Next column" => continue,
                _ => return Ok(None),
            }
            chosen = Some(col.clone());
            break;
        }
        let Some(col) = chosen else { return Ok(None) };
        column = col;
        path = Some(file);
    }
    let report = host.lock().unwrap().preview_metadata_source(
        library,
        source.unwrap_or("csv"),
        path.as_deref(),
        &column,
    )?;
    let mut text = format!(
        "{} files matched · {} with new or updated source values",
        report["matched"], report["changed"]
    );
    if report["removed_on_replace"] != 0 {
        text.push_str(&format!(
            " · {} previous source rows will be removed on replacement",
            report["removed_on_replace"]
        ));
    }
    if report["skipped"] != 0 {
        text.push_str(&format!(" · {} CSV rows skipped", report["skipped"]));
    }
    for row in report["examples"].as_array().into_iter().flatten() {
        let fields = row["fields"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| format!("{k} = {}", v.as_str().unwrap_or("")))
            .collect::<Vec<_>>()
            .join(", ");
        text.push_str(&format!(
            "\n\n{}\n{}",
            row["path"].as_str().unwrap_or(""),
            fields.chars().take(240).collect::<String>()
        ));
    }
    let dialog = Dialog::new()
        .set_parent(parent)
        .set_title("Preview additional metadata")
        .set_description(text);
    if report["fields_available"] == 0 {
        dialog.show();
        return Ok(None);
    }
    let choice = dialog
        .set_buttons(B::OkCancelCustom("Attach".into(), "Cancel".into()))
        .show();
    Ok((choice == R::Ok || choice == R::Custom("Attach".into()))
        .then(|| report["preview_id"].as_str().unwrap().to_owned()))
}

use crate::projects::RollRequest;

#[derive(Clone, PartialEq, Eq)]
struct RollTarget {
    request: RollRequest,
    headers: std::collections::BTreeSet<String>,
    selection: std::collections::BTreeSet<String>,
}
impl RollTarget {
    fn still_selected(&self, studio: &crate::studio::Studio) -> bool {
        self.selection == studio.selection && self.headers == studio.selected_track_ids()
    }
}
pub(super) struct Prediction {
    target: RollTarget,
    next: crate::projects::NextRoll,
    checked: std::time::Instant,
}

struct RollRetry {
    session: String,
    original: Vec<u8>,
    target: RollTarget,
    missing: std::sync::Arc<std::sync::OnceLock<crate::projects::roll_analysis::Need>>,
}
pub(super) struct PendingRoll {
    retry: Option<RollRetry>,
    analyzing: bool,
    repeat: Option<RollTarget>,
    worker: std::thread::JoinHandle<Result<crate::projects::PreparedRoll, String>>,
    reply: Option<std::sync::mpsc::Sender<Reply>>,
}
pub(crate) struct Resume {
    energy: Option<std::sync::Arc<serde_json::Value>>,
    session: String,
    state: crate::studio::TimelineViewState,
    sample_view: Option<Option<serde_json::Value>>,
    view: crate::studio::TimelineViewMode,
    selection: std::collections::BTreeSet<String>,
    seconds: f64,
    playing: bool,
    cycle: Option<std::ops::Range<f64>>,
    cycle_bpm: Option<f64>,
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
        command: crate::session::SessionCommand,
        reply: Option<std::sync::mpsc::Sender<Reply>>,
    ) -> Result<(), String> {
        self.start_roll_with_analysis(command, reply, None)
    }
    fn start_roll_with_analysis(
        &mut self,
        command: SessionCommand,
        reply: Option<std::sync::mpsc::Sender<Reply>>,
        task: Option<crate::projects::roll_analysis::Task>,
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
        let single = matches!(&command, SessionCommand::RollRegions { .. });
        let skip = matches!(
            &command,
            SessionCommand::RollTracks {
                skip_affected: true,
                ..
            }
        ) || (!single && reply.is_none());
        let (tracks, entire, regions) = match command {
            crate::session::SessionCommand::RollTracks { tracks, .. } => (
                crate::projects::populated_roll_tracks(
                    &self.config.studio.arrangement,
                    tracks,
                    skip,
                )?,
                true,
                vec![],
            ),
            crate::session::SessionCommand::RollRegions {
                track,
                entire_track,
                region,
            } => (vec![track], entire_track, region),
            _ => unreachable!(),
        };
        let request = if single {
            RollRequest::Single(tracks[0].clone(), entire, regions)
        } else {
            RollRequest::Group(tracks.clone(), skip)
        };
        let target = RollTarget {
            request: request.clone(),
            headers: self.config.studio.selected_track_ids(),
            selection: self.config.studio.selection.clone(),
        };
        let repeat = (!single || target.headers.len() <= 1).then(|| target.clone());
        let w = ws.lock().unwrap();
        let job = w.roll_batch()?;
        let retry = reply.is_none().then(|| RollRetry {
            session: w.session.clone(),
            original: w.current.as_ref().unwrap().bytes.clone(),
            target,
            missing: job.missing.clone(),
        });
        let prediction = self
            .next_roll
            .take()
            .filter(|p| Some(&p.target) == repeat.as_ref() && p.next.current(&w));
        drop(w);
        self.config.studio.roll_notice = None;
        self.config
            .studio
            .roll_success
            .retain(|id, _| !tracks.contains(id));
        self.config.studio.roll_in_progress = Some((tracks.clone(), std::time::Instant::now()));
        self.pending_roll = Some(PendingRoll {
            retry,
            analyzing: task.is_some(),
            repeat,
            worker: std::thread::spawn(move || {
                if let Some(task) = task {
                    task.run()?;
                }
                match prediction {
                    Some(p) => p.next.claim(job, &request),
                    None => request.prepare(job),
                }
            }),
            reply,
        });
        Ok(())
    }
    fn missing_roll_dialog(
        &mut self,
        retry: &RollRetry,
        need: &crate::projects::roll_analysis::Need,
    ) -> Result<(), String> {
        use rfd::{MessageButtons, MessageDialog, MessageDialogResult as R};
        let host = self
            .config
            .studio
            .workspace
            .clone()
            .ok_or("Project closed")?;
        let current = || {
            let w = host.lock().unwrap();
            if w.session != retry.session
                || w.current.as_ref().is_none_or(|s| s.bytes != retry.original)
            {
                return Err("Project changed. Roll again.".to_string());
            }
            Ok(w)
        };
        if !retry.target.still_selected(&self.config.studio) {
            return Err("Selection changed. Roll again.".into());
        }
        let name = current()?
            .song()?
            .doc
            .assets
            .iter()
            .find(|a| a.id == need.asset)
            .ok_or("Asset changed")?
            .name
            .clone();
        let filter = need.filter.label();
        let choice=MessageDialog::new().set_parent(self.window.as_deref().ok_or("No project window")?)
            .set_title(format!("{filter} analysis unavailable"))
            .set_description(format!("Analyze “{name}” locally and retry Roll? Disabling {filter} only changes this track’s settings."))
            .set_buttons(MessageButtons::YesNoCancelCustom("Analyze Sample".into(),"Disable Filter".into(),"Cancel".into())).show();
        if choice == R::Yes || choice == R::Custom("Analyze Sample".into()) {
            let task = current()?.roll_task(&need.asset, need.filter)?;
            let RollRequest::Single(track, entire, regions) = &retry.target.request else {
                return Err("Expected a single Roll".into());
            };
            let command = SessionCommand::RollRegions {
                track: track.clone(),
                entire_track: *entire,
                region: regions.clone(),
            };
            self.start_roll_with_analysis(command, None, Some(task))?;
        } else if choice == R::No || choice == R::Custom("Disable Filter".into()) {
            drop(current()?);
            self.project_command(SessionCommand::SetTrackRollState {
                tracks: vec![need.track.clone()],
                change: crate::projects::library::RollChange::Filter {
                    filter: need.filter,
                    enabled: false,
                },
            })?;
        }
        Ok(())
    }
    // Review the exact staged results. Accepting never makes a second random draw.
    fn review_roll(
        &mut self,
        retry: &RollRetry,
        report: &serde_json::Value,
    ) -> Result<bool, String> {
        let Some(skipped) = report["skipped"].as_array().filter(|a| !a.is_empty()) else {
            return Ok(true);
        };
        if !retry.target.still_selected(&self.config.studio) {
            return Err("Selection changed. Roll again.".into());
        }
        let count = report["tracks"].as_array().map_or(0, Vec::len);
        let need = retry.missing.get();
        let sample = if let Some(n) = need {
            let w = self
                .config
                .studio
                .workspace
                .as_ref()
                .ok_or("Project closed")?
                .lock()
                .unwrap();
            Some(
                w.song()?
                    .doc
                    .assets
                    .iter()
                    .find(|a| a.id == n.asset)
                    .ok_or("Asset changed")?
                    .name
                    .clone(),
            )
        } else {
            None
        };
        match roll_review::show(
            self.window.as_deref().ok_or("No project window")?,
            count,
            skipped,
            sample.as_deref(),
        ) {
            roll_review::Choice::Roll => return Ok(true),
            roll_review::Choice::Cancel => return Ok(false),
            roll_review::Choice::Analyze => {}
        }
        if let Some(n) = need {
            let task = {
                let w = self
                    .config
                    .studio
                    .workspace
                    .as_ref()
                    .ok_or("Project closed")?
                    .lock()
                    .unwrap();
                if w.session != retry.session || w.song()?.bytes != retry.original {
                    return Err("Project changed. Roll again.".into());
                }
                w.roll_task(&n.asset, n.filter)?
            };
            self.start_roll_with_analysis(
                SessionCommand::RollTracks {
                    tracks: match &retry.target.request {
                        RollRequest::Group(ids, _) => ids.clone(),
                        _ => return Err("Missing Roll selection".into()),
                    },
                    skip_affected: false,
                },
                None,
                Some(task),
            )?;
        }
        Ok(false)
    }
    pub(super) fn finish_ready_roll(&mut self) {
        // Never redraw or wake the player just to service a speculative result.
        if let Some(p) = &mut self.next_roll
            && p.checked.elapsed() >= std::time::Duration::from_millis(250)
        {
            p.checked = std::time::Instant::now();
            let studio = &self.config.studio;
            if !p.target.still_selected(studio)
                || studio
                    .workspace
                    .as_ref()
                    .is_none_or(|host| host.try_lock().is_ok_and(|w| !p.next.current(&w)))
            {
                self.next_roll = None;
            }
        }
        if !self
            .pending_roll
            .as_ref()
            .is_some_and(|r| r.worker.is_finished())
        {
            return;
        }
        let pending = self.pending_roll.take().unwrap();
        self.config.studio.roll_in_progress = None;
        let result = (|| {
            let prepared = pending.worker.join().map_err(|_| "Roll worker stopped")??;
            if pending.analyzing
                && pending
                    .retry
                    .as_ref()
                    .is_some_and(|r| !r.target.still_selected(&self.config.studio))
            {
                return Err("Selection changed during analysis. Roll again.".into());
            }
            if let Some(retry) = pending
                .retry
                .as_ref()
                .filter(|r| matches!(r.target.request, RollRequest::Group(..)))
                && !self.review_roll(retry, prepared.report())?
            {
                return Ok(serde_json::Value::Null);
            }
            let host = self
                .config
                .studio
                .workspace
                .clone()
                .ok_or("Project closed")?;
            let mut ws = host.lock().unwrap();
            let result = ws.finish_roll(prepared)?;
            if result["changes"].as_array().is_some_and(Vec::is_empty) {
                return Ok(result);
            }
            self.install_source_swap(&ws)?;
            // Snapshot the newly installed sources, never the pre-Roll reference.
            if let Some(target) = pending
                .repeat
                .filter(|t| t.still_selected(&self.config.studio))
                && let Ok(job) = ws.roll_batch()
                && let Some(next) =
                    crate::projects::NextRoll::start(job, target.request.clone(), &result)
            {
                self.next_roll = Some(Prediction {
                    target,
                    next,
                    checked: std::time::Instant::now(),
                });
            }
            Ok(result)
        })();
        if result.is_err()
            && let Some(retry) = pending.retry
            && matches!(retry.target.request, RollRequest::Single(..))
            && let Some(need) = retry.missing.get()
        {
            self.region_save_error = self.missing_roll_dialog(&retry, need).err();
            self.config.studio.roll_notice = self
                .region_save_error
                .clone()
                .map(|s| (s, std::time::Instant::now()));
            self.needs_redraw = true;
            return;
        }
        if let Ok(value) = &result {
            let now = std::time::Instant::now();
            for row in value["tracks"]
                .as_array()
                .into_iter()
                .flatten()
                .chain(std::iter::once(value))
            {
                if let Some(id) = row["track_id"].as_str() {
                    self.config.studio.roll_success.insert(id.into(), now);
                }
            }
        }
        self.region_save_error = result.as_ref().err().cloned();
        self.config.studio.roll_notice = self
            .region_save_error
            .clone()
            .map(|message| (message, std::time::Instant::now()));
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
        let query = std::mem::take(&mut studio.project_media.query);
        studio.project_media = crate::studio::ProjectMedia::from_provider(self.config.media);
        studio.project_media.query = query;
        for a in &song.doc.assets {
            studio.project_media.declare(&a.name, &a.id);
        }
        studio.project_media.retain_declared();
        studio.install_edit(project, self.config.media);
        self.needs_redraw = true;
        Ok(())
    }
    pub(crate) fn capture_workspace(&self, session: String) -> Resume {
        let s = &self.config.studio;
        Resume {
            energy: s.energy_snapshot(),
            session,
            state: s.state.clone(),
            sample_view: s.sample_stage.open.then(|| s.sample_stage.input.clone()),
            view: s.view_mode(),
            selection: s.selection.clone(),
            seconds: self.transport_seconds(),
            playing: self.clock.is_playing(),
            cycle: s.cycle_range.clone(),
            cycle_bpm: s.arrangement.music.filter(|_| s.cycle_beats).map(|g| g.bpm),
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
            s.state.library_width = ws.library_width();
            s.file_menu = ws.current.is_none();
            if let Some(song) = &ws.current {
                for a in &song.doc.assets {
                    s.project_media.declare(&a.name, &a.id);
                }
                s.project_media.retain_declared();
                if let Some(r) = resume.filter(|r| r.session == ws.session) {
                    s.state = r.state;
                    if let Some(report) = r.energy {
                        s.restore_energy_snapshot(report);
                    }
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
                    s.cycle_beats = r.cycle_bpm.is_some();
                    let scale = r
                        .cycle_bpm
                        .zip(s.arrangement.music)
                        .map_or(1., |(bpm, g)| bpm / g.bpm);
                    s.cycle_range = r.cycle.and_then(|v| {
                        let v = v.start * scale..v.end * scale;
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
                    if let Some(input) = r.sample_view {
                        s.sample_stage.show(input);
                    }
                    seek = Some((r.seconds.min(s.duration_seconds()), r.playing));
                } else {
                    // Only fresh song windows start in Strings. Preserve the user's
                    // view on edit reloads and the picture in standalone video previews.
                    s.state.overview_style = crate::session::OverviewStyle::Strings;
                    s.state.mix_visualizer = cfg!(feature = "audio");
                    s.state.string_style = true;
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
        let requested = w.as_ref().map(|ws| {
            let mut ws = ws.lock().unwrap();
            (
                ws.restored_track_selection.take(),
                ws.restored_region_selection.take(),
            )
        });
        s.workspace = w;
        if s.state.energy_visible {
            s.invalidate_energy();
        }
        // A structural edit can request new copies to be selected after the old view resumes.
        if let Some((track, regions)) = requested {
            if let Some(ids) = track {
                let _ = self.select_tracks(&ids);
            }
            if let Some(ids) = regions {
                self.config.studio.set_region_selection(ids);
            }
        }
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
                GetAgentSettings
                    | GetAgentChat
                    | SearchRegionsBySampleName { .. }
                    | GetAgentActivity { .. }
                    | ListAgentTurnRegions { .. }
                    | SearchAgentLibraryFolders { .. }
                    | GetProject
                    | CleanUpProject { confirm: None }
                    | GetLibrarySampleMetadata { .. }
                    | FindLibraryMatches { .. }
                    | GetLibraryMatches { .. }
                    | GetAudioProcessing { .. }
                    | GetSemanticLibrary
                    | GetCorpusJob { .. }
                    | ListAudioPlugins { .. }
                    | InspectAudioPlugin { .. }
                    | GetPluginClip { .. }
                    | GetLibraryAnalysisCapabilities
                    | AnalyzeEnergyMap { .. }
                    | AnalyzeMix { .. }
                    | AnalyzeRhythmGrid { .. }
                    | AnalyzeHarmony { .. }
                    | GetLibrarySampleAnalysis { .. }
                    | ListLibraries
                    | GetLibraryBrowser
                    | GetLibraryPool { .. }
                    | GetRollAnalysis
                    | GetTrackRollSource { .. }
                    | SearchLibrary { .. }
                    | GetTrackStringInfo { .. }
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
    pub(super) fn present_library_request(&mut self) {
        let Some(host) = self.config.studio.workspace.clone() else {
            return;
        };
        let Some(req) = host.lock().unwrap().library_dialog.take() else {
            return;
        };
        let result = (|| -> Result<Option<serde_json::Value>, String> {
            use crate::projects::LibraryAction::*;
            use SessionCommand as C;
            let parent = self.window.as_deref().ok_or("No project window")?;
            let lib = req.library.unwrap_or_default();
            let name = if req.action == Register {
                String::new()
            } else {
                host.lock().unwrap().catalog.get(&lib)?.name.clone()
            };
            let cmd = match req.action {
                Register => pick_library_folder("Register or rescan an audio library")
                    .map(|path| C::RegisterLibrary { path }),
                Locate => pick_library_folder(&format!("Locate folder for {name}"))
                    .map(|path| C::RelocateLibrary { library: lib, path }),
                Remove => confirm_library_removal(parent, &name)
                    .then_some(C::RemoveLibrary { library: lib }),
                Metadata => metadata_source_dialog(
                    &host,
                    parent,
                    &lib,
                    req.source.as_deref().filter(|s| *s != "csv"),
                )?
                .map(|preview_id| C::AttachMetadataSource {
                    library: lib,
                    preview_id,
                }),
            };
            cmd.map(|c| self.project_command(c)).transpose()
        })();
        let mut w = host.lock().unwrap();
        let status = &mut w.library_dialog_status;
        match result {
            Ok(Some(value)) => {
                status["state"] = json!(if matches!(
                    req.action,
                    crate::projects::LibraryAction::Locate
                        | crate::projects::LibraryAction::Register
                ) {
                    "scan_requested"
                } else {
                    "completed"
                });
                if let Some(id) = value["created_id"].as_str() {
                    status["library_id"] = json!(id);
                }
            }
            Ok(None) => status["state"] = json!("cancelled"),
            Err(e) => {
                status["state"] = json!("failed");
                drop(w);
                rfd::MessageDialog::new()
                    .set_title("Library action failed")
                    .set_description(e)
                    .show();
            }
        }
        self.needs_redraw = true;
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
        let mut created_tracks = Vec::new();
        use crate::projects::library::{Source, parse};
        match cmd {
            AnalyzeHarmony { request } => {
                let s = &mut self.config.studio;
                let a: serde_json::Value = match request.as_str() {
                    "status" | "cancel" => json!({"op":request}),
                    _ => serde_json::from_str(&request).map_err(|e| e.to_string())?,
                };
                match a["op"].as_str() {
                    Some("cancel") => {
                        s.harmony.reset();
                        s.harmony.failure("Cancelled".into(), s.timeline_revision)
                    }
                    Some("status") => {}
                    None => s.request_harmony(&w, a.clone())?,
                    _ => return Err("Unknown harmonic operation".into()),
                }
                self.needs_redraw = true;
                return s.harmony.page(&a);
            }
            AnalyzeEnergyMap { .. } | AnalyzeMix { .. } | AnalyzeRhythmGrid { .. } => {
                use crate::projects::{measurements::Snapshot, rhythm::Input};
                let s = &mut self.config.studio;
                let (kind, request) = match cmd {
                    AnalyzeEnergyMap { request } => ("energy", request.unwrap_or("{}".into())),
                    AnalyzeMix { request } => ("mix", request.unwrap_or("{}".into())),
                    AnalyzeRhythmGrid { request } => ("rhythm", request),
                    _ => unreachable!(),
                };
                if request == "status" || request == "cancel" || request == "show" {
                    if s.report.state["kind"] != kind {
                        return Err("No matching analysis".into());
                    }
                    if request == "cancel" {
                        s.report.cancel()
                    } else if kind != "energy"
                        && request == "show"
                        && s.report.state["status"] != "cancelled"
                    {
                        s.report.show = true
                    }
                    self.needs_redraw = true;
                    return Ok(s.report.state.clone());
                }
                let args = serde_json::from_str(&request)
                    .map_err(|e| format!("Invalid analysis request: {e}"))?;
                let loaded = w.song()?;
                let snap = Snapshot {
                    song: s.arrangement.clone(),
                    bank: loaded.media.clone(),
                    duration: s.duration_seconds(),
                    cycle: s.cycle_range.clone(),
                    staged: Default::default(),
                };
                if kind == "energy" {
                    return s
                        .report
                        .start(kind, move |stop| snap.energy(args, stop, false));
                }
                if kind == "mix" {
                    return s.report.start(kind, move |stop| snap.mix(args, stop));
                }
                let input = Input::prepare(
                    serde_json::from_value(args).map_err(|e| e.to_string())?,
                    &w,
                    &loaded.doc,
                    &w.catalog,
                )?;
                return s.report.start(kind, move |stop| input.run(&snap, stop));
            }
            cmd @ (RollRegions { .. } | RollTracks { .. }) => {
                drop(w);
                self.start_roll(cmd, None)?;
                return Ok(json!({"preparing":true}));
            }
            FindLibraryMatches { query } => {
                return w.start_match(
                    serde_json::from_str(&query).map_err(|e| format!("Invalid search: {e}"))?,
                    false,
                );
            }
            SetLibraryInspectionDetail { request } => {
                if let Some(r) = request {
                    w.request_detail(
                        serde_json::from_str(&r)
                            .map_err(|e| format!("Invalid detail request: {e}"))?,
                    )?
                } else {
                    w.detail.stop();
                    let state = w.detail.state.clone();
                    if let Some(b) = &mut w.browser
                        && !b.inspection.is_null()
                    {
                        b.inspection["detail"] = state;
                    }
                }
                self.needs_redraw = true;
                return Ok(self.library_browser_info(&w));
            }
            SetLibraryInspection {
                source,
                region,
                slice,
                slice_set,
            } => {
                let from_region = region.is_some();
                let opened = from_region || source.is_some();
                w.inspect_source(
                    source,
                    region,
                    slice,
                    slice_set
                        .map(|s| serde_json::from_str(&s))
                        .transpose()
                        .map_err(|e| e.to_string())?
                        .unwrap_or_default(),
                )?;
                if opened {
                    self.config.studio.sample_stage.show(if from_region {
                        None
                    } else {
                        w.sample_editor().map(|b| b.processing_input.clone())
                    });
                }
                self.config.studio.state.media_open = true;
                self.config.studio.roll_menu = None;
                self.needs_redraw = true;
                return Ok(self.library_browser_info(&w));
            }
            AuditionLibraryInspection { playing } => {
                #[cfg(not(feature = "audio"))]
                return Err("Audio unavailable".into());
                #[cfg(feature = "audio")]
                {
                    let audio = self.audition_output.ok_or("Audio unavailable")?;
                    if playing {
                        let v = &w.browser.as_ref().ok_or("Open Libraries")?.inspection;
                        let s = Source::parse(v["source"].as_str().ok_or("Inspect a file first")?)?;
                        if v["status"] != "ready" {
                            return Err("Current analysis required for audition".into());
                        }
                        let l = w.catalog.get(&s.library)?;
                        let path = w.catalog.indexed_path(&s)?;
                        if json!(crate::projects::inspection_stamp(&path)) != v["source_stamp"]
                            || l.file_stamps.as_ref().and_then(|m| m.get(&s.path)).copied()
                                != crate::projects::inspection_stamp(&path)
                        {
                            return Err("Refresh the changed library source".into());
                        }
                        let buf = crate::projects::matching::preview(&[(
                            path,
                            v["start"].as_f64().ok_or("Missing start")?,
                            v["end"].as_f64().ok_or("Missing end")?,
                            s.clone(),
                        )])?;
                        audio.audition(Some(&buf));
                        w.auditioning_default_slice = if v["slice_set"]["detector"] == "onset" {
                            v["slice"].as_u64().map(|i| i as usize)
                        } else {
                            None
                        };
                        w.auditioning = Some(s);
                    } else {
                        audio.audition(None);
                        w.auditioning_default_slice = None;
                        w.auditioning = None
                    }
                    w.match_audition = serde_json::Value::Null;
                    self.needs_redraw = true;
                    return Ok(json!({"auditioning":w.auditioning}));
                }
            }
            SetLibraryRhythmTiming {
                source,
                bpm,
                origin,
            } => {
                let s = Source::parse(&source)?;
                let timing = w.set_rhythm_timing(&s, bpm, origin)?;
                self.needs_redraw = true;
                return Ok(timing);
            }
            GetLibraryMatches { id } => return w.match_status(&id),
            CancelLibraryMatches { id } => {
                w.matches.cancel(&id)?;
                return w.match_status(&id);
            }
            SelectLibraryMatchResult { id, index } => {
                w.refresh_match();
                let b = w.browser.as_mut().ok_or("Open Libraries first")?;
                if b.match_search["id"] != id || b.match_search["results"].get(index).is_none() {
                    return Err("Result unavailable in the visible search".into());
                }
                b.match_selected = Some(index);
                self.needs_redraw = true;
                return Ok(json!({"id":id,"index":index}));
            }
            SetLibraryMatchSearch { query } => {
                if let Some(q) = query {
                    let v = w.start_match(
                        serde_json::from_str(&q).map_err(|e| format!("Invalid search: {e}"))?,
                        true,
                    )?;
                    self.config.studio.state.media_open = true;
                    self.config.studio.library_search_focused = false;
                    self.config.studio.roll_menu = None;
                    self.needs_redraw = true;
                    return Ok(v);
                }
                if let Some(id) = w
                    .browser
                    .as_ref()
                    .and_then(|b| b.match_search["id"].as_str())
                {
                    let _ = w.matches.cancel(id);
                }
                if let Some(b) = w.browser.as_mut() {
                    b.match_search = serde_json::Value::Null;
                    b.match_selected = None;
                    b.scroll = b.match_saved_scroll
                }
                self.needs_redraw = true;
            }
            AuditionLibraryMatch { id, mode, result } => {
                #[cfg(not(feature = "audio"))]
                return Err("Audio unavailable".into());
                #[cfg(feature = "audio")]
                {
                    let audio = self.audition_output.ok_or("Audio unavailable")?;
                    if mode == "stop" {
                        audio.audition(None);
                        w.auditioning_default_slice = None;
                        w.auditioning = None;
                        w.match_audition = serde_json::Value::Null;
                    } else {
                        let agent = w.agent_matches.status(&id).ok();
                        let is_agent = agent.is_some();
                        let v = if let Some(v) = agent {
                            v
                        } else {
                            w.match_status(&id)?
                        };
                        if v["status"] != "complete" {
                            return Err("Search is not complete".into());
                        }
                        let reference = &v["reference"];
                        let ix = result.or_else(|| {
                            w.browser
                                .as_ref()
                                .filter(|b| b.match_search["id"] == id)
                                .and_then(|b| b.match_selected)
                        });
                        let candidate =
                            ix.and_then(|i| v["results"].get(i)).map(|r| &r["interval"]);
                        let inputs = match mode.as_str() {
                            "reference" => vec![reference],
                            "candidate" => vec![candidate.ok_or("Select one result")?],
                            "together" | "aligned" => {
                                vec![reference, candidate.ok_or("Select one result")?]
                            }
                            _ => return Err("Unknown audition mode".into()),
                        };
                        let query: crate::projects::matching::Query =
                            serde_json::from_value(v["query"].clone())
                                .map_err(|e| e.to_string())?;
                        let mut ranges = vec![];
                        for val in inputs {
                            let s: Source = serde_json::from_value(val["source"].clone())
                                .map_err(|e| e.to_string())?;
                            let l = w.catalog.get(&s.library)?;
                            let is_ref = std::ptr::eq(val, reference);
                            let stamp = if is_ref {
                                &v["reference_stamp"]
                            } else {
                                &v["results"][ix.unwrap()]["source_stamp"]
                            };
                            let scopes = if is_ref || query.all_libraries || is_agent {
                                Some(vec![Source {
                                    library: l.id.clone(),
                                    path: String::new(),
                                }])
                            } else {
                                query
                                    .scope
                                    .as_deref()
                                    .map(Source::parse)
                                    .transpose()?
                                    .map(|s| vec![s])
                            };
                            let path = w.candidate_path(
                                if is_ref { None } else { query.track.as_deref() },
                                scopes.as_deref(),
                                &s,
                            )?;
                            if !w.match_stamp_current(&s, &path, stamp.as_str().unwrap_or("")) {
                                return Err(
                                    "Sample changed since search. Refresh before audition.".into(),
                                );
                            }
                            ranges.push((
                                path,
                                val["start"].as_f64().ok_or("Invalid start")?,
                                val["end"].as_f64().ok_or("Invalid end")?,
                                s,
                            ));
                        }
                        let mut pitch = 0.;
                        let buffer = if mode == "aligned" {
                            let r = &v["results"][ix.unwrap()];
                            pitch = r["pitch_change_semitones"]
                                .as_f64()
                                .ok_or("Select a rhythm match")?;
                            crate::projects::matching::aligned(
                                &ranges,
                                r["aligned_rate"].as_f64().ok_or("No tempo")?,
                                [
                                    reference["rhythm"]["origin"].as_f64().unwrap_or(0.),
                                    r["interval"]["rhythm"]["origin"].as_f64().unwrap_or(0.),
                                ],
                            )?
                        } else {
                            crate::projects::matching::preview(&ranges)?
                        };
                        audio.audition(Some(&buffer));
                        w.auditioning_default_slice = None;
                        w.auditioning = Some(ranges[0].3.clone());
                        w.match_audition =
                            json!({"id":id,"mode":mode,"result":ix,"pitch_change_semitones":pitch});
                        if let Some(b) = &mut w.browser
                            && b.match_search["id"] == id
                            && ix.is_some()
                        {
                            b.match_selected = ix;
                        }
                    }
                    self.needs_redraw = true;
                    return Ok(json!({"audition":w.match_audition}));
                }
            }
            ShowAudioProcessingResult { id } => {
                let state = w.processing.status(&id)?;
                if !matches!(state["status"].as_str(), Some("ready" | "running")) {
                    return Err("This preview is no longer available".into());
                }
                w.select_editor()?;
                let b = w.browser.as_mut().unwrap();
                b.processing_open = true;
                b.missing_take_plugins.clear();
                b.processing_input = state["input"].clone();
                b.processing_other = serde_json::Value::Null;
                b.plugin_info = serde_json::Value::Null;
                b.plugin_draft = serde_json::Value::Null;
                b.plugin_candidates = None;
                b.inspection = serde_json::Value::Null;
                b.source_label = state["result"]["plugin"]["name"]
                    .as_str()
                    .or(state["method"].as_str())
                    .unwrap_or("Audio preview")
                    .to_owned();
                b.processing_state = state;
                b.scroll = 0.;
                self.config
                    .studio
                    .sample_stage
                    .show(Some(b.processing_input.clone()));
                self.needs_redraw = true;
                return Ok(self.library_browser_info(&w));
            }
            SetAudioProcessingBrowser { open, input, other } => {
                let parse = |s: &str| {
                    serde_json::from_str::<crate::projects::processing::Input>(s)
                        .map_err(|e| e.to_string())
                };
                let a = input.as_deref().map(parse).transpose()?;
                let second = other.as_deref().map(parse).transpose()?;
                if !open {
                    let libraries = w.left_browser().is_some();
                    self.config.studio.sample_stage = Default::default();
                    w.select_media_tab(libraries)?;
                    self.needs_redraw = true;
                    return Ok(self.library_browser_info(&w));
                }
                let source = a
                    .as_ref()
                    .map(|i| {
                        w.editor_source_label(i)
                            .map(|label| (label, w.missing_take_plugins(i)))
                    })
                    .transpose()?;
                w.select_editor()?;
                let b = w.browser.as_mut().unwrap();
                b.processing_open = open;
                if let Some(i) = a {
                    (b.source_label, b.missing_take_plugins) = source.unwrap();
                    if b.inspection["source"] != json!(i.library)
                        || b.inspection["start"] != json!(i.start)
                        || b.inspection["end"] != json!(i.end)
                    {
                        b.inspection = serde_json::Value::Null;
                    }
                    if b.processing_input != json!(i) {
                        b.plugin_draft = serde_json::Value::Null;
                        b.plugin_info = serde_json::Value::Null;
                        b.plugin_candidates = None;
                    }
                    b.processing_input = json!(i);
                    self.config
                        .studio
                        .sample_stage
                        .show(Some(b.processing_input.clone()));
                    b.processing_other = json!(second)
                } else if let Some(i) = second {
                    b.processing_other = json!(i)
                }
                b.scroll = 0.;
                self.config
                    .studio
                    .sample_stage
                    .show(Some(b.processing_input.clone()));
                self.needs_redraw = true;
                return Ok(self.library_browser_info(&w));
            }
            ListAudioPlugins { query } => {
                return Ok(crate::projects::processing::plugins::list(
                    &query.unwrap_or_default(),
                ));
            }
            InspectAudioPlugin { plugin } => {
                return crate::projects::processing::plugins::inspect(&plugin);
            }
            GetPluginClip { asset } => return w.plugin_clip(&asset),
            RemoveSamplePlugin { slot } => {
                let result = w.remove_sample_plugin(slot)?;
                self.config.studio.sample_stage.focus = None;
                self.needs_redraw = true;
                return Ok(result);
            }
            SetPluginAutomation { points, stage } => {
                w.select_editor()?;
                let b = w.browser.as_mut().ok_or("Open Sample Editor")?;
                crate::projects::processing::plugins::set_points(
                    &mut b.plugin_draft,
                    stage,
                    &points,
                )?;
                self.needs_redraw = true;
                return Ok(self.library_browser_info(&w));
            }
            SetPluginInterpolation {
                parameter,
                mode,
                stage,
                asset,
            } => {
                use crate::projects::processing::plugins;
                if let Some(id) = asset.filter(|id| {
                    w.sample_editor()
                        .is_none_or(|b| b.plugin_draft["base"]["from_asset"].as_str() != Some(id))
                }) {
                    let mut draft = w.plugin_clip(&id)?["recipe"].clone();
                    plugins::set_lane_mode(&mut draft, stage, &parameter, &mode)?;
                    let info =
                        plugins::inspect(draft["plugin"].as_str().ok_or("Missing plug-in")?)?;
                    let input = json!({"asset":id});
                    let label = w.editor_source_label(
                        &serde_json::from_value(input.clone()).map_err(|e| e.to_string())?,
                    )?;
                    draft["base"] = json!({"from_asset":id});
                    w.select_editor()?;
                    let b = w.browser.as_mut().unwrap();
                    b.processing_input = input.clone();
                    b.missing_take_plugins.clear();
                    b.inspection = serde_json::Value::Null;
                    b.source_label = label;
                    b.processing_state = serde_json::Value::Null;
                    b.processing_open = true;
                    b.plugin_candidates = None;
                    b.plugin_draft = draft;
                    b.plugin_info = info;
                    b.scroll = 0.;
                    self.config.studio.sample_stage.show(Some(input));
                } else {
                    w.select_editor()?;
                    let b = w.browser.as_mut().unwrap();
                    plugins::set_lane_mode(&mut b.plugin_draft, stage, &parameter, &mode)?;
                    b.processing_open = true;
                }
                self.config.studio.state.media_open = true;
                self.needs_redraw = true;
                return Ok(self.library_browser_info(&w));
            }
            RenderAudioPlugin { request } => {
                let v = w.start_plugin_preview(
                    serde_json::from_str(&request)
                        .map_err(|e| format!("Invalid plug-in recipe: {e}"))?,
                )?;
                self.needs_redraw = true;
                return Ok(v);
            }
            RunAudioProcessing { request } => {
                let q = serde_json::from_str(&request)
                    .map_err(|e| format!("Invalid audio request: {e}"))?;
                let s = w.start_processing(q)?;
                if let Some(b) = &mut w.browser {
                    b.processing_state = s.clone()
                }
                self.needs_redraw = true;
                return Ok(s);
            }
            GetAudioProcessing { id } => {
                if let Some(i) = id {
                    return w.processing.status(&i);
                }
                return Ok(w.processing.info());
            }
            CancelAudioProcessing { id } => {
                w.processing.cancel(&id)?;
                return Ok(w.processing.info());
            }
            AuditionAudioProcessing { id, output } => {
                if w.processing.state["id"] != id {
                    w.processing.output(&id)?;
                }
                #[cfg(not(feature = "audio"))]
                return Err("Audio unavailable".into());
                #[cfg(feature = "audio")]
                {
                    let player = self.audition_output.ok_or("Audio unavailable")?;
                    if let Some(i) = output {
                        let path = w.processing.output(&id)?.path(i)?;
                        let pcm =
                            fframes::media::PreloadedAudioData::decode_raw_file_stereo(None, &path)
                                .map_err(|e| format!("{e:?}"))?;
                        player.audition(Some(&pcm));
                    } else {
                        player.audition(None)
                    }
                    self.needs_redraw = true;
                    return w.processing.record_audition(&id, output);
                }
            }
            ApplyAudioProcessing { id, request } => {
                let action = serde_json::from_str(&request)
                    .map_err(|e| format!("Invalid apply action: {e}"))?;
                let action = w.processing.output(&id)?.parse_apply(action)?;
                let v = w.apply_audio(&id, action)?;
                self.needs_redraw = true;
                return Ok(v);
            }
            GetSemanticLibrary => {
                let mut v = w.semantic.status();
                v["harmonic"] = w.harmonic.status();
                v["tags"] = w.derived.status();
                v["indexing"] = w.indexing_status();
                return Ok(v);
            }
            SemanticLibrary { request } => {
                let mut req: serde_json::Value =
                    serde_json::from_str(&request).map_err(|e| e.to_string())?;
                if req["action"] == "retry_failed" {
                    return w.retry_library_failed(
                        req["library"].as_str().ok_or("Missing library")?,
                        req["group"].as_str().ok_or("Missing group")?,
                    );
                }
                if req["action"] == "harmonic" {
                    let v = w.harmonic_action(&req)?;
                    w.refresh_browser()?;
                    self.config.studio.harmony.reset();
                    self.needs_redraw = true;
                    return Ok(v);
                }
                if req["action"] == "indexing" {
                    let group =
                        serde_json::from_value(req["group"].clone()).map_err(|e| e.to_string())?;
                    let op =
                        serde_json::from_value(req["op"].clone()).map_err(|e| e.to_string())?;
                    let id = match req.get("library") {
                        None | Some(serde_json::Value::Null) => None,
                        Some(v) => Some(v.as_str().ok_or("Expected library ID")?),
                    };
                    let status = w.scoped_indexing(id, group, op)?;
                    self.needs_redraw = true;
                    return Ok(status);
                }
                if req["action"] == "tags" {
                    req.as_object_mut().unwrap().remove("action");
                    let op = serde_json::from_value(req).map_err(|e| e.to_string())?;
                    let (p, c, play) = (
                        w.prefs.clone(),
                        w.catalog.clone(),
                        w.semantic.playback.clone(),
                    );
                    return w.derived.start(p, c, play, op);
                }
                let action = serde_json::from_str(&request)
                    .map_err(|e| format!("Invalid semantic operation: {e}"))?;
                let prefs = w.prefs.clone();
                let catalog = w.catalog.clone();
                return w.semantic.start(prefs, catalog, action);
            }
            RunCorpusOperation { request } => {
                let op = serde_json::from_str(&request)
                    .map_err(|e| format!("Invalid corpus operation: {e}"))?;
                let prefs = w.prefs.clone();
                let c = w.catalog.clone();
                let state = w.corpus.submit(prefs, c, op)?;
                if let Some(b) = &mut w.browser {
                    b.corpus_state = state.clone();
                }
                self.needs_redraw = true;
                return Ok(state);
            }
            GetCorpusJob { id } => {
                if id.is_some_and(|i| w.corpus.state["id"] != i) {
                    return Err("Unknown corpus job".into());
                }
                return Ok(w.corpus.state.clone());
            }
            CancelCorpusJob { id } => {
                w.corpus.cancel(&id)?;
                return Ok(w.corpus.state.clone());
            }
            SetCorpusBrowser { open } => {
                w.select_media_tab(true)?;
                let state = w.corpus.state.clone();
                let b = w.browser.as_mut().unwrap();
                b.corpus_open = open;
                b.corpus_state = state;
                b.scroll = 0.;
                self.config.studio.state.media_open = true;
                self.needs_redraw = true;
                return Ok(self.library_browser_info(&w));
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
                return w.library_analysis_view(&Source { library, path }, slice, summary_only);
            }
            GetLibrarySampleMetadata { library, path } => {
                return w.library_sample_metadata(&Source { library, path });
            }
            DetectMetadataSources { library } => return w.detect_metadata_sources(&library),
            PreviewMetadataSource {
                library,
                source,
                csv,
                column,
            } => return w.preview_metadata_source(&library, &source, csv.as_deref(), &column),
            AttachMetadataSource {
                library,
                preview_id,
            } => return w.attach_metadata_source(&library, &preview_id),
            RelocateLibrary { library, path } => {
                created = Some(w.relocate_library(&library, &path)?)
            }
            RemoveLibrary { library } => w.remove_library(&library)?,
            RefreshLibrary { library } => {
                created = Some(w.refresh_library(&library)?);
            }
            RequestLibraryAction {
                action,
                library,
                source,
            } => return w.request_library_action(action, library, source),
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
                if b.editor
                    || b.corpus_open
                    || !b.match_search.is_null()
                    || !b.inspection.is_null()
                    || !self.config.studio.state.media_open
                {
                    return Err("Open the Libraries list first".into());
                }
                b.metadata_choices = None;
                b.show_pool_menu(open);
                #[cfg(any(target_os = "macos", windows))]
                {
                    self.pool_popup_pending = open;
                }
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
                slice,
                track,
                scope,
            } => {
                #[cfg(not(feature = "audio"))]
                return Err("Audio unavailable".into());
                #[cfg(feature = "audio")]
                {
                    if sample.is_none() && slice.is_some() {
                        return Err("Choose a sample for interval audition".into());
                    }
                    w.match_audition = serde_json::Value::Null;
                    let audio = self.audition_output.ok_or("Audio unavailable")?;
                    if let Some(key) = sample {
                        let source = Source::parse(&key)?;
                        let scopes = parse(&scope)?;
                        let path = w.candidate_path(
                            track.as_deref(),
                            (!scopes.is_empty()).then_some(scopes.as_slice()),
                            &source,
                        )?;
                        if let Some(i) = slice {
                            let registered = w
                                .catalog
                                .get(&source.library)?
                                .file_stamps
                                .as_ref()
                                .and_then(|m| m.get(&source.path))
                                .copied();
                            if registered.is_none()
                                || registered != crate::projects::inspection_stamp(&path)
                            {
                                return Err("Refresh the changed library source".into());
                            }
                            let data = w.library_sample_analysis(&source)?;
                            if data["audio_file_analysis_status"] != "ready" {
                                return Err("Current hit analysis required".into());
                            }
                            let hit = data["audio_file_analysis"]["slices"]
                                .get(i)
                                .ok_or("Hit index unavailable")?;
                            let buf = crate::projects::matching::preview(&[(
                                path,
                                hit["start_seconds"].as_f64().ok_or("Missing start")?,
                                hit["end_seconds"].as_f64().ok_or("Missing end")?,
                                source.clone(),
                            )])?;
                            audio.audition(Some(&buf));
                        } else {
                            let sample =
                                fframes::media::PreloadedAudioData::decode_raw_file_stereo(
                                    None, &path,
                                )
                                .map_err(|e| format!("{e:?}"))?;
                            audio.audition(Some(&sample));
                        }
                        if let Some(b) = w.browser.as_mut()
                            && b.entries.iter().any(|e| e.source == source)
                        {
                            b.selected = Some(source.clone());
                        }
                        w.auditioning_default_slice = slice;
                        w.auditioning = Some(source);
                    } else {
                        audio.audition(None);
                        w.auditioning_default_slice = None;
                        w.auditioning = None;
                    }
                }
            }
            ListLibraries => return Ok(w.list_libraries()),
            GetRollAnalysis => return Ok(w.roll_analysis_status()),
            AnalyzeRollSource { asset_id, filter } => {
                return w.roll_task(&asset_id, filter)?.start();
            }
            GetTrackRollSource { track } => {
                return Ok(
                    json!({"track_id":track,"auto_tag_types":crate::projects::derived_tags::track_types(&w,&track),"semantic":w.song()?.doc.pools.semantic_roll.get(&track).cloned().unwrap_or_default(), "roll_source":w.track_roll_source(&track)?, "character":w.song()?.doc.pools.character_roll_tracks.contains(&track),"filters":w.song()?.doc.pools.roll_filters(&track)}),
                );
            }
            SetSemanticRoll { track, settings } => {
                let s = serde_json::from_str(&settings)
                    .map_err(|e| format!("Invalid semantic Roll settings: {e}"))?;
                w.set_semantic_roll(&track, s)?;
                self.needs_redraw = true;
                return Ok(
                    json!({"track_id":track,"auto_tag_types":crate::projects::derived_tags::track_types(&w,&track),"semantic":w.song()?.doc.pools.semantic_roll.get(&track)}),
                );
            }
            SetTrackRollState { tracks, change } => {
                let changed = w.set_track_roll_state(&tracks, &change)?;
                if changed {
                    w.refresh_browser()?;
                    self.config.studio.timeline_revision += 1;
                    self.needs_redraw = true;
                }
                return Ok(json!({"changed":changed,"track_ids":tracks}));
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
                match tab.as_str() {
                    "project" => w.select_media_tab(false)?,
                    "libraries" => w.select_media_tab(true)?,
                    "editor" => w.select_editor()?,
                    _ => return Err("Unknown media tab".into()),
                };

                if tab == "editor" {
                    let s = &mut self.config.studio;
                    s.sample_stage.show(
                        w.sample_editor()
                            .map(|b| b.processing_input.clone())
                            .filter(|v| !v.is_null()),
                    );
                }
                self.config.studio.library_search_focused = false;
                self.config.studio.file_menu = false;
                if tab != "editor" && !self.config.studio.state.media_open {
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
            SetLibraryBrowser {
                open,
                track,
                query,
                kind,
            } => {
                w.library_browser_kind(open, track, query, kind)?;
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
                    if !s.header_selected(&id) {
                        self.select_track(row);
                    }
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
            CleanUpProject { confirm } => {
                if self.pending_roll.is_some() {
                    return Err("Wait for Roll to finish.".into());
                }
                let report = w.clean_up_project(confirm.as_deref())?;
                if confirm.is_some() {
                    self.next_roll = None;
                    self.install_source_swap(&w)?;
                    self.config.studio.file_menu = false;
                }
                return Ok(report);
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
            ImportAudio { path, as_wav } => {
                let id = w.import_format(&path, None, as_wav)?;
                w.select_media_tab(false)?;
                let s = &mut self.config.studio;
                s.state.media_open = true;
                if s.media_detail.is_none() {
                    s.media_list_scroll = s.media_scroll;
                }
                s.media_scroll = 0.;
                s.media_detail = w
                    .current
                    .as_ref()
                    .and_then(|song| song.doc.assets.iter().find(|a| a.id == id))
                    .map(|a| a.name.clone());
                s.media_highlight = s.media_detail.clone();
                if s.sample_stage.open {
                    s.sample_stage.show(Some(json!({"asset":id})))
                }
                created = Some(id);
            }
            RelinkAsset { asset_id, path } => created = Some(w.import(&path, Some(&asset_id))?),
            AddAudioTrack { name } => {
                created_tracks = w.add_audio_tracks(1, name)?;
                created = created_tracks.first().cloned();
                self.remember_transport(&mut w);
            }
            AddAudioTracks { count } => {
                created_tracks = w.add_audio_tracks(count, None)?;
                created = created_tracks.first().cloned();
                self.remember_transport(&mut w);
            }
            PlaceRegion {
                anchor,
                asset_id,
                track_id,
                seconds,
            } => {
                created =
                    Some(w.place_anchored(&asset_id, &track_id, seconds, anchor.as_deref())?)
            }
            _ => return Err("Unknown project command".into()),
        }
        self.needs_redraw = true;
        let mut value = w.info();
        value["library_audition_default_slice_index"] = json!(w.auditioning_default_slice);
        value["library_audition"] = json!(w.auditioning);
        value["media_pane"] = json!({"open":self.config.studio.state.media_open,"tab":w.media_tab(),"left_tab":if w.left_browser().is_some(){"libraries"}else{"project"},"library_scroll":w.browser.as_ref().map_or(0.,|b|b.scroll),"library_search_focused":self.config.studio.library_search_focused});
        value["sample_editor"] = w.sample_editor().map_or(serde_json::Value::Null, |b|json!({"source_label":b.source_label,"input":b.processing_input,"other":b.processing_other,"view":if b.processing_open {"process"} else {"inspect"}}));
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
        if !created_tracks.is_empty() {
            value["created_track_ids"] = json!(created_tracks);
        }
        Ok(value)
    }
    fn library_browser_info(&self, w: &crate::projects::Workspace) -> serde_json::Value {
        let mut value = json!(w.browser);
        if let Some(b) = &w.browser {
            if b.editor
                && let Some(layout) = self.studio_layout()
            {
                value["visible_editor_actions"] =
                    json!(layout.visible_editor_actions(&self.config.studio, b));
            }
            value["pausable_libraries"] = json!(w.pausable_libraries());
            value["scopes"] = json!(w.catalog.holds.read().unwrap().clone());
            for (entry, row) in value["entries"]
                .as_array_mut()
                .into_iter()
                .flatten()
                .zip(&b.entries)
            {
                if row.folder_progress.is_some() {
                    entry["stages"] = w.stage_report(b, row);
                }
            }
            value["match_audition"] = w.match_audition.clone();
            value["track_target_label"] = json!(self.config.studio.library_track_target_label(b));
        }
        value
    }
    #[cfg(any(target_os = "macos", windows))]
    pub(super) fn show_track_header_popup(&mut self, i: usize) {
        let studio = &self.config.studio;
        let Some((x, y)) = self
            .studio_layout()
            .and_then(|l| l.track_header_menu_anchor(studio, i))
        else {
            return;
        };
        let Some(host) = &studio.workspace else {
            return;
        };
        let source = host
            .lock()
            .unwrap()
            .track_roll_source(&studio.arrangement.tracks[i].id)
            .unwrap_or_default();
        let items = studio.track_header_actions(i, source);
        if let (Some(win), Some(menu)) = (&self.window, &mut self.native_menu) {
            let track = &studio.arrangement.tracks[i];
            let targets = studio.roll_targets(&track.id);
            let enabled = items.iter().any(|(a, _, enabled)| {
                *enabled && matches!(a, crate::projects::MenuAction::HeaderInheritPool(_))
            });
            let folders = menu.track_folder_menus(&host.lock().unwrap(), &targets, enabled);
            menu.actions_popup(win, items, folders, targets.len(), x, y);
        }
        self.needs_redraw = true;
    }
    #[cfg(any(target_os = "macos", windows))]
    pub(super) fn show_pool_popup(&mut self) {
        let Some(host) = self.config.studio.workspace.clone() else {
            return;
        };
        let items = {
            let mut w = host.lock().unwrap();
            let Some(b) = w.browser.as_mut().filter(|b| b.pool_menu) else {
                return;
            };
            b.show_pool_menu(false);
            let items = self.config.studio.library_pool_actions(b);
            let library = b
                .location
                .as_ref()
                .filter(|_| b.metadata_choices.is_none())
                .map(|s| s.library.clone());
            let status = if let Some(id) = library {
                w.library_status_menu(&id)
            } else if b.metadata_choices.is_none() {
                vec![(
                    crate::projects::MenuAction::MatchLabel,
                    "Open a library to see its status and retry failures".into(),
                )]
            } else {
                Vec::new()
            };
            (items, status)
        };
        let rect = self.studio_layout().and_then(|l| l.media_panel()).map(|p| {
            let r = StudioLayout::library_pool_button(
                p,
                StudioLayout::media_tab_height(&self.config.studio),
            );
            (r.left, r.bottom)
        });
        if let (Some(win), Some(menu), Some((x, y))) = (&self.window, &mut self.native_menu, rect) {
            menu.library_popup(win, items.0, items.1, x, y);
        }
        self.needs_redraw = true;
    }
    // Only header menu gestures expand to the selection. Explicit single-track
    // session calls and the library browser retain their own target.
    pub(super) fn header_roll_command(&self, cmd: SessionCommand) -> SessionCommand {
        use crate::projects::library::{RollChange as R, Source};
        use SessionCommand as C;
        let (target, change) = match &cmd {
            C::SetPoolFolderIncluded {
                track: Some(t),
                folder,
                included,
            } => {
                let Ok(folder) = Source::parse(folder) else {
                    return cmd;
                };
                (
                    t,
                    R::Folder {
                        folder,
                        included: *included,
                    },
                )
            }
            C::SetLibraryPool {
                track: Some(t),
                inherit: true,
                ..
            } => (t, R::Inherit),
            C::SetLibraryPool {
                track: Some(t),
                scope,
                ..
            } if scope.len() == 1 => {
                let Ok(folder) = Source::parse(&scope[0]) else {
                    return cmd;
                };
                (t, R::Only { folder })
            }
            _ => return cmd,
        };
        let tracks = self.config.studio.roll_targets(target);
        C::SetTrackRollState { tracks, change }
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
                .add_filter("Audio", document::AUDIO_EXTENSIONS)
                .pick_file()
        };
        let cmd = match a {
            TimelineSetting(setting, value) => Some(C::SetTimeline {
                setting: setting.into(),
                value: value.into(),
                section_id: self.config.studio.selected_section.clone(),
            }),
            Measure("cancel") => {
                self.config.studio.report.cancel();
                self.needs_redraw = true;
                return;
            }
            Measure(_) | RhythmFile(_) => {
                let s = &self.config.studio;
                let command = (|| -> Result<C, String> {
                    let w = host.lock().unwrap();
                    let q = match a {
                        Measure("song") => json!({}),
                        Measure("selected") => {
                            let ids = s.selected_track_ids();
                            if ids.is_empty() {
                                return Err("Select tracks first".into());
                            }
                            json!({"track_ids":ids})
                        }
                        Measure("section") => {
                            json!({"section_id":s.selected_section.as_ref().ok_or("Select a section first")?})
                        }
                        Measure("cycle") => json!({"cycle":true}),
                        Measure("range") => {
                            let span = s.selected_region_cycle().ok_or("Select regions first")?;
                            json!({"start_seconds":span.start,"end_seconds":span.end})
                        }
                        Measure("region") => {
                            if s.selection.len() != 1 {
                                return Err("Select one region".into());
                            }
                            json!({"region_id":s.selection.first()})
                        }
                        Measure("asset") => {
                            let key = s.media_detail.as_ref().or(s.media_highlight.as_ref());
                            let asset = w
                                .song()?
                                .doc
                                .assets
                                .iter()
                                .find(|a| Some(&a.name) == key)
                                .ok_or("Select project audio")?;
                            json!({"asset_id":asset.id})
                        }
                        RhythmFile(i) => {
                            json!({"source":w.browser.as_ref().and_then(|b|b.entries.get(i)).ok_or("Select a library sample")?.source})
                        }
                        _ => unreachable!(),
                    };
                    if q.get("asset_id").is_some()
                        || q.get("source").is_some()
                        || q.get("region_id").is_some()
                    {
                        Ok(C::AnalyzeRhythmGrid {
                            request: q.to_string(),
                        })
                    } else {
                        Ok(C::AnalyzeMix {
                            request: Some(q.to_string()),
                        })
                    }
                })();
                match command.and_then(|c| self.project_command(c)) {
                    Ok(_) => {
                        self.config.studio.report.show = true;
                        self.needs_redraw = true
                    }
                    Err(e) => {
                        rfd::MessageDialog::new()
                            .set_title("Analysis")
                            .set_description(e)
                            .show();
                    }
                }
                return;
            }
            RegionStage => Some(C::SetSampleEditorView {
                height: None,
                expanded: None,
                parameter: None,
                stage: None,
                enabled: true,
                asset: None,
                editor: false,
            }),
            HarmonyStage if self.config.studio.sample_stage.open => Some(C::SetHarmonicView {
                visible: true,
                height: None,
            }),
            HarmonyStage => return,
            CloseSampleStage | ExpandSampleStage => Some(C::SetSampleEditorView {
                height: None,
                enabled: a == ExpandSampleStage,
                expanded: (a == ExpandSampleStage)
                    .then_some(!self.config.studio.sample_stage.expanded),
                parameter: None,
                stage: None,
                asset: None,
                editor: false,
            }),
            SampleStage if self.config.studio.sample_stage.open => return,
            SampleStage => {
                let s = &self.config.studio;
                let tab = host.lock().unwrap().media_tab();
                let asset = if tab == "project" && s.selection.is_empty() {
                    s.project_media
                        .entries(&s.arrangement)
                        .iter()
                        .find(|e| Some(&e.key) == s.media_detail.as_ref())
                        .and_then(|e| e.asset_id.clone())
                } else {
                    None
                };
                Some(C::SetSampleEditorView {
                    height: None,
                    expanded: None,
                    parameter: None,
                    stage: None,
                    enabled: true,
                    asset,
                    editor: tab == "editor" && s.selection.is_empty(),
                })
            }
            Preview(mode) => {
                use crate::projects::PreviewMode;
                Some(C::SetMixVisualizer {
                    enabled: mode != PreviewMode::Picture,
                    style: match mode {
                        PreviewMode::Picture => None,
                        PreviewMode::Strings => Some("strings".into()),
                        PreviewMode::Rings => Some("rings".into()),
                    },
                })
            }
            ProcessView("analyze" | "matches" | "listen") => {
                let w = host.lock().unwrap();
                let b = w.browser.as_ref().unwrap();
                let input = &b.processing_input;
                if let Some(s) = input["library"].as_str() {
                    let scope = s.split('/').next().unwrap().to_owned();
                    match a {
                        ProcessView("analyze") => Some(C::SetLibraryInspection {
                            source: Some(s.into()),
                            region: None,
                            slice: input["slice"].as_u64().map(|v| v as usize),
                            slice_set: None,
                        }),
                        ProcessView("matches") => Some(C::SetLibraryMatchSearch {
                            query: Some(
                                json!({"source":s,"scope":scope,"slice":b.inspection["slice"].as_u64().or(input["slice"].as_u64()),"slice_set":b.inspection.get("slice_set").cloned().unwrap_or_else(||json!(crate::projects::inspection::detail::SliceSet::default()))})
                                    .to_string(),
                            ),
                        }),
                        _ => Some(C::AuditionLibrarySample {
                            sample: Some(s.into()),
                            slice: input["slice"].as_u64().map(|v| v as usize),
                            track: None,
                            scope: vec![scope],
                        }),
                    }
                } else {
                    w.song()
                        .ok()
                        .and_then(|song| {
                            let asset = input["asset"].as_str().or_else(|| {
                                song.doc
                                    .arrangement
                                    .tracks
                                    .iter()
                                    .flat_map(|t| &t.regions)
                                    .find(|r| Some(r.id.as_str()) == input["region"].as_str())
                                    .map(|r| r.sample.as_str())
                            });
                            song.doc
                                .assets
                                .iter()
                                .find(|a| Some(a.id.as_str()) == asset)
                        })
                        .map(|a| C::AuditionProjectMedia {
                            key: Some(a.name.clone()),
                        })
                }
            }
            ProcessView(how) => {
                let picked = if matches!(how, "input" | "other" | "library_file") {
                    let title = match how {
                        "other" => {
                            "Choose a second sound from project media or a registered library"
                        }
                        "library_file" => "Open audio from a registered library",
                        _ => "Open project or registered library audio",
                    };
                    let Some(p) = rfd::FileDialog::new()
                        .set_title(title)
                        .add_filter("Audio", document::AUDIO_EXTENSIONS)
                        .pick_file()
                    else {
                        return;
                    };
                    Some(p)
                } else {
                    None
                };
                let w = host.lock().unwrap();
                let b = w.browser.as_ref();
                let q = if let Some(p) = picked {
                    let song = w.song().ok();
                    let a = song.and_then(|s| {
                        s.doc
                            .assets
                            .iter()
                            .find(|a| s.path.parent().unwrap().join(&a.path) == p)
                    });
                    if let Some(a) = a {
                        Some(json!({"asset":a.id}))
                    } else if let Ok(s) = w.folder_scope(&p) {
                        Some(json!({"library":s.spec()}))
                    } else {
                        self.region_save_error =
                            Some("This file is outside your project and registered libraries. Use Samples → Import audio file to add it to Project Media.".into());
                        return;
                    }
                } else if how == "region" {
                    if self.config.studio.selection.len() != 1 {
                        self.region_save_error = Some("Select one region".into());
                        return;
                    }
                    Some(json!({"region":self.config.studio.selection.iter().next()}))
                } else if how == "inspect" {
                    b.map(|b|json!({"library":b.inspection["source"],"start":b.inspection["start"],"end":b.inspection["end"]}))
                } else if how == "browse" {
                    b.and_then(|b| b.selected.as_ref())
                        .map(|s| json!({"library":s.spec()}))
                } else {
                    None
                };
                Some(C::SetAudioProcessingBrowser {
                    open: how != "back",
                    input: if how != "other" {
                        q.as_ref().map(ToString::to_string)
                    } else {
                        None
                    },
                    other: if how == "other" {
                        q.map(|v| v.to_string())
                    } else {
                        None
                    },
                })
            }
            LaneMode(index, mode, _) => {
                let w = host.lock().unwrap();
                let Some(b) = w.sample_editor() else { return };
                let lanes = crate::projects::processing::plugins::automation_lanes(&b.plugin_draft);
                let Some(lane) = lanes.get(index) else { return };
                Some(C::SetPluginInterpolation {
                    parameter: lane.parameter.to_owned(),
                    mode: mode.into(),
                    stage: lane.stage,
                    asset: None,
                })
            }
            ProcessAction("plugin_remove", i) => Some(C::RemoveSamplePlugin { slot: i + 1 }),
            ProcessAction(act, i) if act == "plugins" || act.starts_with("plugin_") => {
                let mut w = host.lock().unwrap();
                let result = (|| -> Result<Option<C>, String> {
                    let b = w.browser.as_ref().ok_or("Open Sample Editor")?;
                    let q = &b.plugin_draft;
                    let mut draft = q.clone();
                    let mut info = b.plugin_info.clone();
                    match act {
                        "plugins" | "plugin_add_effect" | "plugin_close" => {
                            w.browser.as_mut().unwrap().plugin_adding_effect =
                                act == "plugin_add_effect";
                            w.browser.as_mut().unwrap().plugin_candidates = if act != "plugin_close"
                            {
                                Some(
                                    serde_json::from_value(
                                        crate::projects::processing::plugins::list(""),
                                    )
                                    .unwrap(),
                                )
                            } else {
                                None
                            };
                        }
                        "plugin_search" => {
                            self.config.studio.metadata_input =
                                Some((act.into(), String::new(), String::new()))
                        }
                        "plugin_pick" if b.plugin_adding_effect => {
                            let key = b
                                .plugin_candidates
                                .as_ref()
                                .and_then(|v| v.get(i))
                                .ok_or("Choose an effect")?;
                            let fx = crate::projects::processing::plugins::inspect_ui(key)?;
                            if fx["instrument"] == true {
                                return Err("Choose an effect, not an instrument".into());
                            }
                            if !draft["effects"].is_array() {
                                draft["effects"] = json!([]);
                            }
                            let stages = draft["effects"].as_array_mut().unwrap();
                            if stages.len() >= 16 {
                                return Err("Choose at most 16 chain effects".into());
                            }
                            stages.push(json!({"id":crate::projects::document::id(),"plugin":key,"parameters":{},"automation":[]}));
                            info["selected_fx"] = json!({"index":stages.len()-1,"info":fx});
                            let b = w.browser.as_mut().unwrap();
                            b.plugin_candidates = None;
                            b.plugin_adding_effect = false;
                            b.plugin_draft = draft;
                            b.plugin_info = info;
                        }
                        "plugin_fx_open" => {
                            let key = draft["effects"][i]["plugin"]
                                .as_str()
                                .ok_or("Missing effect")?;
                            info["selected_fx"] = if info["selected_fx"]["index"].as_u64()
                                == Some(i as u64)
                            {
                                serde_json::Value::Null
                            } else {
                                json!({"index":i,"info":crate::projects::processing::plugins::inspect_ui(key)?})
                            };
                            w.browser.as_mut().unwrap().plugin_info = info;
                        }
                        "plugin_fx_up" => {
                            let stages =
                                draft["effects"].as_array_mut().ok_or("Missing effects")?;
                            if i >= stages.len() {
                                return Err("Missing effect".into());
                            }
                            if i > 0 {
                                stages.swap(i, i - 1);
                            }
                            let b = w.browser.as_mut().unwrap();
                            b.plugin_draft = draft;
                            b.plugin_info["selected_fx"] = serde_json::Value::Null;
                        }
                        "plugin_pick" | "plugin_revise" | "plugin_saved" => {
                            if act == "plugin_pick" {
                                let key = b
                                    .plugin_candidates
                                    .as_ref()
                                    .and_then(|v| v.get(i))
                                    .ok_or("Unknown plug-in")?;
                                info = crate::projects::processing::plugins::inspect_ui(key)?;
                                draft = json!({"plugin":key,"kind":if info["instrument"]==true{"instrument"}else{"effect"},"parameters":{},"tempo":120,"tail_seconds":1,"automation":[],"notes":[]});
                                if info["instrument"] == true {
                                    draft["notes"] = json!([{"id":crate::projects::document::id(),"pitch":60,"velocity":96,"start":0,"duration":1,"channel":1}]);
                                } else {
                                    draft["input"] = b.processing_input.clone();
                                }
                            } else {
                                let (meta, base) = if act == "plugin_saved" {
                                    let a = b.processing_input["asset"]
                                        .as_str()
                                        .ok_or("Select a project asset")?;
                                    (w.plugin_clip(a)?, json!({"from_asset":a}))
                                } else {
                                    (
                                        b.processing_state["result"].clone(),
                                        json!({"from_job":b.processing_state["id"]}),
                                    )
                                };
                                draft = meta["recipe"].clone();
                                info = crate::projects::processing::plugins::inspect_ui(
                                    draft["plugin"].as_str().ok_or("No plug-in recipe")?,
                                )?;
                                draft["base"] = base;
                            }
                            let b = w.browser.as_mut().unwrap();
                            b.plugin_info = info;
                            b.plugin_draft = draft;
                            b.plugin_candidates = None;
                            b.scroll = 0.;
                        }
                        "plugin_render" => {
                            let mut req = draft.get("base").cloned().unwrap_or_else(|| json!({}));
                            for k in [
                                "effects",
                                "notes",
                                "parameters",
                                "automation",
                                "tempo",
                                "tail_seconds",
                                "render_name",
                            ] {
                                req[k] = draft[k].clone();
                            }
                            if draft["base"].is_null() {
                                for k in ["kind", "plugin", "input"] {
                                    req[k] = draft[k].clone();
                                }
                            }
                            // This render belongs to the visible editor. Keep its controls while the
                            // job runs. Chat renders keep their existing isolated preview path.
                            let state = w.render_plugin(
                                serde_json::from_value(req).map_err(|e| e.to_string())?,
                            )?;
                            let b = w.browser.as_mut().unwrap();
                            b.plugin_info["rendered_job"] = state["id"].clone();
                            b.plugin_info["rendered_draft"] = draft;
                            b.processing_state = state;
                            return Ok(None);
                        }
                        _ => {
                            let (key, value) = match act {
                                "plugin_fx_param" => {
                                    let sel = &info["selected_fx"];
                                    let idx =
                                        sel["index"].as_u64().ok_or("Choose a chain effect")?
                                            as usize;
                                    let (k, v) = sel["info"]["parameters"]
                                        .as_object()
                                        .and_then(|p| p.iter().nth(i))
                                        .ok_or("Unknown effect parameter")?;
                                    (
                                        format!("{idx}/{k}"),
                                        draft["effects"][idx]["parameters"]
                                            .get(k)
                                            .unwrap_or(v)
                                            .to_string(),
                                    )
                                }
                                "plugin_fx_auto" => {
                                    (i.to_string(), draft["effects"][i]["automation"].to_string())
                                }
                                "plugin_param" => {
                                    let (k, v) = info["parameters"]
                                        .as_object()
                                        .and_then(|p| p.iter().nth(i))
                                        .ok_or("Unknown parameter")?;
                                    (k.clone(), q["parameters"].get(k).unwrap_or(v).to_string())
                                }
                                "plugin_note" | "plugin_add" => {
                                    let n = &q["notes"][i];
                                    (
                                        i.to_string(),
                                        if act == "plugin_note" {
                                            format!(
                                                "{} {} {} {} {}",
                                                n["pitch"],
                                                n["start"],
                                                n["duration"],
                                                n["velocity"],
                                                n["channel"]
                                            )
                                        } else {
                                            String::new()
                                        },
                                    )
                                }
                                "plugin_name" => (
                                    String::new(),
                                    q["render_name"].as_str().unwrap_or("").to_owned(),
                                ),
                                "plugin_tempo" => (String::new(), q["tempo"].to_string()),
                                "plugin_tail" => (String::new(), q["tail_seconds"].to_string()),
                                _ => (String::new(), q["automation"].to_string()),
                            };
                            self.config.studio.metadata_input = Some((act.into(), key, value));
                        }
                    }
                    Ok(None)
                })();
                self.needs_redraw = true;
                match result {
                    Ok(cmd) => cmd,
                    Err(e) => {
                        self.region_save_error = Some(e);
                        None
                    }
                }
            }
            ProcessAction(act, i) => {
                let w = host.lock().unwrap();
                let Some(b) = &w.browser else { return };
                let id = b.processing_state["id"].as_str().unwrap_or("").to_string();
                match act {
                    "previous" => Some(C::AuditionAudioProcessing {
                        id: b.processing_state["previous_preview_id"]
                            .as_str()
                            .unwrap_or("")
                            .to_owned(),
                        output: Some(0),
                    }),
                    "stop"
                        if !b.processing_state["result"]["outputs"].is_array()
                            && !b.processing_state["previous_preview_id"].is_string() =>
                    {
                        Some(C::AuditionProjectMedia { key: None })
                    }
                    "play" | "stop" => Some(C::AuditionAudioProcessing {
                        id,
                        output: (act == "play").then_some(i),
                    }),
                    "cancel" => Some(C::CancelAudioProcessing { id }),
                    "replace" | "place" | "import" | "groove" => {
                        let mut q = json!({"action":act,"output":i});
                        let track = self
                            .config
                            .studio
                            .active_arrangement_track()
                            .map(|t| t.id.clone());
                        if act == "place" || act == "groove" {
                            let Some(t) = track else {
                                self.region_save_error = Some("Select a destination track".into());
                                return;
                            };
                            q["track"] = json!(t);
                            q["start"] = json!(self.transport_seconds())
                        }
                        if act == "replace" || act == "groove" {
                            let Some(r) = self
                                .config
                                .studio
                                .selection
                                .iter()
                                .next()
                                .filter(|_| self.config.studio.selection.len() == 1)
                            else {
                                return;
                            };
                            if act == "replace" {
                                q["region"] = json!(r)
                            } else {
                                let Some(r) = w.song().ok().and_then(|s| {
                                    s.doc
                                        .arrangement
                                        .tracks
                                        .iter()
                                        .flat_map(|t| &t.regions)
                                        .find(|v| &v.id == r)
                                }) else {
                                    return;
                                };
                                q.as_object_mut().unwrap().remove("output");
                                q["component"] = json!(i);
                                q["asset"] = json!(r.sample)
                            }
                        }
                        Some(C::ApplyAudioProcessing {
                            id,
                            request: q.to_string(),
                        })
                    }
                    _ => {
                        let mut q = json!({"method":if act=="custom"{"nmf"}else{act},"input":b.processing_input});
                        if !b.processing_other.is_null() && !matches!(act, "sines" | "hpss") {
                            q["other"] = b.processing_other.clone()
                        }
                        if act == "custom" {
                            self.config.studio.metadata_input =
                                Some(("audio_job".into(), String::new(), q.to_string()));
                            self.needs_redraw = true;
                            None
                        } else {
                            Some(C::RunAudioProcessing {
                                request: q.to_string(),
                            })
                        }
                    }
                }
            }
            SemanticAction(action) => {
                let w = host.lock().unwrap();
                let location = w.browser.as_ref().and_then(|b| b.location.as_ref());
                let library = location.map(|s| s.library.clone());
                let state = w.semantic.status();
                if action == "inspect-harmony" {
                    let source = w.browser.as_ref().and_then(|b| b.selected.clone());
                    drop(w);
                    if let Some(src) = source {
                        self.inspect_harmony(json!({"source":src}))
                    }
                    return;
                }
                if action == "query" {
                    self.config.studio.metadata_input = Some((
                        "semantic-query".into(),
                        location.map(|s| s.spec()).unwrap_or_default(),
                        String::new(),
                    ));
                    self.needs_redraw = true;
                    return;
                }
                if matches!(action, "tags-term" | "tags-review" | "tags-model") {
                    let target = if action == "tags-review" {
                        let Some(src) = w.browser.as_ref().and_then(|b| b.selected.as_ref()) else {
                            return;
                        };
                        src.spec()
                    } else {
                        library.unwrap_or_default()
                    };
                    self.config.studio.metadata_input =
                        Some((action.into(), target, String::new()));
                    self.needs_redraw = true;
                    return;
                }
                let req = match action {
                    s if s.starts_with("retry-") => {
                        json!({"action":"retry_failed","group":&s[6..],"library":library})
                    }
                    s if s.starts_with("harmonic-") => {
                        json!({"action":"harmonic","op":&s[9..],"library":library})
                    }
                    "tags-files" | "tags-hits" | "tags-acoustic" | "tags-experimental" => {
                        let Some(id) = library else { return };
                        let tags = w.derived.status();
                        let st = &tags["libraries"][&id];
                        let mut config =
                            json!({"models":st["models"].as_array().cloned().unwrap_or_default()});
                        for key in ["files", "hits", "acoustic", "experimental"] {
                            config[key] = json!(
                                (st[key] == true) ^ (action.strip_prefix("tags-") == Some(key))
                            );
                        }
                        json!({"action":"tags","op":"configure","library":id,"config":config})
                    }
                    "tags-clear" => json!({"action":"tags","op":"clear","library":library}),
                    "tags-refresh" | "tags-cancel" => json!({"action":"tags","op":&action[5..]}),
                    "files" | "hits" => {
                        let Some(id) = library else {
                            return;
                        };
                        let st = &state["libraries"][&id];
                        json!({"action":"index","library":id,"files":(st["files"]==true)^(action=="files"),"hits":(st["hits"]==true)^(action=="hits")})
                    }
                    "clear" => json!({"action":"clear","library":library}),
                    _ => json!({"action":action}),
                };
                Some(C::SemanticLibrary {
                    request: req.to_string(),
                })
            }
            CorpusOpen(open) => Some(C::SetCorpusBrowser { open }),
            CorpusChoose(i) => {
                let w = host.lock().unwrap();
                let b = w.browser.as_ref().unwrap();
                let r = &b.corpus_state["result"];
                let ds = r["datasets"].as_array().map_or(&[][..], Vec::as_slice);
                let q = if let Some(e) = ds.get(i) {
                    json!({"operation":"describe","dataset":e["dataset"]})
                } else if let Some(e) = r["models"].get(i - ds.len()) {
                    json!({"operation":"model_rows","dataset":e["dataset"],"model_id":e["model_id"]})
                } else {
                    return;
                };
                Some(C::RunCorpusOperation {
                    request: q.to_string(),
                })
            }
            CorpusAction(key) => {
                let w = host.lock().unwrap();
                let Some(b) = &w.browser else { return };
                if key == "cancel" {
                    Some(C::CancelCorpusJob {
                        id: b.corpus_state["id"].as_str().unwrap_or("").into(),
                    })
                } else {
                    let scopes = b
                        .location
                        .as_ref()
                        .map(|s| vec![s.spec()])
                        .unwrap_or_else(|| {
                            w.catalog.libraries.iter().map(|l| l.id.clone()).collect()
                        });
                    let q = crate::projects::corpus::template(
                        key,
                        b.corpus_dataset.as_deref(),
                        b.corpus_model.as_deref(),
                        scopes,
                    );
                    if matches!(
                        key,
                        "list" | "rows" | "model_rows" | "fit" | "hits" | "buffer"
                    ) {
                        Some(C::RunCorpusOperation {
                            request: q.to_string(),
                        })
                    } else {
                        self.config.studio.metadata_input = Some((
                            "corpus".into(),
                            q.to_string(),
                            crate::projects::corpus::input(key).1.into(),
                        ));
                        self.needs_redraw = true;
                        None
                    }
                }
            }
            HeaderLibraryIncluded(i, index, included) => {
                let w = host.lock().unwrap();
                self.config
                    .studio
                    .arrangement
                    .tracks
                    .get(i)
                    .zip(w.catalog.libraries.get(index))
                    .map(|(track, lib)| C::SetPoolFolderIncluded {
                        track: Some(track.id.clone()),
                        folder: lib.id.clone(),
                        included,
                    })
            }
            HeaderInheritPool(i) => {
                self.config
                    .studio
                    .arrangement
                    .tracks
                    .get(i)
                    .map(|t| C::SetLibraryPool {
                        track: Some(t.id.clone()),
                        scope: vec![],
                        inherit: true,
                    })
            }
            ResetRollFilters(i, ..) | AutoTagChoice(i, _) => {
                use crate::projects::library::RollChange;
                let Some(t) = self.config.studio.arrangement.tracks.get(i) else {
                    return;
                };
                Some(C::SetTrackRollState {
                    tracks: self.config.studio.roll_targets(&t.id),
                    change: match a {
                        AutoTagChoice(_, choice) => RollChange::AutoTags {
                            choice: choice.key().into(),
                        },
                        _ => RollChange::ResetFilters {},
                    },
                })
            }
            SemanticRollField(i, key) => {
                if let Some(t) = self.config.studio.arrangement.tracks.get(i) {
                    let id = t.id.clone();
                    let settings = host
                        .lock()
                        .unwrap()
                        .song()
                        .ok()
                        .and_then(|s| s.doc.pools.semantic_roll.get(&id).cloned())
                        .unwrap_or_default();
                    if key == "same_type" {
                        let mut next = settings;
                        next.same_type = !next.same_type;
                        next.same_subtype = false;
                        let _ = self.project_command(C::SetSemanticRoll {
                            track: id,
                            settings: serde_json::to_string(&next).unwrap(),
                        });
                        self.needs_redraw = true;
                        return;
                    }
                    self.config.studio.library_search_focused = false;
                    #[cfg(target_os = "macos")]
                    if key == "tags"
                        && let Some(window) = &self.window
                    {
                        let session = host.lock().unwrap().session.clone();
                        self.tag_editor = required_tags::Editor::open(
                            window.clone(),
                            id.clone(),
                            session,
                            &settings.required_tags,
                            None,
                        );
                        if self.tag_editor.is_some() {
                            return;
                        }
                    }
                    let initial = match key {
                        "tags" => settings.required_tags,
                        "description" => settings.description,
                        _ => String::new(),
                    };
                    self.config.studio.metadata_input = Some((format!("roll-{key}"), id, initial));
                    self.needs_redraw = true;
                }
                None
            }
            TrackRollFilter(i, filter, enabled) => self
                .config
                .studio
                .arrangement
                .tracks
                .get(i)
                .map(|t| C::SetTrackRollState {
                    tracks: self.config.studio.roll_targets(&t.id),
                    change: crate::projects::library::RollChange::Filter { filter, enabled },
                }),
            LibraryRollSource(i, source) | TrackRollSource(i, source) => self
                .config
                .studio
                .arrangement
                .tracks
                .get(i)
                .map(|t| C::SetTrackRollState {
                    tracks: if matches!(a, LibraryRollSource(..)) {
                        vec![t.id.clone()]
                    } else {
                        self.config.studio.roll_targets(&t.id)
                    },
                    change: crate::projects::library::RollChange::Source { source },
                }),
            HeaderDice(_) | RollAll(_) | RollSelected(_) if self.pending_roll.is_some() => return,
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
                        kind: None,
                        open: true,
                        track: Some(id),
                        query: String::new(),
                    }),
                    HeaderRollMenu(_) => Some(C::SetRollMenu { track: Some(id) }),
                    HeaderDice(_) if s.header_selected(&id) && s.selected_track_ids().len() > 1 => {
                        Some(C::RollTracks {
                            skip_affected: false,
                            tracks: s.roll_targets(&id),
                        })
                    }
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
            ProjectEditor => {
                let key = self.config.studio.media_detail.as_ref().or(self
                    .config
                    .studio
                    .media_highlight
                    .as_ref());
                let w = host.lock().unwrap();
                w.song()
                    .ok()
                    .and_then(|song| song.doc.assets.iter().find(|a| Some(&a.name) == key))
                    .map(|a| C::SetAudioProcessingBrowser {
                        open: true,
                        input: Some(json!({"asset":a.id}).to_string()),
                        other: None,
                    })
            }
            LibraryEditor(i) => {
                let w = host.lock().unwrap();
                w.browser.as_ref().and_then(|b| b.entries.get(i)).map(|e| {
                    C::SetAudioProcessingBrowser {
                        open: true,
                        input: Some(json!({"library":e.source.spec()}).to_string()),
                        other: None,
                    }
                })
            }
            #[cfg(any(target_os = "macos", windows))]
            LibrarySampleMenu(i) => {
                if let Some(win) = &self.window {
                    super::native_menu::NativeMenu::library_sample(win, i);
                }
                None
            }
            InspectFile(i) => {
                let w = host.lock().unwrap();
                w.browser
                    .as_ref()
                    .and_then(|b| b.entries.get(i))
                    .map(|e| C::SetLibraryInspection {
                        source: Some(e.source.spec()),
                        region: None,
                        slice: e.first_matching_slice_index,
                        slice_set: None,
                    })
            }
            InspectRegion => {
                let sel = &self.config.studio.selection;
                if sel.len() != 1 {
                    self.region_save_error = Some("Select exactly one region".into());
                    self.needs_redraw = true;
                    return;
                }
                Some(C::SetLibraryInspection {
                    source: None,
                    region: sel.iter().next().cloned(),
                    slice: None,
                    slice_set: None,
                })
            }
            InspectBack => Some(C::SetLibraryInspection {
                source: None,
                region: None,
                slice: None,
                slice_set: None,
            }),
            InspectPlay(playing) => Some(C::AuditionLibraryInspection { playing }),
            InspectGraph => None,
            InspectDetail(action) => {
                use crate::projects::inspection::detail::{CHANNELS, Detector, SliceSet};
                let w = host.lock().unwrap();
                let Some(b) = &w.browser else { return };
                let v = &b.inspection;
                let set: SliceSet =
                    serde_json::from_value(v["slice_set"].clone()).unwrap_or_default();
                let req = &v["detail"]["request"];
                match action {
                    "detector" | "sensitivity" => {
                        let detectors = [
                            Detector::Onset,
                            Detector::Amplitude,
                            Detector::Novelty,
                            Detector::Transient,
                            Detector::Gate,
                        ];
                        let mut next = set;
                        if action == "detector" {
                            next.detector = detectors[(detectors
                                .iter()
                                .position(|d| *d == set.detector)
                                .unwrap_or(0)
                                + 1)
                                % 5]
                        } else {
                            next.sensitivity = if set.sensitivity == 2 {
                                -2
                            } else {
                                set.sensitivity + 1
                            }
                        }
                        if next.detector == Detector::Onset {
                            Some(C::SetLibraryInspection {
                                source: v["source"].as_str().map(str::to_owned),
                                region: None,
                                slice: None,
                                slice_set: None,
                            })
                        } else {
                            Some(C::SetLibraryInspectionDetail {
                                request: Some(json!({"set":next}).to_string()),
                            })
                        }
                    }
                    "range" => {
                        self.config.studio.metadata_input =
                            Some(("inspection".into(), "range".into(), String::new()));
                        self.needs_redraw = true;
                        None
                    }
                    "cancel" => Some(C::SetLibraryInspectionDetail { request: None }),
                    _ => {
                        let ch = req["channel"].as_str();
                        let mut page = req["page"].as_u64().unwrap_or(0);
                        let channel = if action == "curve" {
                            page = 0;
                            CHANNELS[ch
                                .and_then(|c| CHANNELS.iter().position(|&s| s == c))
                                .map_or(0, |i| (i + 1) % CHANNELS.len())]
                        } else {
                            page = if action == "component" {
                                page
                            } else if action == "prev" {
                                page.saturating_sub(1)
                            } else {
                                (page + 1).min(
                                    v["detail"]["pages"].as_u64().unwrap_or(1).saturating_sub(1),
                                )
                            };
                            ch.unwrap_or("envelope")
                        };
                        let r = &v["custom_range"];
                        Some(C::SetLibraryInspectionDetail{request:Some(json!({"channel":channel,"component":if action=="component"{(1+req["component"].as_u64().unwrap_or(0))%v["detail"]["components"].as_u64().unwrap_or(1).max(1)}else if action=="curve"{0}else{req["component"].as_u64().unwrap_or(0)},"start":r.get(0).unwrap_or(&v["start"]),"end":r.get(1).unwrap_or(&v["end"]),"page":page}).to_string())})
                    }
                }
            }
            InspectHit(_) | InspectStep(_) | InspectMatch => {
                let w = host.lock().unwrap();
                let Some(b) = &w.browser else { return };
                let v = &b.inspection;
                let Some(s) = v["source"].as_str() else {
                    return;
                };
                let ix = v["slice"].as_u64().map(|n| n as usize);
                if matches!(a, InspectMatch) && v["custom_range"].is_array() {
                    self.region_save_error =
                        Some("Select the whole file or a detector hit for matching".into());
                    self.needs_redraw = true;
                    return;
                }
                if matches!(a, InspectMatch) {
                    Some(C::SetLibraryMatchSearch{query:Some(json!({"source":s,"scope":s.rsplit_once('/').map(|v|v.0),"slice":ix,"slice_set":v["slice_set"]}).to_string())})
                } else {
                    let slice = match a {
                        InspectHit(i) => i,
                        InspectStep(true) => Some(ix.map_or(0, |n| n + 1)),
                        _ => ix.and_then(|n| n.checked_sub(1)),
                    };
                    Some(C::SetLibraryInspection {
                        source: Some(s.into()),
                        slice,
                        region: None,
                        slice_set: Some(v["slice_set"].to_string()),
                    })
                }
            }
            MatchFile(i) => {
                let w = host.lock().unwrap();
                let b = w.browser.as_ref().unwrap();
                b.entries.get(i).map(|e|C::SetLibraryMatchSearch{query:Some(json!({"source":e.source.spec(),"scope":b.location.as_ref().map(|s|s.spec()).unwrap_or(e.source.library.clone())}).to_string())})
            }
            MatchRegion(hit) => {
                let sel = &self.config.studio.selection;
                if sel.len() != 1 {
                    self.region_save_error = Some("Select exactly one region".into());
                    self.needs_redraw = true;
                    return;
                }
                Some(C::SetLibraryMatchSearch {
                    query: Some(json!({"region":sel.iter().next(),"source_hit":hit}).to_string()),
                })
            }
            MatchBack => Some(C::SetLibraryMatchSearch { query: None }),
            MatchLabel | PluginNotice => None,
            MatchPreset(_)
            | MatchToggle(_)
            | MatchPlay(_)
            | MatchCriteria(_, _)
            | MatchResult(_)
            | MatchText(_)
            | MatchAdd => {
                let mut w = host.lock().unwrap();
                let b = w.browser.as_mut().unwrap();
                let state = &b.match_search;
                let mut q = state["query"].clone();
                match a {
                    MatchPlay(mode) => Some(C::AuditionLibraryMatch {
                        id: state["id"].as_str().unwrap_or("").into(),
                        mode: mode.into(),
                        result: b.match_selected,
                    }),
                    MatchResult(i) => Some(C::SelectLibraryMatchResult {
                        id: state["id"].as_str().unwrap_or("").into(),
                        index: i,
                    }),
                    MatchPreset(i) => {
                        q["preset"] = json!(
                            [
                                "similar",
                                "contrast",
                                "layer",
                                "similar_rhythm",
                                "interlocking_rhythm"
                            ][i]
                        );
                        q["brightness"] = json!(null);
                        q["decay"] = json!(null);
                        q["use_analysis"] = json!(true);
                        if i == 1 || i >= 3 {
                            q["semantic"]["enabled"] = json!(false);
                        }
                        if i >= 3 {
                            q["hits"] = json!(false);
                            q["slice"] = json!(null);
                            q["source_hit"] = json!(false);
                        }
                        q["criteria"] = serde_json::Value::Null;
                        q["radius"] = serde_json::Value::Null;
                        Some(C::SetLibraryMatchSearch {
                            query: Some(q.to_string()),
                        })
                    }
                    MatchToggle("semantic") => {
                        q["semantic"]["enabled"] = json!(q["semantic"]["enabled"] != true);
                        Some(C::SetLibraryMatchSearch {
                            query: Some(q.to_string()),
                        })
                    }
                    MatchToggle(k @ ("brightness" | "decay")) => {
                        let (seq, other) = if k == "brightness" {
                            (["brighter", "darker", "any"], "decay")
                        } else {
                            (["shorter", "longer", "any"], "brightness")
                        };
                        let ix = seq.iter().position(|v| q[k] == *v).unwrap_or(0);
                        let next = if ix == 1 && q[other] == "any" {
                            0
                        } else {
                            (ix + 1) % 3
                        };
                        q[k] = json!(seq[next]);
                        q["criteria"] = json!(null);
                        q["use_analysis"] = json!(true);
                        Some(C::SetLibraryMatchSearch {
                            query: Some(q.to_string()),
                        })
                    }
                    MatchToggle("all_libraries") => {
                        q["all_libraries"] = json!(true);
                        q["scope"] = json!(null);
                        q["track"] = json!(null);
                        q["song_pool"] = json!(false);
                        Some(C::SetLibraryMatchSearch {
                            query: Some(q.to_string()),
                        })
                    }
                    MatchToggle(k) => {
                        q[k] = json!(
                            !q[k]
                                .as_bool()
                                .unwrap_or(!q["slice"].is_null() || q["source_hit"] == true)
                        );
                        if k == "use_analysis" && q[k] == false {
                            q["brightness"] = json!(null);
                            q["decay"] = json!(null);
                            q["criteria"] = json!([]);
                            q["radius"] = serde_json::Value::Null
                        } else if k == "use_analysis" && q[k] == true {
                            q["criteria"] = serde_json::Value::Null
                        }
                        Some(C::SetLibraryMatchSearch {
                            query: Some(q.to_string()),
                        })
                    }
                    MatchCriteria(i, "direction") => {
                        let mut rules = state["criteria"].clone();
                        let r = &mut rules[i];
                        let seq = if matches!(
                            r["field"].as_str(),
                            Some("mean_mfcc" | "chroma" | "mean_mel_power")
                        ) {
                            &["match", "contrast"][..]
                        } else {
                            &["match", "contrast", "higher", "lower"][..]
                        };
                        let ix = seq.iter().position(|s| r["direction"] == *s).unwrap_or(0);
                        r["direction"] = json!(seq[(ix + 1) % seq.len()]);
                        q["brightness"] = json!(null);
                        q["decay"] = json!(null);
                        q["criteria"] = rules;
                        q["radius"] = serde_json::Value::Null;
                        Some(C::SetLibraryMatchSearch {
                            query: Some(q.to_string()),
                        })
                    }
                    _ => {
                        let key = match a {
                            MatchText(k) => k.to_string(),
                            MatchCriteria(i, _) => format!("rule-{i}"),
                            _ => "add".into(),
                        };
                        self.config.studio.metadata_input =
                            Some(("match".into(), key, String::new()));
                        self.needs_redraw = true;
                        None
                    }
                }
            }
            LibrarySearch => Some(C::SetLibraryViewport {
                scroll: None,
                search_focus: Some(true),
            }),
            EditorTab => Some(C::SetMediaTab {
                tab: "editor".into(),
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
                    kind: None,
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
            OpenLibraryFolder(_) | LibraryBreadcrumb(_) | LibraryBack | SetFolderIncluded(_)
            | LibraryPoolMenu | LibraryLayout(_) | ReplaceSongPool | ReplaceTrackPool
            | LibraryListen(_) | LibraryImport(_) | StopListen | InheritSongPool
            | ClearLibraryPool => {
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
                    LibraryBack => {
                        b.breadcrumbs
                            .iter()
                            .rev()
                            .nth(1)
                            .map(|(s, _)| C::NavigateLibraryFolder {
                                folder: s.as_ref().map(|s| s.spec()),
                            })
                    }
                    SetFolderIncluded(i) => b.entries.get(i).map(|v| C::SetPoolFolderIncluded {
                        folder: v.source.spec(),
                        track: b.track.clone(),
                        included: v.membership != Some("full"),
                    }),
                    LibraryPoolMenu => Some(C::SetLibraryPoolMenu { open: !b.pool_menu }),
                    LibraryLayout(grid) => Some(C::SetLibraryLayout {
                        layout: if grid { Layout::Grid } else { Layout::List },
                    }),
                    StopListen => Some(C::AuditionLibrarySample {
                        sample: None,
                        slice: None,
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
                                slice: v.first_matching_slice_index,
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
            LibraryMetadataSource => {
                let mut w = host.lock().unwrap();
                let Some(library) = w
                    .browser
                    .as_ref()
                    .and_then(|b| b.location.as_ref())
                    .map(|l| l.library.clone())
                else {
                    return;
                };
                let sources = w.detect_metadata_sources(&library).unwrap_or_default();
                let b = w.browser.as_mut().unwrap();
                b.show_pool_menu(true);
                b.metadata_choices = Some(sources);
                #[cfg(any(target_os = "macos", windows))]
                {
                    self.pool_popup_pending = true;
                }
                self.needs_redraw = true;
                return;
            }
            LibraryPickMetadataSource(index) => {
                let choice = {
                    let mut w = host.lock().unwrap();
                    let b = w.browser.as_mut().unwrap();
                    let sources = b.metadata_choices.take();
                    b.show_pool_menu(false);
                    b.location.as_ref().map(|l| {
                        (
                            l.library.clone(),
                            sources.and_then(|v| v[index]["source"].as_str().map(str::to_owned)),
                        )
                    })
                };
                choice.and_then(|(library, source)| {
                    let parent = self.window.as_deref()?;
                    match metadata_source_dialog(&host, parent, &library, source.as_deref()) {
                        Ok(id) => id.map(|preview_id| C::AttachMetadataSource {
                            library,
                            preview_id,
                        }),
                        Err(e) => {
                            rfd::MessageDialog::new()
                                .set_parent(parent)
                                .set_title("Metadata source unavailable")
                                .set_description(e)
                                .show();
                            None
                        }
                    }
                })
            }
            LibraryRefreshAll => {
                self.region_save_error = host.lock().unwrap().refresh_all_libraries().err();
                self.needs_redraw = true;
                return;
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
            LibraryLocate => (|| {
                let (library, name) = {
                    let w = host.lock().unwrap();
                    let l = w
                        .catalog
                        .get(&w.browser.as_ref()?.location.as_ref()?.library)
                        .ok()?;
                    (l.id.clone(), l.name.clone())
                };
                pick_library_folder(&format!("Locate folder for {name}"))
                    .map(|path| C::RelocateLibrary { library, path })
            })(),
            LibraryRemove => (|| {
                let (key, name) = {
                    let w = host.lock().unwrap();
                    let folder = w.browser.as_ref()?.location.as_ref()?;
                    let lib = w.catalog.get(&folder.library).ok()?;
                    (lib.id.clone(), lib.name.clone())
                };
                confirm_library_removal(self.window.as_deref()?, &name)
                    .then_some(C::RemoveLibrary { library: key })
            })(),
            LibraryRegister => pick_library_folder("Register or rescan an audio library")
                .map(|path| C::RegisterLibrary { path }),
            Menu | Dismiss => Some(C::SetFileMenu { open: a == Menu }),
            New => dest().map(|folder| C::NewProject { folder }),
            Open => chooser().pick_file().map(|path| C::OpenProject { path }),
            CleanUp => match self.project_command(C::CleanUpProject { confirm: None }) {
                Ok(report) => self
                    .window
                    .as_deref()
                    .filter(|win| roll_review::cleanup(win, &report))
                    .map(|_| C::CleanUpProject {
                        confirm: Some(report["review"].as_str().unwrap().to_owned()),
                    }),
                Err(e) => {
                    self.region_save_error = Some(e);
                    None
                }
            },
            SaveAs => dest().map(|folder| C::SaveProjectAs { folder }),
            PromptAudioTrackCount => {
                self.config.studio.library_search_focused = false;
                self.config.studio.grid_edit = None;
                self.config.studio.property_input = None;
                self.config.studio.file_menu = false;
                self.studio_open = true;
                self.config.studio.metadata_input =
                    Some(("audio_track_count".into(), String::new(), String::new()));
                self.needs_redraw = true;
                return;
            }
            CreateArrangementSectionAtPlayhead => {
                let seconds = self.transport_seconds();
                self.config.studio.metadata_input =
                    Some(("create_section".into(), seconds.to_string(), String::new()));
                self.studio_open = true;
                self.needs_redraw = true;
                return;
            }
            DeleteSelectedTracks => {
                self.prompt_delete_tracks();
                return;
            }
            AddSingleAudioTrack => Some(C::AddAudioTrack { name: None }),
            Import | ImportWav => source().map(|path| C::ImportAudio {
                path,
                as_wav: a == ImportWav,
            }),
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
                        available,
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
                            anchor: None,
                            asset_id,
                            track_id: t.id.clone(),
                            seconds: self.transport_seconds(),
                        })
                    }
                })
            }
        };
        let cmd = if matches!(a, HeaderLibraryIncluded(..) | HeaderInheritPool(..)) {
            cmd.map(|c| self.header_roll_command(c))
        } else {
            cmd
        };
        // An imported pool may refer to libraries never approved on this computer.
        // A checkbox can authorize only the folder the user actually chose.
        let cmd = match cmd {
            Some(C::SetPoolFolderIncluded {
                track,
                folder,
                included: true,
            }) => {
                let w = host.lock().unwrap();
                let unapproved = w
                    .resolved(track.as_deref(), None)
                    .is_ok_and(|(_, _, approved)| !approved);
                if unapproved {
                    let source = crate::projects::library::Source::parse(&folder).ok();
                    let label = source.as_ref().and_then(|s| {
                        w.catalog.get(&s.library).ok().map(|l| {
                            if s.path.is_empty() {
                                l.name.clone()
                            } else {
                                format!("{}/{}", l.name, s.path)
                            }
                        })
                    });
                    drop(w);
                    let Some(label) = label else { return };
                    let target = if track.is_some() { "track" } else { "song" };
                    let result = rfd::MessageDialog::new()
                        .set_title(format!("Use {label} for this {target}?"))
                        .set_description(format!("The saved pool is not approved on this computer. Replace the {target} pool with {label} only? Existing regions and files will stay unchanged."))
                        .set_buttons(rfd::MessageButtons::OkCancel)
                        .show();
                    (result == rfd::MessageDialogResult::Ok).then_some(C::SetLibraryPool {
                        track,
                        scope: vec![folder],
                        inherit: false,
                    })
                } else {
                    Some(C::SetPoolFolderIncluded {
                        track,
                        folder,
                        included: true,
                    })
                }
            }
            other => other,
        };
        if let Some(cmd) = cmd {
            let result = if matches!(
                cmd,
                C::AuditionProjectMedia { .. }
                    | C::SetMixVisualizer { .. }
                    | C::SetSampleEditorView { .. }
                    | C::SetEnergyMapView { .. }
                    | C::SetHarmonicView { .. }
            ) {
                self.session_command(cmd)
            } else {
                self.project_command(cmd)
            };
            if let Err(e) = result {
                self.region_save_error = Some(e.clone());
                rfd::MessageDialog::new()
                    .set_title("Project")
                    .set_description(e)
                    .show();
            }
        }
    }
}
