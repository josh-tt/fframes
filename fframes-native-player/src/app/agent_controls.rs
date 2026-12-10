use super::*;
use crate::{
    agent::{Chat, Event, References},
    session::{Reply, SessionCommand},
};
use serde_json::{Value, json};
use std::sync::mpsc;
#[derive(Default)]
pub(crate) struct AgentPanel {
    #[cfg(any(target_os = "macos", windows))]
    pub(super) inspector: super::inspector_web::InspectorWeb,
    #[cfg(any(target_os = "macos", windows))]
    pub(super) libraries: super::library_web::LibraryWeb,
    #[cfg(any(target_os = "macos", windows))]
    pub(super) editor_dock: super::library_web::LibraryWeb,
    #[cfg(any(target_os = "macos", windows))]
    pub(super) plugin_chain: super::library_web::LibraryWeb,
    #[cfg(any(target_os = "macos", windows))]
    pub(super) sample_editor_toolbar: super::library_web::LibraryWeb,
    #[cfg(any(target_os = "macos", windows))]
    pub(super) lower_editor_tabs: super::library_web::LibraryWeb,
    chat: Option<Chat>,
    error: Option<String>,
    last_undo: Option<String>,
    #[cfg(any(target_os = "macos", windows))]
    web: Option<wry::WebView>,
    pub(crate) wake: Option<winit::event_loop::EventLoopProxy<PlayerEvent>>,
    inbox: Option<mpsc::Receiver<String>>,
    checked_queue_handoff: bool,
    ready: bool,
    visible: bool,
    bounds: Option<[i32; 4]>,
}
impl AgentPanel {
    pub fn polling(&self) -> bool {
        self.chat.as_ref().is_some_and(|c| {
            c.run.is_some()
                || !c.history.paused && c.history.turns.iter().any(|t| t.status == "queued")
        })
    }
}
impl App<'_, '_> {
    // Keep the actual WebView (including its composer and scroll position), but
    // reopen history using the same queue handoff rules as any worker reload.
    pub(super) fn resume_agent_view(&mut self) {
        let had_chat = self.agent.chat.take().is_some();
        self.agent.checked_queue_handoff = false;
        if had_chat {
            if let Err(e) = self.init_chat() {
                self.agent.error = Some(e);
            }
            if let Some(chat) = &mut self.agent.chat {
                chat.dirty = true;
            }
        }
    }
    pub(super) fn replay_agent_activity(&mut self, id: &str, redo: bool) {
        if self.init_chat().is_ok()
            && let Some(chat) = self.agent.chat.as_mut()
            && let Some(t) = chat
                .history
                .turns
                .iter_mut()
                .find(|t| t.id == id && t.recorded)
        {
            t.committed = Some(redo);
            if let Err(e) = chat.save() {
                self.agent.error = Some(e)
            }
        }
    }
    fn init_chat(&mut self) -> Result<(), String> {
        if self.agent.chat.is_none() {
            let mut w = self
                .config
                .studio
                .workspace
                .as_ref()
                .ok_or("Open a song to chat")?
                .lock()
                .unwrap();
            let path = w
                .song()?
                .path
                .parent()
                .ok_or("Missing project folder")?
                .join("AgentChat.json");
            self.agent.chat = Some(match w.agent_queue_handoff.take() {
                Some(id) => Chat::open_after_reload(path, Some(&id))?,
                None => Chat::open(path)?,
            });
        }
        Ok(())
    }
    fn agent_state(&self) -> Value {
        let studio = &self.config.studio;
        let previews = studio
            .workspace
            .as_ref()
            .map(|w| w.lock().unwrap().processing.preview_labels());
        json!({"models":&*crate::agent::models::MODELS,"audio_previews":previews,"webview_ready":self.agent.ready,"history":self.agent.chat.as_ref().map(|c|&c.history),"error":self.agent.error,"undo":studio.workspace.as_ref().and_then(|w|w.lock().unwrap().agent_undo().map(str::to_owned)),"tracks":studio.arrangement.tracks.iter().enumerate().map(|(i,t)|format!("A{} {}",i+1,t.name)).collect::<Vec<_>>()})
    }
    pub(super) fn agent_command(&mut self, cmd: SessionCommand) -> Reply {
        use SessionCommand::*;
        if let SearchAgentLibraryFolders { query } = cmd {
            return Ok(self
                .config
                .studio
                .workspace
                .as_ref()
                .ok_or("Open a project")?
                .lock()
                .unwrap()
                .agent_folder_choices(&query, 40));
        }
        if let SearchRegionsBySampleName {
            query,
            asset_id,
            offset,
        } = cmd
        {
            let s = &self.config.studio;
            let w = s
                .workspace
                .as_ref()
                .ok_or("Open a project")?
                .lock()
                .unwrap();
            let names = w
                .song()?
                .doc
                .assets
                .iter()
                .map(|a| (a.id.as_str(), a.name.as_str()))
                .collect();
            return crate::agent::region_search::search(
                &s.arrangement,
                names,
                &query,
                asset_id.as_deref(),
                offset,
            );
        }
        self.init_chat()?;
        let studio = &self.config.studio;
        let playhead_seconds = self.transport_seconds();
        let snap = self.effective_snap();
        let cycle = studio.cycle_range.as_ref().map(
            |r| json!({"start_seconds":r.start,"end_seconds":r.end,"enabled":self.cycle_enabled,"beats":studio.cycle_beats}),
        );
        let chat = self.agent.chat.as_mut().unwrap();
        match cmd {
            GetAgentActivity { .. } => {
                let mut page = chat.activity(&cmd)?;
                let w = studio
                    .workspace
                    .as_ref()
                    .ok_or("Open a project")?
                    .lock()
                    .unwrap();
                for row in page["rows"].as_array_mut().into_iter().flatten() {
                    if let Ok(c) =
                        serde_json::from_value::<crate::agent::Citation>(row["reference"].clone())
                    {
                        row["available"] = json!(if let Some(id) = c.asset_id {
                            let song = w.song()?;
                            song.doc
                                .assets
                                .iter()
                                .any(|a| a.id == id && song.media.get(&a.name).is_some())
                        } else {
                            c.source.is_some_and(|s| w.catalog.indexed_path(&s).is_ok())
                        });
                    }
                    if let Some(id) = row["region_id"].as_str() {
                        let track = studio
                            .arrangement
                            .tracks
                            .iter()
                            .find(|t| t.regions.iter().any(|r| r.id == id));
                        row["region_available"] = json!(track.is_some());
                        row["track_name"] = json!(track.map(|t| &t.name));
                    }
                }
                return Ok(page);
            }
            AgentMediaCitation {
                turn,
                token,
                action,
            } => {
                let c = chat
                    .history
                    .turns
                    .iter()
                    .find(|t| t.id == turn)
                    .and_then(|t| {
                        t.citations
                            .get(&token)
                            .cloned()
                            .or_else(|| chat.activity_citation(&turn, &token))
                    })
                    .ok_or("Unknown citation in this turn")?;
                let (details, key) = studio
                    .workspace
                    .as_ref()
                    .ok_or("Open a project")?
                    .lock()
                    .unwrap()
                    .citation_details(&c)?;
                if action == "details" {
                    return Ok(details);
                }
                let source = c.source.as_ref();
                let command = match action.as_str() {
                    "project" => InspectProjectMedia {
                        key: Some(key.ok_or("Sample is no longer in Project Media")?),
                    },
                    "audition" if c.asset_id.is_some() => AuditionProjectMedia {
                        key: Some(key.ok_or("Sample is no longer in Project Media")?),
                    },
                    "audition" if !c.folder => {
                        let src = source.ok_or("No library source")?;
                        AuditionLibrarySample {
                            sample: Some(src.spec()),
                            slice: None,
                            track: None,
                            scope: vec![src.library.clone()],
                        }
                    }
                    "library" if details["library_available"] == true => {
                        let src = source.unwrap();
                        self.session_command(SetMediaTab {
                            tab: "libraries".into(),
                        })?;
                        if c.folder {
                            NavigateLibraryFolder {
                                folder: Some(src.spec()),
                            }
                        } else {
                            let mut parent = src.clone();
                            let (dir, leaf) = src.path.rsplit_once('/').unwrap_or(("", &src.path));
                            parent.path = dir.to_owned();
                            let shared = self.config.studio.workspace.as_ref().unwrap();
                            let mut w = shared.lock().unwrap();
                            w.navigate_folder(Some(parent))?;
                            let browser = w.browser.as_mut().ok_or("Open Libraries first")?;
                            browser.query = leaf.to_owned();
                            browser.selected = Some(src.clone());
                            browser.scroll = 0.;
                            w.refresh_browser()?;
                            self.needs_redraw = true;
                            return Ok(json!({"selected":src}));
                        }
                    }
                    _ => return Err("Citation action unavailable".into()),
                };
                return self.session_command(command);
            }
            ListAgentTurnRegions { turn } => {
                let turn = chat
                    .history
                    .turns
                    .iter()
                    .find(|t| t.id == turn && t.status == "complete")
                    .ok_or("Unknown completed Agent turn")?;
                let w = studio
                    .workspace
                    .as_ref()
                    .ok_or("Open a project")?
                    .lock()
                    .unwrap();
                let names: std::collections::HashMap<_, _> = w
                    .song()?
                    .doc
                    .assets
                    .iter()
                    .map(|a| (a.id.as_str(), a.name.as_str()))
                    .collect();
                let mut rows = Vec::new();
                let mut missing = turn.affected.clone();
                for (i, t) in studio.arrangement.tracks.iter().enumerate() {
                    for r in &t.regions {
                        if !missing.remove(&r.id) {
                            continue;
                        }
                        rows.push(json!({"id":r.id,"group":turn.region_changes.get(&r.id).map(String::as_str).unwrap_or("Changed"),
                            "track":format!("A{} {}",i+1,t.name),"sample":names.get(r.sample.as_str()).copied().unwrap_or(&r.sample),
                            "start_seconds":r.start,"position":studio.arrangement.music.map(|m|m.position(r.start)), "available":true}));
                    }
                }
                for id in missing {
                    rows.push(json!({"id":id,"group":turn.region_changes.get(&id).map(String::as_str).unwrap_or("Changed"),"available":false}));
                }
                return Ok(json!({"rows":rows}));
            }
            GetAgentChat => (),
            SetAgentComposer {
                provider,
                model,
                effort,
                speed,
                plan,
            } => {
                let next = chat
                    .history
                    .composer
                    .clone()
                    .updated(provider, model, effort, speed, plan)?;
                let old = std::mem::replace(&mut chat.history.composer, next);
                if let Err(e) = chat.save() {
                    chat.history.composer = old;
                    return Err(e);
                }
            }
            SendAgentMessage {
                text,
                provider,
                model,
                effort,
                speed,
                plan,
            } => {
                let composer = crate::agent::Composer::default().updated(
                    Some(provider),
                    Some(model),
                    effort,
                    speed,
                    Some(plan),
                )?;
                let mut refs = References::capture(
                    &text,
                    &studio.arrangement,
                    &studio.selection,
                    cycle,
                    None,
                )?;
                refs.playhead_seconds = Some(playhead_seconds);
                refs.snap = snap;
                refs.capture_libraries(&text, studio.workspace.as_ref().unwrap(), None)?;
                chat.enqueue_turn(text, composer, refs, None)?;
            }
            ImplementAgentPlan { id } => {
                let t = chat
                    .history
                    .turns
                    .iter()
                    .find(|t| {
                        t.id == id
                            && t.plan
                            && t.region_list_from.is_none()
                            && t.status == "complete"
                    })
                    .ok_or("No completed plan")?
                    .clone();
                if t.plan_base.as_ref() != Some(&crate::agent::fingerprint(&studio.arrangement)) {
                    return Err("The song changed since this plan. Ask for an updated plan.".into());
                }
                chat.enqueue_turn(
                    format!("Implement this plan:\n{}", t.answer),
                    crate::agent::Composer {
                        plan: false,
                        ..t.requested_composer()
                    },
                    t.refs.clone(),
                    Some(&t),
                )?;
            }
            RemoveQueuedAgentMessage { id } => {
                let i = chat
                    .history
                    .turns
                    .iter()
                    .position(|t| t.id == id && t.status == "queued")
                    .ok_or("Message is no longer queued")?;
                chat.history.turns.remove(i);
                if !chat.history.turns.iter().any(|t| t.status == "queued") {
                    chat.history.paused = false;
                }
                chat.save()?;
            }
            EditQueuedAgentMessage { id, text } => {
                if text.trim().is_empty() || text.len() > 32000 {
                    return Err("Invalid message length".into());
                }
                let t = chat
                    .history
                    .turns
                    .iter_mut()
                    .find(|t| t.id == id && t.status == "queued")
                    .ok_or("Message is no longer queued")?;
                let prior = t.refs.clone();
                t.refs = References::capture(
                    &text,
                    &studio.arrangement,
                    &studio.selection,
                    cycle,
                    Some((&t.text, &t.refs)),
                )?;
                t.refs.playhead_seconds = prior.playhead_seconds;
                t.refs.snap = prior.snap;
                t.refs.capture_libraries(
                    &text,
                    studio.workspace.as_ref().unwrap(),
                    Some(&prior),
                )?;
                t.text = text;
                chat.save()?;
            }
            StopAgentTurn => {
                if let Some(r) = chat.run.take() {
                    if let Some(t) = chat.history.turns.iter_mut().find(|t| t.id == r.id) {
                        t.elapsed_ms = Some(r.started.elapsed().as_millis() as u64);
                        t.status = "stopped".into();
                    }
                }
                chat.history.paused = chat.history.turns.iter().any(|t| t.status == "queued");
                chat.save()?;
            }
            ResumeAgentQueue => {
                chat.history.paused = false;
                chat.save()?;
            }
            UndoAgentTurn { id } => {
                if studio
                    .workspace
                    .as_ref()
                    .is_none_or(|w| w.lock().unwrap().agent_undo() != Some(id.as_str()))
                {
                    return Err("A different edit is next in undo history".into());
                }
                self.apply_history(Direction::Undo);
                if let Some(err) = &self.region_save_error {
                    return Err(err.clone());
                }
            }
            _ => return Err("Unknown Agent action".into()),
        }
        Ok(self.agent_state())
    }
    fn poll_turn(&mut self) {
        let Some(mut chat) = self.agent.chat.take() else {
            return;
        };
        if let Some(run) = &chat.run {
            let i = chat
                .history
                .turns
                .iter()
                .position(|t| t.id == run.id)
                .unwrap();
            let mut done = None;
            while let Ok(e) = run.events.try_recv() {
                match e {
                    Event::Activity(a) => {
                        let t = &mut chat.history.turns[i];
                        t.activity.push(a);
                        t.tool_count = t.activity.len();
                    }
                    Event::ProviderInfo(model, effort, speed) => {
                        let t = &mut chat.history.turns[i];
                        if let Some(m) = model {
                            t.model = m;
                        }
                        if effort.is_some() {
                            t.reasoning_effort = effort;
                        }
                        if speed.is_some() {
                            t.speed = speed;
                        }
                    }
                    Event::Answer(a) => chat.history.turns[i].answer = a,
                    Event::ProviderApiMs(ms) => {
                        let t = &mut chat.history.turns[i];
                        if t.settings.unwrap_or_default().tool_timing {
                            t.provider_api_ms = Some(ms);
                        }
                    }
                    Event::Usage(usage) => {
                        let t = &mut chat.history.turns[i];
                        if t.settings.unwrap_or_default().token_logging {
                            t.token_usage = Some(usage);
                        }
                    }
                    Event::Done(result) => done = Some(result),
                }
                chat.dirty = true;
            }
            if let Some(result) = done {
                let result = result.and_then(|_| {
                    if self
                        .config
                        .studio
                        .workspace
                        .as_ref()
                        .is_none_or(|w| w.lock().unwrap().reload)
                    {
                        return Err("Project is changing. Draft discarded.".into());
                    }
                    let mut draft = run.draft.lock().unwrap();
                    let turn = &mut chat.history.turns[i];
                    turn.audio_previews = draft.audio_previews.clone();
                    turn.region_search = draft.region_search.clone();
                    for part in turn.answer.split("{{ref:").skip(1) {
                        if let Some((token, _)) = part.split_once("}}")
                            && let Some(c) = draft.citations.get(token)
                        {
                            turn.citations.insert(token.to_owned(), c.clone());
                        }
                    }
                    let changes = draft.changes(&self.config.studio.arrangement)?;
                    if draft.media_edit
                        || ((draft.structural_edit
                            || draft.mixer_changed
                            || draft.metadata_changed
                            || !changes.is_empty())
                            && crate::agent::fingerprint(&draft.base)
                                != crate::agent::fingerprint(&draft.song))
                    {
                        if draft.structural_edit {
                            let mut workspace = self
                                .config
                                .studio
                                .workspace
                                .as_ref()
                                .unwrap()
                                .lock()
                                .unwrap();
                            if draft.media_edit {
                                let mut media = draft.media.take().ok_or("Missing staged media")?;
                                if !media.commit(&mut workspace, &draft.song, draft.duration)? {
                                    return Ok(());
                                }
                            } else {
                                workspace.save_structural_edit(&draft.song, draft.duration)?;
                            }
                            workspace.restored_track_selection = draft.selected_tracks.clone();
                            if draft.selection_changed {
                                workspace.restored_region_selection = Some(draft.selected.clone());
                            }
                            self.remember_transport(&mut workspace);
                        } else if draft.mixer_changed
                            && !draft.metadata_changed
                            && changes.is_empty()
                        {
                            self.commit_mixer(draft.song.clone())?;
                        } else if !self.commit_arrangement(draft.song.clone(), changes) {
                            return Err(self
                                .region_save_error
                                .clone()
                                .unwrap_or_else(|| "Could not apply turn".into()));
                        }
                        self.config
                            .studio
                            .workspace
                            .as_ref()
                            .unwrap()
                            .lock()
                            .unwrap()
                            .mark_agent_edit(run.id.clone());
                        chat.history.turns[i].committed = Some(true);
                        let groups = draft.region_change_groups();
                        chat.history.turns[i].affected = groups.keys().cloned().collect();
                        chat.history.turns[i].region_changes = groups;
                    }
                    if !draft.structural_edit
                        && let Some(ids) = &draft.selected_tracks
                    {
                        self.select_tracks(ids)?;
                    }
                    if draft.selection_changed && !draft.structural_edit {
                        let s = &mut self.config.studio;
                        s.selected_section = None;
                        s.set_region_selection(draft.selected.clone());
                        (self.config.on_selection)(&s.arrangement, &s.selection);
                        self.needs_redraw = true;
                    }
                    Ok(())
                });
                chat.history.turns[i].elapsed_ms = Some(run.started.elapsed().as_millis() as u64);
                match result {
                    Ok(()) => chat.history.turns[i].status = "complete".into(),
                    Err(e) => {
                        chat.history.turns[i].status = "failed".into();
                        chat.history.turns[i].activity.push(e);
                        chat.history.paused =
                            chat.history.turns.iter().any(|t| t.status == "queued");
                    }
                }
                chat.run.take();
                if let Err(e) = chat.save() {
                    self.agent.error = Some(e);
                    chat.history.paused = true
                } else if chat.history.turns[i].status == "complete"
                    && !chat.history.paused
                    && let Some(next) = chat.history.turns.iter().find(|t| t.status == "queued")
                    && let Some(w) = &self.config.studio.workspace
                {
                    let mut w = w.lock().unwrap();
                    if w.reload {
                        w.agent_queue_handoff = Some(next.id.clone());
                    }
                }
            }
        }
        let ready_duration = if chat.run.is_none()
            && !chat.history.paused
            && chat.history.turns.iter().any(|t| t.status == "queued")
        {
            self.config.studio.workspace.as_ref().and_then(|w| {
                let w = w.lock().unwrap();
                if w.reload {
                    None
                } else {
                    w.song().ok().map(|song| song.doc.duration_seconds)
                }
            })
        } else {
            None
        };
        if let Some(duration) = ready_duration
            && let Err(e) = chat.start(
                &self.config.studio.arrangement,
                duration,
                self.config.studio.workspace.as_ref().unwrap().clone(),
            )
        {
            if let Some(t) = chat.history.turns.iter_mut().find(|t| t.status == "queued") {
                t.status = "failed".into();
                t.elapsed_ms = Some(0);
                t.activity.push(e);
            }
            chat.history.paused = chat.history.turns.iter().any(|t| t.status == "queued");
            if let Err(e) = chat.save() {
                self.agent.error = Some(e)
            }
        }
        self.agent.chat = Some(chat);
    }
    pub(super) fn tick_agent(&mut self) {
        // The next message must also start when the sidebar is hidden.
        if !std::mem::replace(&mut self.agent.checked_queue_handoff, true)
            && self.agent.chat.is_none()
            && self
                .config
                .studio
                .workspace
                .as_ref()
                .is_some_and(|w| w.lock().unwrap().agent_queue_handoff.is_some())
            && let Err(e) = self.init_chat()
        {
            self.agent.error = Some(e);
        }
        #[cfg(any(target_os = "macos", windows))]
        {
            let panel = self
                .studio_layout()
                .filter(|_| self.studio_open && self.config.studio.state.agent_open)
                .and_then(|l| l.agent_panel());
            if let Some(r) = panel {
                let coords = [
                    r.left.round() as i32,
                    r.top.round() as i32,
                    r.width().round() as i32,
                    r.height().round() as i32,
                ];
                let bounds = wry::Rect {
                    position: wry::dpi::LogicalPosition::new(coords[0], coords[1]).into(),
                    size: wry::dpi::LogicalSize::new(coords[2] as u32, coords[3] as u32).into(),
                };
                if self.agent.web.is_none()
                    && self.agent.bounds.is_none()
                    && let Some(window) = &self.window
                {
                    let (tx, rx) = mpsc::channel();
                    self.agent.inbox = Some(rx);
                    let wake = self.agent.wake.clone();
                    #[cfg(target_os = "macos")]
                    let builder = wry::WebViewBuilder::new()
                        .with_html(include_str!("../../agent-ui/bundle.html"))
                        .with_navigation_handler(|url| url == "about:blank");
                    #[cfg(windows)]
                    let mut context = wry::WebContext::new(
                        crate::projects::preferences()
                            .ok()
                            .map(|p| p.join("AgentWebView")),
                    );
                    #[cfg(windows)]
                    let builder = wry::WebViewBuilder::new_with_web_context(&mut context)
                        .with_custom_protocol("ffagent".into(), |_, request| {
                            let (status, body): (u16, &'static [u8]) =
                                if request.uri().path() == "/index.html" {
                                    (200, include_bytes!("../../agent-ui/bundle.html"))
                                } else {
                                    (404, b"")
                                };
                            wry::http::Response::builder()
                                .status(status)
                                .header("Content-Type", "text/html; charset=utf-8")
                                .body(std::borrow::Cow::Borrowed(body))
                                .expect("static HTML response")
                        })
                        .with_url("ffagent://localhost/index.html")
                        .with_navigation_handler(|url| {
                            matches!(
                                url.as_str(),
                                "http://ffagent.localhost/index.html"
                                    | "ffagent://localhost/index.html"
                            )
                        });
                    let web = builder
                        .with_bounds(bounds)
                        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
                        .with_ipc_handler(move |r| {
                            let _ = tx.send(r.body().clone());
                            if let Some(w) = &wake {
                                let _ = w.send_event(PlayerEvent::AgentWake);
                            }
                        })
                        .build_as_child(window.as_ref());
                    match web {
                        Ok(web) => self.agent.web = Some(web),
                        Err(e) => {
                            let message = format!(
                                "Could not open Agent webview: {e}. On Windows, check the Microsoft Edge WebView2 Runtime."
                            );
                            eprintln!("{message}");
                            self.agent.error = Some(message.clone());
                            self.region_save_error = Some(message);
                        }
                    }
                }
                if let Some(web) = &self.agent.web {
                    if self.agent.bounds != Some(coords) {
                        let _ = web.set_bounds(bounds);
                    }
                    if !self.agent.visible {
                        let _ = web.set_visible(true);
                    }
                }
                self.agent.bounds = Some(coords);
                self.agent.visible = true;
            } else if self.agent.visible {
                if let Some(w) = &self.agent.web {
                    let _ = w.set_visible(false);
                }
                self.agent.visible = false;
            }
        }
        let mut publish = false;
        while let Some(s) = self.agent.inbox.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.agent.ready = true;
            match serde_json::from_str::<SessionCommand>(&s) {
                Ok(c) => {
                    if let SessionCommand::SearchAgentLibraryFolders { ref query } = c {
                        let q = query.clone();
                        let rows = self.agent_command(c).unwrap_or_else(|_| json!([]));
                        #[cfg(any(target_os = "macos", windows))]
                        if let Some(web) = &self.agent.web {
                            let _ = web.evaluate_script(&format!(
                                "window.agentFolders?.({},{})",
                                json!(q),
                                rows
                            ));
                        }
                        continue;
                    }
                    if let SessionCommand::SearchRegionsBySampleName {
                        ref query,
                        ref asset_id,
                        offset,
                    } = c
                    {
                        let key = json!([query, asset_id, offset]);
                        let result = self.agent_command(c).unwrap_or_else(|e| json!({"error":e}));
                        #[cfg(any(target_os = "macos", windows))]
                        if let Some(web) = &self.agent.web {
                            let _=web.evaluate_script(&format!("window.dispatchEvent(new CustomEvent('region-search',{{detail:[{key},{result}]}}))"));
                        }
                        continue;
                    }
                    if let SessionCommand::GetAgentActivity {
                        ref turn_id,
                        group,
                        offset,
                        ..
                    } = c
                    {
                        let key = json!([turn_id, group, offset]);
                        let result = self.agent_command(c).unwrap_or_else(|e| json!({"error":e}));
                        #[cfg(any(target_os = "macos", windows))]
                        if let Some(web) = &self.agent.web {
                            let _=web.evaluate_script(&format!("window.dispatchEvent(new CustomEvent('agent-activity',{{detail:[{key},{result}]}}))"));
                        }
                        continue;
                    }
                    if let SessionCommand::ListAgentTurnRegions { ref turn } = c {
                        let key = json!(turn);
                        let result = self.agent_command(c).unwrap_or_else(|e| json!({"error":e}));
                        #[cfg(any(target_os = "macos", windows))]
                        if let Some(web) = &self.agent.web {
                            let _=web.evaluate_script(&format!("window.dispatchEvent(new CustomEvent('turn-regions',{{detail:[{key},{result}]}}))"));
                        }
                        continue;
                    }
                    if let SessionCommand::AgentMediaCitation {
                        ref turn,
                        ref token,
                        ref action,
                    } = c
                        && action == "details"
                    {
                        let key = json!([turn, token]);
                        let result = self.agent_command(c).unwrap_or_else(|e| json!({"error":e}));
                        #[cfg(any(target_os = "macos", windows))]
                        if let Some(web) = &self.agent.web {
                            let _=web.evaluate_script(&format!("window.dispatchEvent(new CustomEvent('citation-detail',{{detail:[{key},{result}]}}))"));
                        }
                        continue;
                    }
                    let submitted = matches!(
                        c,
                        SessionCommand::SendAgentMessage { .. }
                            | SessionCommand::EditQueuedAgentMessage { .. }
                    );
                    let result = if matches!(
                        c,
                        SessionCommand::Seek { .. }
                            | SessionCommand::RevealRegion { .. }
                            | SessionCommand::ShowAudioProcessingResult { .. }
                    ) {
                        self.session_command(c)
                    } else {
                        self.agent_command(c)
                    };
                    #[cfg(any(target_os = "macos", windows))]
                    if submitted && let Some(web) = &self.agent.web {
                        let _ = web.evaluate_script(&format!(
                            "window.agentSubmitted?.({})",
                            result.is_ok()
                        ));
                    }
                    self.agent.error = result.err();
                }
                Err(e) => self.agent.error = Some(e.to_string()),
            }
            publish = true;
        }
        self.poll_turn();
        let undo = self
            .config
            .studio
            .workspace
            .as_ref()
            .and_then(|w| w.lock().unwrap().agent_undo().map(str::to_owned));
        publish |= self.agent.last_undo != undo;
        self.agent.last_undo = undo;
        if let Some(c) = &mut self.agent.chat {
            publish |= std::mem::take(&mut c.dirty);
        }
        #[cfg(any(target_os = "macos", windows))]
        if publish && let Some(web) = &self.agent.web {
            let _ = web.evaluate_script(&format!("window.agentState?.({})", self.agent_state()));
        }
    }
}
