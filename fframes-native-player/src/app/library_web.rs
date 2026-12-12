//! The library webview owns presentation. Rust retains the catalog, query, selection and edits.
use super::*;
use crate::projects::{
    MenuAction as A,
    library::{LibraryLayout, Source},
};
use serde_json::{Value, json};
use std::sync::mpsc;

#[derive(Default)]
pub(super) struct LibraryWeb {
    web: Option<wry::WebView>,
    rx: Option<mpsc::Receiver<String>>,
    bounds: Option<[i32; 4]>,
    failed: bool,
    ready: bool,
    first: usize,
    last: usize,
    ack: u64,
    scroll_ack: u64,
    project_rows: Option<std::sync::Arc<String>>,
    project_scroll_ack: u64,
    project_ack: u64,
    index_detail: Option<(usize, Source)>,
    previous: String,
    sampled: Option<Instant>,
}
impl LibraryWeb {
    fn hide(&mut self) {
        if self.bounds.take().is_some() {
            if let Some(web) = &self.web {
                let _ = web.set_visible(false);
            }
            self.previous.clear();
        }
    }

    fn mount(
        &mut self,
        window: Option<&Window>,
        wake: Option<winit::event_loop::EventLoopProxy<PlayerEvent>>,
        coords: [i32; 4],
        initial_script: &str,
    ) -> bool {
        let Some(window) = window else { return false };
        let panel = self;
        let bounds = wry::Rect {
            position: wry::dpi::LogicalPosition::new(coords[0], coords[1]).into(),
            size: wry::dpi::LogicalSize::new(coords[2] as u32, coords[3] as u32).into(),
        };
        if panel.web.is_none() && !panel.failed {
            let (tx, rx) = mpsc::channel();
            #[cfg(windows)]
            let mut ctx = wry::WebContext::new(
                crate::projects::preferences()
                    .ok()
                    .map(|p| p.join("AgentWebView")),
            );
            #[cfg(windows)]
            let builder = wry::WebViewBuilder::new_with_web_context(&mut ctx);
            #[cfg(target_os = "macos")]
            let builder = wry::WebViewBuilder::new();
            match builder
                .with_html(include_str!("../../agent-ui/libraries.html"))
                .with_initialization_script(initial_script)
                .with_bounds(bounds)
                .with_navigation_handler(|url| url == "about:blank")
                .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
                .with_ipc_handler(move |m| {
                    if m.body().len() < 16384 {
                        let _ = tx.send(m.body().clone());
                        if let Some(w) = &wake {
                            let _ = w.send_event(PlayerEvent::AgentWake);
                        }
                    }
                })
                .build_as_child(window)
            {
                Ok(web) => {
                    panel.web = Some(web);
                    panel.rx = Some(rx);
                }
                Err(e) => {
                    panel.failed = true;
                    eprintln!("Using native Libraries after webview error: {e}");
                }
            }
        }
        let Some(web) = &panel.web else { return false };
        if panel.bounds != Some(coords) {
            let _ = web.set_bounds(bounds);
            if panel.bounds.is_none() {
                let _ = web.set_visible(true);
            }
            panel.bounds = Some(coords);
        }
        true
    }
}

