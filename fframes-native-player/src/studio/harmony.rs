//! One read-only roll shared by project, library and timeline inspection.
use super::*;
use crate::projects::{
    Workspace,
    harmonic::{
        self,
        music::{Report, name},
    },
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
    mpsc,
};
#[derive(Default)]
pub(crate) struct View {
    revision: Option<u64>,
    source: Option<Value>,
    selected: std::collections::BTreeSet<String>,
    pub pointer: Option<Point>,
    pending: Option<mpsc::Receiver<Result<Report, String>>>,
    stop: Arc<AtomicBool>,
    report: Option<Report>,
    message: String,
}
impl Drop for View {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed)
    }
}
impl View {
    pub fn failure(&mut self, e: String, r: u64) {
        self.message = e;
        self.revision = Some(r)
    }
    pub fn reset(&mut self) {
        *self = Self::default()
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn page(&self, a: &Value) -> Result<Value, String> {
        if let Some(r) = &self.report {
            return r.page(a);
        }
        Ok(
            json!({"status":if self.busy(){"running"}else if self.message=="Cancelled"{"cancelled"}else if self.message.is_empty(){"idle"}else{"unavailable"},"message":self.message}),
        )
    }
}
impl Studio {
    pub fn harmonic_info(&self) -> Value {
        let h = &self.harmony;
        json!({"visible":self.state.harmonic_visible,"height":self.state.harmonic_height,"running":h.busy(),"message":h.message,"target":h.source,"notes":h.report.as_ref().map(|r|r.notes.len()),"spans":h.report.as_ref().map(|r|r.chords.len())})
    }
    pub fn request_harmony(&mut self, w: &Workspace, a: Value) -> Result<(), String> {
        let song = w.song()?;
        let targets = harmonic::targets(
            &song.doc,
            song.path.parent().ok_or("Missing project folder")?,
            &w.catalog,
            &self.arrangement,
            &self.selection,
            &a,
        )?;
        let h = &mut self.harmony;
        h.reset();
        h.revision = Some(self.timeline_revision);
        h.selected = self.selection.clone();
        if a.get("source").is_some() || a.get("asset_id").is_some() || a.get("regions").is_some() {
            h.source = Some(a)
        }
        let (tx, rx) = mpsc::channel();
        h.pending = Some(rx);
        h.message = "Analyzing pitches…".into();
        let stop = h.stop.clone();
        let p = w.prefs.clone();
        std::thread::spawn(move || {
            let _ = tx.send(harmonic::analyze(&p, &targets, &stop));
        });
        Ok(())
    }
    pub fn poll_harmony(&mut self) -> bool {
        // Thumbnail arrival, header changes and drag previews also dirty the timeline.
        // Recompute only for a changed selection or a committed edit.
        if self.harmony.revision.is_some()
            && self.harmony.revision != Some(self.timeline_revision)
            && self.selection == self.harmony.selected
        {
            self.harmony.revision = Some(self.timeline_revision)
        }
        if self.state.harmonic_visible && self.harmony.revision != Some(self.timeline_revision) {
            let Some(host) = self.workspace.clone() else {
                return false;
            };
            let Ok(w) = host.try_lock() else { return false };
            let a = if self.selection == self.harmony.selected {
                self.harmony.source.clone().unwrap_or(json!({}))
            } else {
                json!({})
            };
            if let Err(e) = self.request_harmony(&w, a) {
                self.harmony.reset();
                self.harmony.selected = self.selection.clone();
                self.harmony.message = e;
                self.harmony.revision = Some(self.timeline_revision);
            }
            return true;
        }
        let h = &mut self.harmony;
        let Some(rx) = &h.pending else { return false };
        match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => h.message = "Harmonic worker stopped".into(),
            Ok(Err(e)) => h.message = e,
            Ok(Ok(r)) => {
                h.message = if r.notes.is_empty() {
                    "No stable pitches detected".into()
                } else {
                    String::new()
                };
                h.report = Some(r)
            }
        }
        h.pending = None;
        true
    }
}
impl StudioLayout {
    pub(crate) fn harmony_top(&self) -> f32 {
        self.timeline.bottom - self.harmonic_height
    }
    pub(super) fn draw_harmony(&self, ui: &Ink, model: &Studio, state: &ControlsState) {
        if self.harmonic_height < 60. {
            return;
        }
        let top = self.harmony_top();
        let t = self.tracks();
        let bottom = self.timeline.bottom;
        let panel = Rect::from_ltrb(0., top, t.right, bottom);
        let h = &model.harmony;
        ui.canvas.save();
        ui.canvas.clip_rect(panel, None, false);
        ui.fill(panel, CANVAS);
        ui.fill(Rect::from_xywh(0., top, t.right, 1.), LINE);
        ui.round(
            Rect::from_xywh(t.right * 0.5 - 22., top + 1., 44., 3.),
            QUIET,
            1.5,
        );
        ui.clipped_text(
            "Harmony",
            Rect::from_ltrb(8., top, t.left, top + 23.),
            top + 17.,
            12.,
            TEXT,
            true,
        );
        if !h.message.is_empty() {
            ui.clipped_text(
                &h.message,
                Rect::from_ltrb(t.left, top, t.right, bottom),
                top + 18.,
                12.,
                QUIET,
                false,
            )
        }
        if let Some(r) = &h.report
            && !r.notes.is_empty()
        {
            let base = top + 25.;
            let area = Rect::from_ltrb(t.left, top + 5., t.right, bottom);
            let source = r.spans.is_empty();
            let x = |s: f64| {
                if source {
                    t.left + t.width() * (s / r.duration.max(0.001)) as f32
                } else {
                    self.seconds_position(s, model)
                }
            };
            let min = r.notes.iter().map(|n| n.midi).min().unwrap() - 1;
            let max = (r.notes.iter().map(|n| n.midi).max().unwrap() + 1).max(min + 11);
            let row = (bottom - base) / (max - min + 1) as f32;
            let y = |pitch: i32| base + row * (max - pitch) as f32;
            let key = t.left - 40.;
            if source {
                ui.clipped_text(
                    &format!("Source · {}", r.sources[0]),
                    Rect::from_ltrb(72., top, t.left, base),
                    top + 17.,
                    11.,
                    QUIET,
                    false,
                )
            }
            for m in min..=max {
                let black = matches!(m.rem_euclid(12), 1 | 3 | 6 | 8 | 10);
                ui.fill(
                    Rect::from_xywh(key, y(m), 39., row),
                    if black { LINE } else { QUIET },
                );
                if m.rem_euclid(12) == 0 && row > 3. {
                    ui.text(&name(m), key - 25., y(m) + 6., 10., QUIET, false)
                }
                if black {
                    ui.fill(Rect::from_xywh(t.left, y(m), t.width(), row), SURFACE)
                }
            }
            ui.canvas.save();
            ui.canvas.clip_rect(area, None, false);
            for &(a, b) in &r.spans {
                ui.fill(
                    Rect::from_ltrb(x(a), base, x(b), bottom),
                    Color::from_argb(16, 255, 255, 255),
                )
            }
            let mut right = t.left;
            for c in &r.chords {
                let left = x(c.start).max(t.left);
                if left < right || left >= t.right || x(c.end) <= left {
                    continue;
                }
                let label = format!(
                    "{}{}",
                    c.label,
                    if c.ambiguous && c.label != "?" {
                        "?"
                    } else {
                        ""
                    }
                );
                ui.text(
                    &label,
                    left,
                    top + 19.,
                    12.,
                    if c.single || c.ambiguous { QUIET } else { TEXT },
                    true,
                );
                right = left + label.len() as f32 * 8. + 6.;
            }
            let mut tip = None;
            for n in &r.notes {
                if x(n.end) < t.left || x(n.start) > t.right {
                    continue;
                }
                let rect = Rect::from_xywh(
                    x(n.start),
                    y(n.midi),
                    (x(n.end) - x(n.start)).max(1.),
                    (row - 1.).max(1.),
                );
                let hover = h
                    .pointer
                    .is_some_and(|p| rect.contains(p) && area.contains(p));
                ui.fill(
                    rect,
                    if hover {
                        TEXT
                    } else if n.strength < 0.58 {
                        QUIET
                    } else {
                        SCENE_COLORS[n.source % SCENE_COLORS.len()]
                    },
                );
                if hover {
                    tip = Some(format!(
                        "{}   {:+.0} cents   {:.1} Hz   {:.3}–{:.3} s   {:.0}%   {}",
                        name(n.midi),
                        n.cents,
                        n.hz(),
                        n.start,
                        n.end,
                        n.strength * 100.,
                        r.sources[n.source]
                    ))
                }
            }
            if !source {
                ui.fill(
                    Rect::from_xywh(
                        x(state.frame as f64 / state.fps.max(1) as f64),
                        base,
                        1.5,
                        bottom - base,
                    ),
                    ORANGE,
                )
            }
            if let Some(text) = tip {
                ui.fill(Rect::from_ltrb(t.left, top, t.right, base), CANVAS);
                ui.text(&text, t.left, top + 18., 12., TEXT, false)
            }
            ui.canvas.restore();
        }
        ui.canvas.restore();
    }
}
