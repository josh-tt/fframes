//! Child webview over the existing inspector rectangle. Native commands own all edits.
use super::*;
use crate::session::SessionCommand as C;
use serde_json::{Value, json};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::mpsc,
};
#[derive(Default)]
pub(super) struct InspectorWeb {
    web: Option<wry::WebView>,
    rx: Option<mpsc::Receiver<String>>,
    bounds: Option<[i32; 4]>,
    failed: bool,
    ready: bool,
    previous: String,
    stamp: Option<(u64, u64, u32, String)>,
    preview: bool,
    error: Option<String>,
}
fn target(s: &Studio) -> String {
    let mut h = DefaultHasher::new();
    s.selection.hash(&mut h);
    s.state
        .selected_track_id
        .as_ref()
        .map(|t| &t.0)
        .hash(&mut h);
    format!("{:x}", h.finish())
}
impl App<'_, '_> {
    pub(super) fn tick_inspector_web(&mut self) {
        let s = &self.config.studio;
        let rect = self
            .studio_layout()
            .filter(|_| {
                self.studio_open
                    && s.workspace.is_some()
                    && !s.file_menu
                    && !s.report.show
                    && s.selected_section.is_none()
                    && s.view_mode() != crate::studio::TimelineViewMode::PackedLanes
                    && s.metadata_input.is_none()
                    && s.property_input.is_none()
                    && s.gain_input.is_none()
            })
            .and_then(|l| l.inspector());
        let panel = &mut self.agent.inspector;
        let Some(r) = rect else {
            self.config.studio.inspector_web_geometry = None;
            if panel.bounds.take().is_some() {
                if let Some(web) = &panel.web {
                    let _ = web.set_visible(false);
                }
                panel.previous.clear();
                panel.stamp = None;
                if std::mem::take(&mut panel.preview) {
                    self.publish_mixer();
                }
            }
            return;
        };
        let coords = [
            r.left as i32 + 4,
            r.top as i32,
            (r.width() as i32 - 4).max(1),
            (r.height() as i32).max(1),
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
                .with_html(include_str!("../../agent-ui/inspector.html"))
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
                    eprintln!("Using native inspector after webview error: {e}");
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
        let mut dirty = false;
        while let Some(raw) = self
            .agent
            .inspector
            .rx
            .as_ref()
            .and_then(|r| r.try_recv().ok())
        {
            let Ok(v) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            if v["op"] == "ready" {
                self.agent.inspector.ready = true;
                dirty = true;
                continue;
            }
            if v["target"] != target(&self.config.studio) {
                if std::mem::take(&mut self.agent.inspector.preview) {
                    self.publish_mixer();
                }
                continue;
            }
            if v["op"] == "geometry" {
                if v["bounds"].is_object() && v["limit"].as_f64().is_some_and(|v| v >= 0.) {
                    self.config.studio.inspector_web_geometry = Some(v);
                }
                continue;
            }
            let error = self.inspector_request(&v).err();
            dirty |=
                v["op"] != "preview" || error.is_some() || self.agent.inspector.error.is_some();
            self.agent.inspector.error = error;
        }
        if !self.agent.inspector.ready {
            return;
        }
        let s = &self.config.studio;
        let pool = s
            .active_arrangement_track()
            .map(|t| {
                s.workspace
                    .as_ref()
                    .unwrap()
                    .lock()
                    .unwrap()
                    .pool_label(Some(&t.id))
            })
            .unwrap_or_default();
        let stamp = (
            s.timeline_revision,
            s.selection.len() as u64,
            s.inspector_scroll.to_bits(),
            format!("{:?}{}", s.state.selected_track_id, pool),
        );
        if !dirty && self.agent.inspector.stamp.as_ref() == Some(&stamp) {
            return;
        }
        self.agent.inspector.stamp = Some(stamp);
        let track=s.active_arrangement_track().map(|t|json!({"id":t.id,"name":t.name,"track_level":t.state.gain_db,"track_pan":t.state.pan,"locked":t.state.locked,"track_position":s.arrangement.tracks.iter().position(|v|v.id==t.id).unwrap()+1,"pool":pool}));
        let mut sel = s
            .arrangement
            .tracks
            .iter()
            .flat_map(|t| &t.regions)
            .filter(|r| s.selection.contains(&r.id));
        let region=sel.next().map(|first|{let mut source=first.sample.as_str();let mut gain=Some(first.mix.gain_db);for r in sel{if r.sample!=first.sample{source="Multiple sources"}if r.mix.gain_db!=first.mix.gain_db{gain=None}}
 json!({"id":first.id,"count":s.selection.len(),"source":source,"gain":gain,"locked":s.arrangement.selection_locked(&s.selection,0),
 "rows":s.property_rows().iter().map(|r|json!({"label":r.label,"value":r.value,"action":r.property.map(|p|if p.takes_input(){"input"}else{"button"})})).collect::<Vec<_>>()})});
        let data=json!({"target":target(s),"master":s.arrangement.master_gain_db,"track":track,"region":region,"scroll":s.inspector_scroll,"error":self.agent.inspector.error}).to_string();
        let panel = &mut self.agent.inspector;
        if data != panel.previous {
            panel.previous = data;
            let _ = panel
                .web
                .as_ref()
                .unwrap()
                .evaluate_script(&format!("window.inspectorUpdate({})", panel.previous));
        }
    }
    fn inspector_request(&mut self, v: &Value) -> Result<(), String> {
        let s = &self.config.studio;
        let op = v["op"].as_str().unwrap_or("");
        let k = v["kind"].as_str().unwrap_or("");
        let value = v["value"].as_str().unwrap_or("");
        let track = s.active_arrangement_track();
        let id = track.map(|t| t.id.clone()).unwrap_or_default();
        match op {
            "scroll" => {
                if let Some(y) = v["value"].as_f64() {
                    self.config.studio.inspector_scroll = y.max(0.) as f32;
                }
                return Ok(());
            }
            "cancel" => {
                if std::mem::take(&mut self.agent.inspector.preview) {
                    self.publish_mixer();
                }
            }
            "preview" | "set"
                if matches!(
                    k,
                    "track_level" | "track_pan" | "master_level" | "track" | "track_position"
                ) =>
            {
                if k != "master_level"
                    && (track.is_none()
                        || track.is_some_and(|t| t.state.locked) && k == "track_position")
                {
                    return Err("Track unavailable".into());
                }
                if op == "preview" {
                    let n = value.parse::<f32>().map_err(|_| "Enter a number")?;
                    if !(if k == "track_pan" {
                        -1.0..=1.0
                    } else {
                        -96.0..=24.0
                    })
                    .contains(&n)
                        || !matches!(k, "master_level" | "track_level" | "track_pan")
                    {
                        return Err("Invalid mixer value".into());
                    }
                    self.preview_mixer_level(k, &id, n);
                    self.agent.inspector.preview = true;
                } else {
                    let res = self.edit_metadata(k, &id, value);
                    if std::mem::take(&mut self.agent.inspector.preview) {
                        self.publish_mixer();
                    }
                    res?;
                }
            }
            "pool" => self.project_menu_action(crate::projects::MenuAction::TrackLibraries),
            "editor" if s.selection.len() == 1 => {
                self.project_menu_action(crate::projects::MenuAction::RegionStage)
            }
            "gain" | "nudge" => {
                let db = value.parse().map_err(|_| "Enter a numeric gain")?;
                self.session_command(if op == "gain" {
                    C::SetRegionGain { db }
                } else {
                    C::AdjustRegionGain { db }
                })?;
            }
            "property" => {
                let index = v["index"].as_u64().ok_or("Missing row")? as usize;
                let label = v["label"].as_str().ok_or("Missing label")?.to_string();
                let choose = s.property_rows().get(index).is_some_and(|r| {
                    r.property == Some(crate::region_inspector::Property::UseSource)
                });
                self.session_command(C::SetRegionProperty {
                    index,
                    label,
                    value: value.into(),
                })?;
                if choose {
                    self.config.studio.set_choosing_source(false);
                    self.config.studio.inspector_scroll = 0.;
                }
            }
            _ => return Err("Inspector control unavailable".into()),
        }
        self.needs_redraw = true;
        Ok(())
    }
}
