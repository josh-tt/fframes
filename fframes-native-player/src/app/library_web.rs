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
    previous: String,
    sampled: Option<Instant>,
}
impl App<'_, '_> {
    pub(super) fn tick_library_web(&mut self) {
        let host = self.config.studio.workspace.clone();
        let rect = self
            .studio_layout()
            .filter(|_| self.studio_open && !self.config.studio.file_menu)
            .and_then(|l| l.media_panel())
            .filter(|_| {
                host.as_ref().is_some_and(|w| {
                    w.lock().unwrap().browser.as_ref().is_none_or(|b| {
                        !b.corpus_open
                            && (!b.processing_open || b.editor)
                            && b.inspection.is_null()
                            && b.match_search.is_null()
                            && !b.inline_pool_menu()
                    })
                })
            });
        let panel = &mut self.agent.libraries;
        let tab_height = 0;
        let Some((r, host)) = rect.zip(host) else {
            if panel.bounds.take().is_some() {
                if let Some(web) = &panel.web {
                    let _ = web.set_visible(false);
                }
                panel.previous.clear();
            }
            self.config.studio.library_web_visible = false;
            return;
        };
        let coords = [
            r.left as i32,
            tab_height,
            (r.width() as i32 - 4).max(1),
            (r.height() as i32 - tab_height).max(1),
        ];
        let bounds = wry::Rect {
            position: wry::dpi::LogicalPosition::new(coords[0], coords[1]).into(),
            size: wry::dpi::LogicalSize::new(coords[2] as u32, coords[3] as u32).into(),
        };
        if panel.web.is_none()
            && !panel.failed
            && let Some(window) = &self.window
        {
            let (tx, rx) = mpsc::channel();
            let wake = self.agent.wake.clone();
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
                .build_as_child(window.as_ref())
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
        let Some(web) = &panel.web else { return };
        if panel.bounds != Some(coords) {
            let _ = web.set_bounds(bounds);
            if panel.bounds.is_none() {
                let _ = web.set_visible(true);
            }
            panel.bounds = Some(coords);
        }
        self.config.studio.library_web_visible = panel.ready;
        let mut dirty = false;
        while let Some(m) = self
            .agent
            .libraries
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
            let tab = host.lock().unwrap().media_tab();
            let op = v["op"].as_str().unwrap_or("");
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
                                (format!("{a:?}") == v["key"] && label == v["label"]).then_some(a)
                            })
                    })
                };
                if let Some(a) = action {
                    self.project_menu_action(a);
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
                "ready" => {
                    self.agent.libraries.ready = true;
                    self.agent.libraries.last = 32;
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
                        self.region_save_error =
                            host.lock().unwrap().type_library_query(q.into()).err();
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
        let p = &mut self.agent.libraries;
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
        let snapshot = if w.media_tab() == "project" {
            let s = &self.config.studio;
            let entries = s.project_media.entries(&s.arrangement);
            let start = p.first.min(entries.len());
            let end = p.last.clamp(start, entries.len());
            let detail = entries
                .iter()
                .find(|e| Some(&e.key) == s.media_detail.as_ref());
            let groups:Vec<_>=detail.into_iter().flat_map(|e|&e.tracks).map(|t|json!({"id":t.track_id,"info":t,"expanded":s.media_expanded.contains(&t.track_id),"placements":s.media_expanded.contains(&t.track_id).then(|| t.placements.iter().map(|(id,start,len)|(id,crate::studio::ProjectMedia::placement_label(s.arrangement.music,s.beat_ruler,*start,*len))).collect::<Vec<_>>())})).collect();
            json!({"tab":"project","total":entries.len(),"first":start,"rows":&entries[start..end],"detail":detail,"groups":groups,"highlight":s.media_highlight,"playing":s.media_playing,"auto":s.media_auto_preview,"locate":s.media_locate_region,"grid":s.media_grid,"cols":if s.media_grid{((coords[2]-16)/135).max(1)}else{1},"scroll":s.media_scroll}).to_string()
        } else if w.media_tab() == "editor" {
            let b = w.browser.as_ref().unwrap();
            let controls=self.presenter.as_ref().and_then(|p|p.studio_layout.as_ref()).map(|l|l.browser_actions(&self.config.studio,b,true).into_iter().map(|(a,label,_)|json!({"key":format!("{a:?}"),"label":label,"text":matches!(a,A::PluginNotice|A::MatchLabel),"active":matches!(a,A::LaneMode(_,_,true))})).collect::<Vec<_>>());
            json!({"tab":"editor","source":b.source_label,"controls":controls,"field":self.config.studio.metadata_input.as_ref().filter(|(k,_,_)|k=="audio_job"||k.starts_with("plugin_")||k=="match"||k=="inspection"),"error":self.region_save_error}).to_string()
        } else {
            let b = w.browser.as_ref().unwrap();
            let start = p.first.min(b.entries.len());
            let end = p.last.min(b.entries.len()).max(start);
            let grid = b.layout == LibraryLayout::Grid;
            json!({"tab":"libraries","auditioning":w.auditioning.is_some(),"query":b.query,"ack":p.ack,"location":b.location,"selected":b.selected,"pending":b.search_pending,"error":b.search_error,"scroll":b.scroll,"focus":self.config.studio.library_search_focused,"inherited":b.track.is_some()&&b.pool["mode"]=="song","targetTrack":b.track.is_some(),"grid":grid,"cols":if grid{((coords[2]-16)/135).max(1)}else{1},"total":b.entries.len(),"first":start,"rows":&b.entries[start..end],"track":self.config.studio.library_track_target_label(b),"crumbs":b.breadcrumbs.iter().map(|(_,s)|s).collect::<Vec<_>>()}).to_string()
        };
        drop(w);
        if p.previous != snapshot {
            let _ = p
                .web
                .as_ref()
                .unwrap()
                .evaluate_script(&format!("window.libraryUpdate?.({snapshot})"));
            p.previous = snapshot;
        }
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
            "layout" => C::SetProjectMedia {
                open: None,
                layout: Some(if s.media_grid { "list" } else { "grid" }.into()),
                scroll: None,
            },
            "scroll" => {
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