fn same_input(a: &Value, b: &Value) -> bool {
    ["asset", "region", "library", "slice", "start", "end"]
        .into_iter()
        .all(|key| a[key] == b[key])
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MediaPane {
    Libraries,
    Chain,
    Controls,
    Toolbar,
}

impl super::agent_controls::AgentPanel {
    fn media_web(&mut self, pane: MediaPane) -> &mut LibraryWeb {
        match pane {
            MediaPane::Libraries => &mut self.libraries,
            MediaPane::Chain => &mut self.plugin_chain,
            MediaPane::Controls => &mut self.editor_dock,
            MediaPane::Toolbar => &mut self.sample_editor_toolbar,
        }
    }
}

impl App<'_, '_> {
    fn open_editor_plugin_menu(
        &mut self,
        host: &std::sync::Arc<std::sync::Mutex<crate::projects::Workspace>>,
        kind: &'static str,
        event: &Value,
        bounds: [i32; 4],
    ) {
        self.project_menu_action(A::ProcessAction(kind, 0));
        let candidates = host
            .lock()
            .unwrap()
            .sample_editor()
            .and_then(|b| b.plugin_candidates.clone());
        if let (Some(menu), Some(window), Some(candidates)) =
            (&mut self.native_menu, &self.window, candidates)
        {
            let position = |field: &str, start: i32, span: i32| {
                start as f64 + event[field].as_f64().unwrap_or(8.).clamp(0., span as f64)
            };
            menu.plugins(
                window,
                &candidates,
                position("x", bounds[0], bounds[2]),
                position("y", bounds[1], bounds[3]),
            );
        }
    }

    pub(super) fn tick_lower_editor_tabs(&mut self) {
        let rect = self
            .studio_layout()
            .filter(|_| {
                self.studio_open
                    && self.config.studio.workspace.is_some()
                    && !self.config.studio.file_menu
            })
            .and_then(|l| l.lower_editor_tab_bounds());
        let panel = &mut self.agent.lower_editor_tabs;
        let Some(r) = rect else {
            panel.hide();
            return;
        };
        let coords = [
            r.left as i32,
            r.top as i32,
            r.width() as i32,
            r.height() as i32,
        ];
        if !panel.mount(
            self.window.as_deref(),
            self.agent.wake.clone(),
            coords,
            "window.lowerEditorTabs = true;",
        ) {
            return;
        }
        let mut action = None;
        for message in panel.rx.iter().flat_map(|rx| rx.try_iter()) {
            let Ok(v) = serde_json::from_str::<Value>(&message) else {
                continue;
            };
            match v["op"].as_str() {
                Some("ready") => panel.ready = true,
                Some("lower-editor-tab") => {
                    action = match v["tab"].as_str() {
                        Some("harmony") => Some(A::HarmonyStage),
                        Some("sample") => Some(A::SampleStage),
                        _ => None,
                    };
                }
                _ => {}
            }
        }
        if let Some(action) = action {
            self.project_menu_action(action);
        }
        let panel = &mut self.agent.lower_editor_tabs;
        let active = if self.config.studio.sample_stage.open {
            "sample"
        } else {
            "harmony"
        };
        if panel.ready
            && panel.previous != active
            && let Some(web) = &panel.web
        {
            let snapshot = json!({"tab":"lower-editor","active":active});
            if web
                .evaluate_script(&format!("window.libraryUpdate({snapshot})"))
                .is_ok()
            {
                panel.previous = active.into();
            }
        }
    }

    pub(super) fn tick_library_web(&mut self, pane: MediaPane) {
        let editor = pane != MediaPane::Libraries;
        let host = self.config.studio.workspace.clone();
        let rect = if editor {
            self.studio_layout()
                .filter(|_| {
                    self.studio_open
                        && self.config.studio.sample_stage.open
                        && !self.config.studio.file_menu
                })
                .and_then(|l| match pane {
                    MediaPane::Chain => l.plugin_chain_panel(),
                    MediaPane::Toolbar => l.sample_editor_toolbar(),
                    _ => l.editor_dock_with_settings(self.config.studio.sample_settings_open()),
                })
        } else {
            self.studio_layout()
                .filter(|_| self.studio_open && !self.config.studio.file_menu)
                .and_then(|l| l.media_panel())
                .filter(|_| {
                    host.as_ref().is_some_and(|w| {
                        w.lock().unwrap().left_browser().is_none_or(|b| {
                            !b.corpus_open
                                && (!b.processing_open || b.editor)
                                && b.inspection.is_null()
                                && b.match_search.is_null()
                                && !b.inline_pool_menu()
                        })
                    })
                })
        };
        let wake = self.agent.wake.clone();
        let panel = self.agent.media_web(pane);
        let Some((r, host)) = rect.zip(host) else {
            panel.hide();
            if !editor {
                self.config.studio.library_web_visible = false;
            }
            return;
        };
        let coords = [
            r.left as i32,
            r.top as i32,
            (r.width() as i32 - 4).max(1),
            (r.height() as i32).max(1),
        ];
        if !panel.mount(self.window.as_deref(), wake, coords, "") {
            return;
        }
        if !editor {
            self.config.studio.library_web_visible = panel.ready;
        }
        let mut dirty = false;
        while let Some(m) = self
            .agent
            .media_web(pane)
            .rx
            .as_ref()
            .and_then(|r| r.try_recv().ok())
        {
            let Ok(v) = serde_json::from_str::<Value>(&m) else {
                continue;
            };
            dirty = true;
            let i = v["i"].as_u64().unwrap_or(u64::MAX) as usize;
            let row = || {
                let w = host.lock().unwrap();
                let e = w.browser.as_ref()?.entries.get(i)?;
                let s: Source = serde_json::from_value(v["source"].clone()).ok()?;
                (e.source == s).then_some(s)
            };
            let op = v["op"].as_str().unwrap_or("");
            if op == "ready" {
                let panel = self.agent.media_web(pane);
                panel.ready = true;
                panel.project_rows = None;
                panel.last = 32;
                continue;
            }
            if pane == MediaPane::Toolbar && op == "editor-window" {
                match v["action"].as_str() {
                    Some("expand") => self.project_menu_action(A::ExpandSampleStage),
                    Some("close") => self.project_menu_action(A::CloseSampleStage),
                    _ => {}
                }
                continue;
            }
            if pane == MediaPane::Toolbar && op == "open-library-sample" {
                self.project_menu_action(A::ProcessView("library_file"));
                continue;
            }
            if pane == MediaPane::Toolbar && op == "import-project-sample" {
                self.project_menu_action(A::Import);
                continue;
            }
            if pane == MediaPane::Toolbar && op == "open-project-sample" {
                if let (Some(menu), Some(window)) = (&mut self.native_menu, &self.window) {
                    let assets = host
                        .lock()
                        .unwrap()
                        .song()
                        .ok()
                        .map(|song| {
                            song.doc
                                .assets
                                .iter()
                                .map(|a| (a.name.clone(), a.id.clone()))
                                .collect()
                        })
                        .unwrap_or_default();
                    menu.project_samples(
                        window,
                        assets,
                        coords[0] as f64 + v["x"].as_f64().unwrap_or(0.),
                        coords[1] as f64 + v["y"].as_f64().unwrap_or(0.),
                    );
                }
                continue;
            }
            if pane == MediaPane::Toolbar && op == "sample-display-options" {
                let mut w = host.lock().unwrap();
                if w.select_editor().is_err() {
                    continue;
                }
                let Some(b) = w.browser.as_ref() else {
                    continue;
                };
                if b.processing_input != v["input"] {
                    continue;
                }
                let stage = &mut self.config.studio.sample_stage;
                if let Some(all) = v["allParameters"].as_bool() {
                    stage.show_all_parameters = all;
                    if !all {
                        stage.parameter_filter.clear();
                    }
                }
                if let Some(query) = v["parameterFilter"].as_str() {
                    stage.parameter_filter = query.chars().take(120).collect();
                }
                if let Some(index) = v["output"].as_u64()
                    && let Some(job) = b.processing_state["id"].as_str()
                    && b.processing_state["result"]["outputs"]
                        .get(index as usize)
                        .is_some()
                {
                    stage.preview_output = Some((job.into(), index as usize));
                }
                continue;
            }
            if pane == MediaPane::Chain && op == "select-primary-plugin" {
                let mut w = host.lock().unwrap();
                if w.select_editor().is_ok()
                    && let Some(b) = &mut w.browser
                    && b.processing_input == v["input"]
                {
                    b.plugin_info["selected_fx"] = Value::Null;
                }
                continue;
            }
            if editor && op == "sample-automation" {
                self.region_save_error = self
                    .sample_automation(v["action"].as_str().unwrap_or(""), v["value"].as_str())
                    .err();
                continue;
            }
            if editor && op == "focus-param" {
                if let (Some(stage), Some(key)) = (v["stage"].as_u64(), v["param"].as_str()) {
                    let w = host.lock().unwrap();
                    if w.sample_editor()
                        .is_some_and(|b| b.processing_input == v["input"])
                    {
                        let view = &mut self.config.studio.sample_stage;
                        let next = Some((stage as usize, key.into()));
                        if view.focus != next {
                            view.selected = None;
                            view.shape_range = None;
                        }
                        view.focus = next;
                        self.needs_redraw = true;
                    }
                }
                continue;
            }
            if editor && op == "bind" {
                if let Some(input) = self.stage_processing_input() {
                    self.region_save_error = self
                        .project_command(
                            crate::session::SessionCommand::SetAudioProcessingBrowser {
                                open: true,
                                input: Some(input.to_string()),
                                other: None,
                            },
                        )
                        .err();
                    if self.region_save_error.is_none() && v["next"] == "plugins" {
                        self.open_editor_plugin_menu(&host, "plugins", &v, coords);
                    } else if self.region_save_error.is_none() && v["next"] == "listen" {
                        self.project_menu_action(A::ProcessView("listen"));
                    } else if self.region_save_error.is_none() && pane == MediaPane::Toolbar {
                        if v["next"] == "other" {
                            self.project_menu_action(A::ProcessView("other"));
                        } else if let Some(k) = [
                            "hpss",
                            "sines",
                            "transients",
                            "nmf",
                            "nmf_cross",
                            "audio_transport",
                            "nmf_filter",
                            "nmf_morph",
                            "custom",
                        ]
                        .into_iter()
                        .find(|k| v["next"] == *k)
                        {
                            self.project_menu_action(A::ProcessAction(k, 0));
                        }
                    }
                }
                continue;
            }
            if editor && op == "dismiss-plugin-search" {
                if self
                    .config
                    .studio
                    .metadata_input
                    .as_ref()
                    .is_some_and(|(kind, _, _)| kind == "plugin_search")
                {
                    self.config.studio.metadata_input = None;
                }
                continue;
            }
            if editor && !matches!(op, "editor" | "field") {
                continue;
            }
            if !editor && matches!(op, "editor" | "field") {
                continue;
            }
            if editor && let Some(seq) = v["seq"].as_u64() {
                self.agent.media_web(pane).ack = seq;
            }
            let tab = {
                let mut w = host.lock().unwrap();
                if editor {
                    if self.stage_processing_input().as_ref().is_some_and(|i| {
                        w.sample_editor()
                            .is_none_or(|b| !same_input(i, &b.processing_input))
                    }) || w.select_editor().is_err()
                    {
                        continue;
                    }
                } else if w.media_tab() == "editor" && !matches!(op, "range" | "tab") {
                    let libraries = w.left_browser().is_some();
                    if w.select_media_tab(libraries).is_err() {
                        continue;
                    }
                }
                w.media_tab()
            };
            if op == "tab" {
                if let Some(t @ ("project" | "editor" | "libraries")) = v["tab"].as_str() {
                    self.region_save_error = self
                        .project_command(crate::session::SessionCommand::SetMediaTab {
                            tab: t.into(),
                        })
                        .err();
                }
                continue;
            }
            if tab == "project" && op == "project" {
                self.web_project_action(&v);
                continue;
            }
            if tab == "editor" && op == "editor" {
                let action = {
                    let w = host.lock().unwrap();
                    let b = w.browser.as_ref().unwrap();
                    self.studio_layout().and_then(|l| {
                        l.browser_actions(&self.config.studio, b, true)
                            .into_iter()
                            .find_map(|(a, label, _)| {
                                let same_parameter = match a {
                                    A::ProcessAction(
                                        k @ ("plugin_param" | "plugin_fx_param"),
                                        i,
                                    ) if v["raw"].is_number() => {
                                        let fx = &b.plugin_info["selected_fx"];
                                        let (info, stage) = if k == "plugin_param" {
                                            (&b.plugin_info, &b.plugin_draft)
                                        } else {
                                            (
                                                &fx["info"],
                                                &b.plugin_draft["effects"]
                                                    [fx["index"].as_u64().unwrap_or(0) as usize],
                                            )
                                        };
                                        info["parameters"]
                                            .as_object()
                                            .and_then(|params| params.keys().nth(i))
                                            .is_some_and(|key| v["param"] == key.as_str())
                                            && v["plugin"] == stage["plugin"]
                                            && v["stageId"] == stage["id"]
                                            && v["input"] == b.processing_input
                                    }
                                    _ => label == v["label"],
                                };
                                (format!("{a:?}") == v["key"] && same_parameter).then_some(a)
                            })
                    })
                };
                if let Some(a) = action {
                    if let A::ProcessAction(kind @ ("plugins" | "plugin_add_effect"), _) = a {
                        self.open_editor_plugin_menu(&host, kind, &v, coords);
                        continue;
                    }
                    if matches!(a, A::ProcessAction("plugin_pick", _)) {
                        self.config.studio.metadata_input = None;
                    }
                    if let Some(raw) = v["raw"].as_f64() {
                        if !matches!(a, A::ProcessAction("plugin_param" | "plugin_fx_param", _))
                            || !(0.0..=1.0).contains(&raw)
                        {
                            continue;
                        }
                        if let Some(t) = v["pointBeat"].as_f64() {
                            if self.config.studio.sample_stage.selected == Some(t)
                                && self
                                    .config
                                    .studio
                                    .sample_stage
                                    .focus
                                    .as_ref()
                                    .is_some_and(|(_, k)| Some(k.as_str()) == v["param"].as_str())
                            {
                                self.region_save_error = self
                                    .sample_automation("value", Some(&raw.to_string()))
                                    .err();
                            }
                            continue;
                        }
                        self.project_menu_action(a);
                        if let Some((kind, id, _)) = self.config.studio.metadata_input.take() {
                            if matches!(kind.as_str(), "plugin_param" | "plugin_fx_param") {
                                self.region_save_error =
                                    self.edit_metadata(&kind, &id, &raw.to_string()).err();
                            }
                        }
                    } else {
                        self.project_menu_action(a);
                    }
                }
                continue;
            }
            if tab == "editor" && op == "field" {
                if let Some((k, id, _)) =
                    self.config
                        .studio
                        .metadata_input
                        .clone()
                        .filter(|(k, id, _)| {
                            (k == "audio_job"
                                || k.starts_with("plugin_")
                                || k == "inspection"
                                || k == "match")
                                && v["kind"] == *k
                                && v["id"] == *id
                        })
                {
                    if let Some(value) = v["value"].as_str() {
                        self.region_save_error = self.edit_metadata(&k, &id, value).err();
                        if self.region_save_error.is_none() {
                            self.config.studio.metadata_input = None;
                        }
                    } else {
                        self.config.studio.metadata_input = None;
                    }
                }
                continue;
            }
            if tab != "libraries" && !matches!(op, "ready" | "range") {
                continue;
            }
            let act = match v["op"].as_str().unwrap_or("") {
                "refresh-library" => {
                    if let Some(id) = v["library"].as_str() {
                        self.region_save_error = self
                            .project_command(crate::session::SessionCommand::RefreshLibrary {
                                library: id.to_owned(),
                            })
                            .err();
                    }
                    None
                }
                "enable-folder-clap" | "enable-folder-tags" => {
                    let Some(id) = v["library"].as_str() else { continue };
                    let request = {
                        let w = host.lock().unwrap();
                        let Some(browser) = &w.browser else { continue };
                        if op == "enable-folder-clap" {
                            let st = &browser.semantic_state["libraries"][id];
                            json!({"action":"index","library":id,"files":true,"hits":st["hits"]==true})
                        } else {
                            let st = &browser.tag_state["libraries"][id];
                            json!({"action":"tags","op":"configure","library":id,"config":{
                                "acoustic":true,"experimental":st["experimental"]==true,
                                "files":st["files"]==true,"hits":st["hits"]==true,
                                "models":st["models"].as_array().cloned().unwrap_or_default()
                            }})
                        }
                    };
                    self.region_save_error = self.project_command(
                        crate::session::SessionCommand::SemanticLibrary { request: request.to_string() }
                    ).err();
                    None
                }
                "enable-folder-harmony" => {
                    if let Some(id) = v["library"].as_str() {
                        self.region_save_error = self
                            .project_command(crate::session::SessionCommand::SemanticLibrary {
                                request: json!({"action":"harmonic","op":"enable","library":id})
                                    .to_string(),
                            })
                            .err();
                    }
                    None
                }
                "index-control" | "retry-index-stage" => {
                    let req = if op == "index-control" {
                        json!({"action":"indexing","group":v["group"],"op":v["operation"],"library":v["library"]})
                    } else {
                        json!({"action":"retry_failed","group":v["group"],"library":v["library"]})
                    };
                    self.region_save_error = self
                        .project_command(crate::session::SessionCommand::SemanticLibrary {
                            request: req.to_string(),
                        })
                        .err();
                    None
                }
                "index-detail" => {
                    self.agent.libraries.index_detail = v["i"].as_u64().and_then(|i| {
                        serde_json::from_value(v["source"].clone())
                            .ok()
                            .map(|src| (i as usize, src))
                    });
                    None
                }
                "range" => {
                    let p = &mut self.agent.libraries;
                    p.first = v["first"].as_u64().unwrap_or(0) as usize;
                    p.last =
                        (v["last"].as_u64().unwrap_or(0) as usize).min(p.first.saturating_add(512));
                    None
                }
                "scroll" => {
                    self.agent.libraries.scroll_ack = v["seq"].as_u64().unwrap_or(0);
                    if let Some(b) = &mut host.lock().unwrap().browser {
                        b.scroll = v["y"].as_f64().unwrap_or(0.).max(0.) as f32;
                    }
                    None
                }
                "focus" => {
                    self.config.studio.library_search_focused = v["active"] == true;
                    self.media_focused = self.config.studio.library_search_focused;
                    None
                }
                "query" => {
                    self.agent.libraries.ack = v["seq"].as_u64().unwrap_or(0);
                    if let Some(q) = v["q"].as_str() {
                        let mut w = host.lock().unwrap();
                        if let Some(b) = &mut w.browser
                            && let Ok(kind) = serde_json::from_value(v["kind"].clone())
                        {
                            b.kind = kind;
                        }
                        self.region_save_error = w.type_library_query(q.into()).err();
                    }
                    None
                }
                "add" => Some(A::LibraryRegister),
                "stop" => Some(A::StopListen),
                "grid" => Some(A::LibraryLayout(true)),
                "list" => Some(A::LibraryLayout(false)),
                "song" => Some(A::SongLibraries),
                "track" => Some(A::LibraryTrackTarget),
                "pool" => Some(A::LibraryPoolMenu),
                "back" => Some(A::LibraryBack),
                "crumb" => Some(A::LibraryBreadcrumb(i)),
                "listen" if row().is_some() => Some(A::LibraryListen(i)),
                "folder" if row().is_some() => Some(A::OpenLibraryFolder(i)),
                "options" if row().is_some() => Some(A::LibrarySampleMenu(i)),
                "include" if row().is_some() => Some(A::SetFolderIncluded(i)),
                "drop" => {
                    if let Some(src) = row()
                        && let (Some(x), Some(y)) = (v["x"].as_f64(), v["y"].as_f64())
                        && let Some((id, t)) = self.studio_layout().and_then(|l| {
                            l.sample_drop_at(
                                Point::new(
                                    x as f32 + coords[0] as f32,
                                    y as f32 + coords[1] as f32,
                                ),
                                &self.config.studio,
                            )
                        })
                    {
                        self.drop_library_region(src, id, t);
                    }
                    None
                }
                _ => None,
            };
            if let Some(a) = act {
                self.project_menu_action(a);
            }
        }
        let expected = if editor {
            self.stage_processing_input()
        } else {
            None
        };
        let p = self.agent.media_web(pane);
        if !p.ready
            || (!dirty
                && self.clock.is_playing()
                && p.sampled
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(40)))
        {
            return;
        }
        p.sampled = Some(Instant::now());
        let w = host.lock().unwrap();
        let editor_panel = match pane {
            MediaPane::Chain => "chain",
            MediaPane::Toolbar => "toolbar",
            _ => "controls",
        };
        let top_toolbar = self
            .presenter
            .as_ref()
            .and_then(|p| p.studio_layout.as_ref())
            .is_some_and(|l| l.sample_editor_toolbar().is_some());
        let show_details = self
            .presenter
            .as_ref()
            .and_then(|p| p.studio_layout.as_ref())
            .is_some_and(|l| l.sample_details_visible());
        let expanded_view = self.config.studio.sample_stage.expanded;
        #[cfg(feature = "audio")]
        let editor_audition_active = self.audition_output.is_some_and(|o| o.audition_active());
        #[cfg(not(feature = "audio"))]
        let editor_audition_active = false;
        let song_tempo = self.config.studio.arrangement.music.map(|g| g.bpm);
        let project = !editor && w.left_browser().is_none();
        if !project {
            p.project_rows = None;
        }
        let mut changed_rows = None;
        let snapshot = if project {
            let s = &self.config.studio;
            let entries = s.project_media.visible(&s.arrangement);
            let rows = s.project_media.web_rows(&s.arrangement);
            if p.project_rows
                .as_ref()
                .is_none_or(|old| !std::sync::Arc::ptr_eq(old, rows))
            {
                changed_rows = Some(rows.clone());
            }
            let detail = s.media_detail.as_ref().and_then(|key| {
                s.project_media
                    .entries(&s.arrangement)
                    .iter()
                    .find(|e| &e.key == key)
            });
            let groups:Vec<_>=detail.into_iter().flat_map(|e|&e.tracks).map(|t|json!({"id":t.track_id,"info":t,"expanded":s.media_expanded.contains(&t.track_id),"placements":s.media_expanded.contains(&t.track_id).then(|| t.placements.iter().map(|(id,start,len)|(id,crate::studio::ProjectMedia::placement_label(s.arrangement.music,s.beat_ruler,*start,*len))).collect::<Vec<_>>())})).collect();
            json!({"tab":"project","total":entries.len(),"first":0,"query":s.project_media.query,"ack":p.project_ack,"scrollAck":p.project_scroll_ack,"detail":detail,"groups":groups,"highlight":s.media_highlight,"playing":s.media_playing,"auto":s.media_auto_preview,"locate":s.media_locate_region,"grid":s.media_grid,"cols":if s.media_grid{((coords[2]-16)/135).max(1)}else{1},"scroll":s.media_scroll}).to_string()
        } else if editor {
            let b = w.sample_editor();
            if b.is_none()
                || expected
                    .as_ref()
                    .is_some_and(|i| b.is_none_or(|b| !same_input(&b.processing_input, i)))
            {
                self.config.studio.sample_stage.lane_recipe = Value::Null;
                json!({"tab":"editor","panel":editor_panel,"expandedView":expanded_view,"topToolbar":top_toolbar,"showDetails":show_details,"source":self.config.studio.sample_stage.name,"bind":expected.is_some(),"sampleAutomation":self.config.studio.sample_stage.info(),"auditionActive":editor_audition_active,"controls":[]}).to_string()
            } else {
                let b = b.unwrap();
                let controls=self.presenter.as_ref().and_then(|p|p.studio_layout.as_ref()).map(|l|l.browser_actions(&self.config.studio,b,true).into_iter().map(|(a,label,_)|{
                    let (kind,index)=match a {A::ProcessAction(k,i)=>(k,i), A::ProcessView(k)=>(k,0), A::LaneMode(i,_,_)=>("lane",i), A::PluginNotice=>("notice",0), A::MatchLabel=>("label",0), _=>("other",0)};
                    let param=match kind {
                        "plugin_param"|"plugin_fx_param"=>{
                            let fx=&b.plugin_info["selected_fx"];
                            let (info,stage)=if kind=="plugin_param"{(&b.plugin_info,&b.plugin_draft)}else{(&fx["info"],&b.plugin_draft["effects"][fx["index"].as_u64().unwrap_or(0) as usize])};
                            info["parameters"].as_object().and_then(|m|m.iter().nth(index)).map(|(k,v)| json!({"key":k,"plugin":stage["plugin"],"stageId":stage["id"],"raw":stage["parameters"].get(k).unwrap_or(v),"descriptor":info["descriptors"].get(k)}))
                        },_=>None
                    };
                    json!({"key":format!("{a:?}"),"kind":kind,"index":index,"param":param,"label":label,"text":matches!(a,A::PluginNotice|A::MatchLabel),"active":matches!(a,A::LaneMode(_,_,true))})
                }).collect::<Vec<_>>());
                let job = &b.processing_state;
                let recipe = if b.plugin_draft.is_object() {
                    &b.plugin_draft
                } else {
                    &job["result"]["recipe"]
                };
                let chain = std::iter::once(recipe)
                    .chain(recipe["effects"].as_array().into_iter().flatten())
                    .filter_map(|r| r["plugin"].as_str())
                    .collect::<Vec<_>>();
                let lanes = crate::projects::processing::plugins::automation_lanes(recipe)
                    .into_iter()
                    .map(|l| json!({"name":l.parameter,"stage":l.stage,"mode":l.mode}))
                    .collect::<Vec<_>>();
                let view = &mut self.config.studio.sample_stage;
                let focus = view
                    .focus
                    .as_ref()
                    .map(|(i, k)| (*i, k.as_str()))
                    .or_else(|| {
                        lanes.first().map(|l| {
                            (
                                l["stage"].as_u64().unwrap_or(0) as usize,
                                l["name"].as_str().unwrap_or(""),
                            )
                        })
                    });
                let next_lane = focus.and_then(|(i,k)| {
                    let stage = if i==0 {recipe} else {recipe["effects"].get(i-1)?};
                    if stage["plugin"]=="builtin/Time Stretch"{return None}
                    let points:Vec<_>=stage["automation"].as_array().into_iter().flatten().filter(|p|p["parameter"]==k).collect();
                    let param=controls.as_ref().into_iter().flatten().map(|c|&c["param"]).find(|p|p["key"]==k && p["stageId"]==stage["id"] && p["plugin"]==stage["plugin"]);
                    let raw=stage["parameters"][k].as_f64().or_else(||param.and_then(|p|p["raw"].as_f64()));
                    let flat=points.is_empty();
                    let automation=if flat {json!([{"parameter":k,"beat":0.0,"value":raw?}])} else {json!(points)};
                    Some(json!({"laneStage":i,"laneKey":k,"plugin":stage["plugin"],"tempo":recipe["tempo"],"parameters":stage["parameters"],"automation":automation,"static":flat}))
                }).unwrap_or(Value::Null);
                if view.lane_recipe != next_lane {
                    view.lane_recipe = next_lane;
                    self.needs_redraw = true;
                }
                let audition_active = editor_audition_active;
                json!({"tab":"editor","panel":editor_panel,"expandedView":expanded_view,"topToolbar":top_toolbar,"showDetails":show_details,"allParameters":view.show_all_parameters,"parameterFilter":view.parameter_filter,"previewOutput":view.preview_output.as_ref().filter(|(id, _)| job["id"]==id.as_str()).map(|(_,index)|index),"tempo":recipe["tempo"],"songTempo":song_tempo,"canLive":b.plugin_draft["kind"]=="effect" && !std::iter::once(recipe).chain(recipe["effects"].as_array().into_iter().flatten()).any(|s|s["plugin"]=="builtin/Time Stretch"),"sampleAutomation":view.info(),"auditionActive":audition_active,"focus":view.focus,"durationBeats":view.duration as f64 * recipe["tempo"].as_f64().unwrap_or(120.) / 60.,"ack":p.ack,"input":b.processing_input,"point":view.selected.and_then(|t|next_point(&view.lane_recipe,t)),"lanes":lanes,"progress":job["progress_percent"],"jobError":job["error"],"source":self.config.studio.sample_stage.name,"dirty":b.plugin_draft.is_object() && b.plugin_info["rendered_draft"]!=b.plugin_draft,"chain":chain,"selectedFx":b.plugin_info["selected_fx"]["index"],"job":job["id"],"status":job["status"],"controls":controls,"field":self.config.studio.metadata_input.as_ref().filter(|(k,_,_)|k=="audio_job"||k.starts_with("plugin_")||k=="match"||k=="inspection"),"error":self.region_save_error}).to_string()
            }
        } else {
            let b = w.left_browser().unwrap();
            let start = p.first.min(b.entries.len());
            let end = p.last.min(b.entries.len()).max(start);
            let grid = b.layout == LibraryLayout::Grid;
            json!({"tab":"libraries","pausableLibraries":w.pausable_libraries(),"currentFolder":b.current_folder,"indexDetail":p.index_detail.as_ref().and_then(|(i,src)|b.entries.get(*i).filter(|r| &r.source==src)),"stageReports":b.entries[start..end].iter().chain(b.current_folder.iter()).chain(p.index_detail.as_ref().and_then(|(i,src)|b.entries.get(*i).filter(|r| &r.source==src))).filter(|r|r.folder_progress.is_some()).map(|r|(r.source.spec(),w.stage_report(b,r))).collect::<std::collections::BTreeMap<_,_>>(),"scopes":w.catalog.holds.read().unwrap().clone(),"libraryNames":w.catalog.libraries.iter().map(|l|(&l.id,&l.name)).collect::<std::collections::BTreeMap<_,_>>(),"scans":w.scan_status,"clapInstalled":b.semantic_state["installed"],"harmonyInstalled":b.harmonic_state["installed"],"scrollAck":p.scroll_ack,"indexing":b.indexing,"clapLibraries":b.semantic_state["libraries"],"harmonyLibraries":b.harmonic_state["libraries"],"tagStatus":b.tag_state["status"],"tagLibraries":b.tag_state["libraries"],"auditioning":w.auditioning.is_some(),"kind":b.kind,"query":b.query,"ack":p.ack,"location":b.location,"selected":b.selected,"pending":b.search_pending,"error":b.search_error,"scroll":b.scroll,"focus":self.config.studio.library_search_focused,"inherited":b.track.is_some()&&b.pool["mode"]=="song","targetTrack":b.track.is_some(),"grid":grid,"cols":if grid{crate::studio::StudioLayout::library_grid_columns(r.width())}else{1},"total":b.entries.len(),"first":start,"rows":&b.entries[start..end],"track":self.config.studio.library_track_target_label(b),"crumbs":b.breadcrumbs.iter().map(|(_,s)|s).collect::<Vec<_>>()}).to_string()
        };
        drop(w);
        if p.previous != snapshot || changed_rows.is_some() {
            let rows = changed_rows.as_deref().map_or("", String::as_str);
            if p.web
                .as_ref()
                .unwrap()
                .evaluate_script(&format!("window.libraryUpdate?.({snapshot},{rows})"))
                .is_ok()
            {
                if changed_rows.is_some() {
                    p.project_rows = changed_rows;
                }
                p.previous = snapshot;
            }
        }
    }
    fn stage_processing_input(&self) -> Option<Value> {
        let s = &self.config.studio;
        s.sample_stage
            .input
            .clone()
            .or_else(|| (s.selection.len() == 1).then(|| json!({"region":s.selection.first()})))
    }
    fn web_project_action(&mut self, v: &Value) {
        use crate::session::{RegionSelectionMode as M, SessionCommand as C};
        let s = &self.config.studio;
        let key = v["key"].as_str().unwrap_or("");
        let cmd = match v["action"].as_str().unwrap_or("") {
            "inspect" => C::InspectProjectMedia {
                key: Some(key.into()),
            },
            "back" => C::InspectProjectMedia { key: None },
            "play" => C::AuditionProjectMedia {
                key: (Some(key) != s.media_playing.as_deref()).then(|| key.into()),
            },
            "auto" => C::SetMediaAutoPreview {
                enabled: !s.media_auto_preview,
            },
            "locate" => C::SetMediaLocateRegion {
                enabled: !s.media_locate_region,
            },
            "query" => {
                self.agent.libraries.project_ack = v["seq"].as_u64().unwrap_or(0);
                if let Some(q) = v["q"].as_str() {
                    self.config.studio.set_media_query(q.into());
                }
                return;
            }
            "focus" => {
                self.config.studio.library_search_focused = v["active"] == true;
                self.media_focused = self.config.studio.library_search_focused;
                return;
            }
            "layout" => C::SetProjectMedia {
                query: None,
                open: None,
                layout: Some(if s.media_grid { "list" } else { "grid" }.into()),
                scroll: None,
            },
            "scroll" => {
                self.agent.libraries.project_scroll_ack = v["seq"].as_u64().unwrap_or(0);
                if let Some(y) = v["y"].as_f64() {
                    self.config.studio.media_scroll = y.max(0.) as f32;
                }
                return;
            }
            "track" => C::SetMediaTrackExpanded {
                track_id: key.into(),
                expanded: !s.media_expanded.contains(key),
            },
            "region" => C::RevealRegion {
                id: key.into(),
                selection: match (v["shift"] == true, v["primary"] == true) {
                    (true, true) => M::AddRange,
                    (true, false) => M::Range,
                    (false, true) => M::Toggle,
                    _ => M::Replace,
                },
                audition: v["shift"] != true && v["primary"] != true,
                locate: s.media_locate_region && v["shift"] != true && v["primary"] != true,
            },
            "browse" => C::BrowseProjectMedia {
                direction: if v["next"] == true {
                    "next"
                } else {
                    "previous"
                }
                .into(),
            },
            "import" | "menu" | "relink" | "editor" => {
                self.project_menu_action(match v["action"].as_str() {
                    Some("import") => A::Import,
                    Some("menu") => A::SampleActions,
                    Some("relink") => A::Relink,
                    _ => A::ProjectEditor,
                });
                return;
            }
            "harmony" => {
                if let Some(id) = s
                    .project_media
                    .entries(&s.arrangement)
                    .iter()
                    .find(|e| Some(&e.key) == s.media_detail.as_ref())
                    .and_then(|e| e.asset_id.clone())
                {
                    self.inspect_harmony(json!({"asset_id":id}));
                }
                return;
            }
            _ => return,
        };
        self.region_save_error = self.session_command(cmd).err();
    }
}

fn next_point(lane: &serde_json::Value, t: f64) -> Option<&serde_json::Value> {
    lane["automation"]
        .as_array()?
        .iter()
        .find(|p| p["beat"].as_f64() == Some(t) && lane["static"] != true)
}
