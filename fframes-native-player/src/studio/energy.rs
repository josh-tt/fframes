//! The lane owns a background job independently of the paged session report.
use super::*;
use crate::projects::measurements::{Job, Snapshot};
use serde_json::{Value, json};

#[derive(Default)]
pub(crate) struct Energy {
    pub job: Job,
    pub pointer: Option<Point>,
    report: std::sync::Arc<Value>,
    selected: Vec<String>,
    revision: u64,
    stale: bool,
    pending: bool,
    bank: Option<(std::sync::Weak<fframes::ProjectAudioBank>, u64)>,
}

impl Studio {
    // A structural edit rebuilds Studio. Carry just the last immutable drawing
    // data across that same-session reload, never the old worker or audio bank.
    pub(crate) fn energy_snapshot(&self) -> Option<std::sync::Arc<Value>> {
        (self.state.energy_visible && !self.energy.report.is_null())
            .then(|| self.energy.report.clone())
    }
    pub(crate) fn restore_energy_snapshot(&mut self, report: std::sync::Arc<Value>) {
        self.energy.selected = report["scope"]["track_ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|id| id.as_str().map(str::to_owned))
            .collect();
        self.energy.report = report;
        self.energy.stale = true;
    }
    pub fn energy_info(&self) -> Value {
        let e = &self.energy;
        json!({"visible":self.state.energy_visible,"height":self.state.energy_height,"mode":self.state.energy_mode,"scope":if self.state.energy_selected{"selected"}else{"master"},"track_ids":e.selected,"outdated":e.stale,"status":e.job.state["status"],"error":e.job.state["error"],"total":e.report["total"]})
    }
    pub fn energy_refresh(&mut self) {
        self.energy.job.cancel();
        self.energy.pending = self.state.energy_visible;
        self.energy.stale = true;
        self.energy.pointer = None;
        self.timeline_revision += 1;
    }
    pub fn invalidate_energy(&mut self) {
        if self.state.energy_visible {
            self.energy.stale = true;
            self.energy.job.cancel();
            self.timeline_revision += 1;
        }
    }
    pub fn poll_energy(&mut self) -> bool {
        if !self.state.energy_visible {
            return false;
        }
        if !self.energy.stale {
            let changed = self
                .energy
                .bank
                .as_ref()
                .is_some_and(|(bank, r)| bank.upgrade().is_none_or(|b| b.revision() != *r));
            if changed
                || (self.state.energy_selected
                    && self.energy.revision != self.timeline_revision
                    && self.selected_track_ids().into_iter().ne(self
                        .energy
                        .selected
                        .iter()
                        .cloned()))
            {
                self.invalidate_energy();
                return true;
            }
        }
        self.energy.revision = self.timeline_revision;
        if self.energy.pending {
            let Some(host) = self.workspace.clone() else {
                self.energy.pending = false;
                return false;
            };
            let Ok(w) = host.try_lock() else { return false };
            self.energy.pending = false;
            let ids: Vec<_> = if self.state.energy_selected {
                self.selected_track_ids().into_iter().collect()
            } else {
                vec![]
            };
            let result = (|| -> Result<(), String> {
                if self.state.energy_selected && ids.is_empty() {
                    return Err("Select tracks and refresh".into());
                }
                let bank = w.song()?.media.clone();
                self.energy.bank = Some((std::sync::Arc::downgrade(&bank), bank.revision()));
                let snap = Snapshot {
                    song: self.arrangement.clone(),
                    bank,
                    duration: self.duration_seconds(),
                    cycle: None,
                    staged: Default::default(),
                };
                self.energy.selected = ids.clone();
                let args = if ids.is_empty() {
                    json!({})
                } else {
                    json!({"track_ids":ids})
                };
                self.energy
                    .job
                    .start("energy", move |stop| snap.energy(args, stop, true))?;
                Ok(())
            })();
            self.energy.stale = result.is_err();
            if let Err(e) = result {
                self.energy.job.state = json!({"status":"failed","error":e})
            }
            self.timeline_revision += 1;
            return true;
        }
        if self.energy.job.poll() {
            if self.energy.job.state["status"] == "complete" {
                self.energy.report = std::sync::Arc::new(self.energy.job.state["report"].take());
            } else {
                self.energy.stale = true
            }
            self.timeline_revision += 1;
            return true;
        }
        false
    }
}

impl StudioLayout {
    pub(crate) fn energy_rect(&self) -> Rect {
        let tracks = self.tracks();
        let y = tracks.top + RULER + SCENE_HEIGHT + self.film_height;
        Rect::from_ltrb(self.timeline.left, y, tracks.right, y + self.energy_height)
    }
    fn energy_buttons(&self) -> [(Rect, Control); 4] {
        let r = self.energy_rect();
        [
            (
                Rect::from_xywh(r.left + 6., r.top + 3., 89., 22.),
                Control::EnergyScope,
            ),
            (
                Rect::from_xywh(r.left + 99., r.top + 3., 94., 22.),
                Control::EnergyMode,
            ),
            (
                Rect::from_xywh(r.right - 92., r.top + 3., 62., 22.),
                Control::EnergyRefresh,
            ),
            (
                Rect::from_xywh(r.right - 27., r.top + 3., 24., 22.),
                Control::ToggleEnergy,
            ),
        ]
    }
    pub(super) fn energy_hit(&self, p: Point) -> Option<Control> {
        let r = self.energy_rect();
        if self.energy_height <= 0. || !r.contains(p) {
            return None;
        }
        if p.y >= r.bottom - 6. {
            return Some(Control::EnergyDivider);
        }
        for (rect, c) in self.energy_buttons() {
            if rect.contains(p) {
                return Some(c);
            }
        }
        Some(if p.y > r.top + 27. && p.x >= self.tracks().left {
            Control::Timeline
        } else {
            Control::Bar
        })
    }
    pub(super) fn draw_energy(&self, ui: &Ink, m: &Studio) {
        if self.energy_height <= 0. {
            return;
        }
        let r = self.energy_rect();
        let e = &m.energy;
        let t = self.tracks();
        let y = r.top + 18.;
        ui.canvas.save();
        ui.canvas.clip_rect(r, None, false);
        ui.fill(r, CANVAS);
        ui.fill(Rect::from_xywh(r.left, r.top, r.width(), 28.), SURFACE);
        let label = match m.state.energy_mode.as_str() {
            "bands" => "Bands",
            "activity" => "Activity",
            _ => "Loudness",
        };
        let names = [
            if m.state.energy_selected {
                "Selected"
            } else {
                "Master"
            },
            label,
            if e.job.busy() { "Cancel" } else { "Refresh" },
            "×",
        ];
        for ((rect, _), name) in self.energy_buttons().into_iter().zip(names) {
            ui.round(rect, AUDIO, 5.);
            ui.text(name, rect.left + 8., y, 12., TEXT, true);
        }
        let msg = if e.job.busy() {
            "Analyzing…"
        } else if let Some(err) = e.job.state["error"].as_str() {
            err
        } else if e.stale {
            "Outdated · refresh"
        } else {
            "Energy Map"
        };
        ui.clipped_text(
            msg,
            Rect::from_ltrb(r.left + 204., r.top, r.right - 96., r.top + 27.),
            y,
            12.,
            TEXT,
            false,
        );
        let bottom = r.bottom - 6.;
        let h = bottom - r.top - 31.;
        ui.fill(Rect::from_xywh(r.left, r.bottom - 1., r.width(), 1.), LINE);
        ui.fill(
            Rect::from_xywh(r.center_x() - 17., r.bottom - 4., 34., 2.),
            LINE,
        );
        let Some(bars) = e.report["bars"].as_array() else {
            ui.canvas.restore();
            return;
        };
        let mint = Color::from_rgb(125, 199, 158);
        let colors = [
            Color::from_rgb(130, 144, 230),
            Color::from_rgb(84, 167, 205),
            mint,
            Color::from_rgb(201, 180, 118),
            Color::from_rgb(220, 138, 108),
        ];
        let mode = m.state.energy_mode.as_str();
        let legends: &[&str] = match mode {
            "bands" => &["Sub", "Bass", "Low mid", "Mid", "High"],
            "activity" => &["Density", "Attacks"],
            _ => &["400 ms", "3 s"],
        };
        let color = |i: usize| {
            if mode == "bands" {
                colors[i]
            } else if i == 0 {
                mint
            } else {
                colors[3]
            }
        };
        for (i, name) in legends.iter().enumerate() {
            let x = r.left + 10. + (i % 2) as f32 * 68.;
            if x + 58. < t.left {
                ui.text(
                    name,
                    x,
                    r.top + 43. + (i / 2) as f32 * 14.,
                    11.,
                    color(i),
                    false,
                )
            }
        }
        ui.canvas.clip_rect(
            Rect::from_ltrb(t.left, r.top + 28., t.right, bottom),
            None,
            false,
        );
        let pos = |s: f64| self.seconds_position(s, m);
        let max = bars
            .iter()
            .filter_map(|b| b["onset_count"].as_f64())
            .fold(1., f64::max);
        for b in bars {
            let x = pos(b["start_seconds"].as_f64().unwrap());
            let right = pos(b["end_seconds"].as_f64().unwrap());
            if right < t.left || x > t.right {
                continue;
            }
            ui.fill(Rect::from_xywh(x, bottom - h, 1., h), LINE.with_a(90));
            let width = (right - x - 1.).max(0.5);
            if mode == "bands" {
                let mut y = bottom;
                for i in 0..5 {
                    let v = b["band_fraction"][i].as_f64().unwrap_or(0.) as f32 * h;
                    y -= v;
                    ui.fill(Rect::from_xywh(x, y, width, v), color(i));
                }
            } else if mode == "activity" {
                for (i, v) in [
                    b["density"].as_f64().unwrap_or(0.),
                    b["onset_count"].as_f64().unwrap_or(0.) / max,
                ]
                .into_iter()
                .enumerate()
                {
                    let height = h * v as f32;
                    ui.fill(
                        Rect::from_xywh(
                            x + i as f32 * width / 2.,
                            bottom - height,
                            width / 2.,
                            height,
                        ),
                        color(i),
                    );
                }
            }
        }
        if mode == "loudness" {
            for (i, key) in ["momentary_lufs", "short_term_lufs"].iter().enumerate() {
                let mut paint = Ink::paint(color(i));
                paint.set_stroke_width(1.5);
                let mut prev = None;
                for (j, v) in e.report[*key].as_array().unwrap().iter().enumerate() {
                    let x = pos(j as f64 * 0.1);
                    let y = bottom
                        - h * ((v.as_f64().unwrap_or(-60.) as f32 + 60.) / 60.).clamp(0., 1.);
                    if let Some(p) = prev {
                        ui.canvas.draw_line(p, (x, y), &paint);
                    }
                    prev = Some((x, y));
                }
            }
        }
        ui.canvas.restore();
    }
    pub(super) fn energy_tooltip(&self, ui: &Ink, m: &Studio) {
        let Some(p) = m.energy.pointer else { return };
        if self.energy_hit(p) != Some(Control::Timeline) {
            return;
        }
        let s = self.pointer_seconds(p, m);
        let v = &m.energy.report;
        let Some(bars) = v["bars"].as_array() else {
            return;
        };
        let Some(b) = bars.get(bars.partition_point(|b| b["end_seconds"].as_f64().unwrap() <= s))
        else {
            return;
        };
        let num = |x: &Value| x.as_f64().map_or("—".into(), |v| format!("{v:.2}"));
        let i = (s * 10.) as usize;
        let detail = match m.state.energy_mode.as_str() {
            "bands" => format!(
                "{} dBFS",
                (0..5)
                    .map(|j| num(&b["bands_dbfs"][j]))
                    .collect::<Vec<_>>()
                    .join(" / ")
            ),
            "activity" => format!(
                "{} attacks · {:.1}% active",
                b["onset_count"],
                b["density"].as_f64().unwrap_or(0.) * 100.
            ),
            _ => format!(
                "{} / {} LUFS · RMS {} dBFS",
                num(&v["momentary_lufs"][i]),
                num(&v["short_term_lufs"][i]),
                num(&b["rms_dbfs"])
            ),
        };
        let r = self.energy_rect();
        let bar = b["bar"]
            .as_u64()
            .map_or(String::new(), |n| format!("Bar {n}  ·  "));
        let tip = Rect::from_ltrb(r.left + 5., r.top + 2., r.right - 5., r.top + 26.);
        ui.round(tip, AUDIO, 4.);
        ui.clipped_text(
            &format!("{bar}{s:.2} s    {detail}"),
            Rect::from_ltrb(tip.left + 7., tip.top, tip.right, tip.bottom),
            tip.top + 16.,
            11.,
            TEXT,
            true,
        );
    }
}
