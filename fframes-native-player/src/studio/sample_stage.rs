use super::*;
use serde_json::{Value, json};
use std::sync::mpsc::Receiver;

pub(crate) fn curve(t: f64, mode: &str, bend: f64) -> f64 {
    let t = t.powf(2f64.powf(3. * bend));
    match mode {
        "step" => 0.,
        "smooth" => t * t * (3. - 2. * t),
        _ => t,
    }
}
struct AutomationPoint<'a> {
    beat: f64,
    value: f64,
    interpolation: &'a str,
    bend: f64,
}

#[derive(Clone, Copy)]
pub(crate) struct LanePlot {
    pub bounds: Rect,
    pub duration: f64,
    pub start: f64,
    pub end: f64,
    pub tempo: f64,
    pub snap_beats: f64,
}
impl LanePlot {
    pub(crate) fn position(self, beat: f64, value: f64) -> Point {
        Point::new(
            self.bounds.left
                + self.bounds.width()
                    * ((self.start + beat * 60. / self.tempo) / self.duration) as f32,
            self.bounds.bottom - self.bounds.height() * value as f32,
        )
    }
    pub fn values(self, p: Point) -> (f64, f64) {
        let seconds = self.duration * f64::from((p.x - self.bounds.left) / self.bounds.width());
        let beat = (seconds - self.start) * self.tempo / 60.;
        let beat = (if self.snap_beats > 0. {
            (beat / self.snap_beats).round() * self.snap_beats
        } else {
            beat
        })
        .clamp(
            0.,
            (((self.end - self.start) * self.tempo / 60.) - 0.001).clamp(0., 2048.),
        );
        let value = f64::from(((self.bounds.bottom - p.y) / self.bounds.height()).clamp(0., 1.));
        (
            (beat * 10000.).round() / 10000.,
            (value * 10000.).round() / 10000.,
        )
    }
    pub fn nearest(self, p: Point, points: &[Value], param: &str) -> Option<usize> {
        points
            .iter()
            .enumerate()
            .filter(|(_, v)| v["parameter"] == param)
            .filter_map(|(i, v)| {
                Some((
                    i,
                    (self.position(v["beat"].as_f64()?, v["value"].as_f64()?) - p).length(),
                ))
            })
            .filter(|(_, d)| *d <= 8.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|v| v.0)
    }
}
pub(crate) struct LaneDrag {
    pub input: Value,
    pub plugin: Value,
    pub stage: usize,
    pub param: String,
    pub original: Value,
    pub points: Vec<Value>,
    pub index: usize,
    pub plot: LanePlot,
    pub down: Point,
    pub start_beat: f64,
    pub segment: bool,
    pub range: bool,
}

impl LaneDrag {
    /// Move the grabbed point, keeping its outgoing curve and consuming only
    /// points on this parameter whose times the drag has passed.
    pub fn move_point(&mut self, beat: f64, value: f64) {
        let from = self.points[self.index]["beat"].as_f64().unwrap();
        self.points[self.index]["beat"] = json!(beat);
        self.points[self.index]["value"] = json!(value);
        let swept = from.min(beat)..=from.max(beat);
        let grabbed = self.index;
        let mut read = 0;
        self.points.retain(|p| {
            let keep = read == grabbed
                || p["parameter"] != self.param
                || !p["beat"].as_f64().is_some_and(|t| swept.contains(&t));
            if !keep && read < grabbed {
                self.index -= 1;
            }
            read += 1;
            keep
        });
    }
}

#[derive(Default)]
pub(crate) struct SampleStage {
    pub open: bool,
    pub beats_grid: bool,
    pub snap: f64,
    pub shape_cycles: Option<u8>,
    pub shape_depth: Option<f64>,
    pub selected: Option<f64>,
    pub shape_range: Option<[f64; 2]>,
    pub live: Option<crate::projects::processing::plugins::Live>,
    pub expanded: bool,
    pub show_all_parameters: bool,
    pub parameter_filter: String,
    pub preview_output: Option<(String, usize)>,
    // Explicit file choices take priority until the next Arrange selection.
    pub input: Option<Value>,
    revision: Option<u64>,
    key: String,
    pub(crate) name: String,
    pub(crate) region: Option<String>,
    range: Option<Range<f64>>,
    pub(crate) duration: f64,
    waveform: Option<Waveform>,
    recipe: Value,
    pub(crate) focus: Option<(usize, String)>,
    pub(crate) lane_recipe: Value,
    pub(crate) lane_plot: std::cell::Cell<Option<LanePlot>>,
    pub(crate) lane_drag: Option<LaneDrag>,
    loading: Option<Receiver<Result<(f64, Vec<f32>), String>>>,
    peaks: Vec<f32>,
    message: String,
}

impl SampleStage {
    pub fn show(&mut self, input: Option<Value>) {
        self.open = true;
        self.input = input;
        self.revision = None;
    }
    pub fn pending(&self) -> bool {
        self.open && self.loading.is_some()
    }
    pub fn info(&self) -> Value {
        if !self.open {
            return Value::Null;
        }
        json!({"shape_cycles":self.shape_cycles.unwrap_or(1),"shape_depth":self.shape_depth.unwrap_or(1.),"grid":if self.beats_grid{"beats"}else{"seconds"},"snap":self.snap,"selected_beat":self.selected,"shape_range":self.shape_range,"live":self.live.as_ref().map(|l|l.status()),"automation_plot":self.lane_plot.get().map(|p|[p.bounds.left,p.bounds.top,p.bounds.right,p.bounds.bottom]),"source":self.name,"region_id":self.region,"duration_seconds":self.duration,"highlight_seconds":self.range.as_ref().map(|r|[r.start,r.end]),"notes":self.recipe["notes"].as_array().map_or(0,Vec::len),"automation_lanes":self.lanes().len(),"focused_parameter":self.focus.as_ref().map(|(stage,key)|json!({"stage":stage,"parameter":key})),"loading":self.pending(),"message":self.message})
    }
    fn lanes(&self) -> Vec<(&str, &str, Vec<AutomationPoint<'_>>)> {
        Self::recipe_lanes(&self.recipe)
    }
    fn recipe_lanes(recipe: &Value) -> Vec<(&str, &str, Vec<AutomationPoint<'_>>)> {
        let mut lanes = vec![];
        for stage in
            std::iter::once(recipe).chain(recipe["effects"].as_array().into_iter().flatten())
        {
            let mut grouped = std::collections::BTreeMap::new();
            for p in stage["automation"].as_array().into_iter().flatten() {
                if let (Some(k), Some(t), Some(v)) = (
                    p["parameter"].as_str(),
                    p["beat"].as_f64(),
                    p["value"].as_f64(),
                ) {
                    grouped
                        .entry(k)
                        .or_insert_with(Vec::new)
                        .push(AutomationPoint {
                            beat: t,
                            value: v,
                            bend: p["bend"].as_f64().unwrap_or(0.),
                            interpolation: p["interpolation"].as_str().unwrap_or("step"),
                        });
                }
            }
            for (k, mut points) in grouped {
                points.sort_by(|a, b| a.beat.total_cmp(&b.beat));
                if points[0].beat > 0.
                    && let Some(v) = stage["parameters"][k].as_f64()
                {
                    points.insert(
                        0,
                        AutomationPoint {
                            beat: 0.,
                            value: v,
                            interpolation: "step",
                            bend: 0.,
                        },
                    )
                }
                lanes.push((stage["plugin"].as_str().unwrap_or_default(), k, points));
            }
        }
        lanes
    }
    fn clear(&mut self, key: String) {
        self.key = key;
        self.selected = None;
        self.shape_range = None;
        self.live = None;
        self.focus = None;
        self.lane_plot.set(None);
        self.lane_drag = None;
        self.lane_recipe = Value::Null;
        self.waveform = None;
        self.loading = None;
        self.peaks.clear();
        self.duration = 0.;
        self.recipe = Value::Null;
        self.message.clear();
    }
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.loading else {
            return false;
        };
        match rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Ok(Ok((duration, peaks))) => {
                self.duration = duration;
                self.peaks = peaks;
                self.message.clear();
            }
            _ => self.message = "Audio unavailable".into(),
        }
        self.loading = None;
        true
    }
}

impl Studio {
    pub(crate) fn sample_settings_open(&self) -> bool {
        self.metadata_input.as_ref().is_some_and(|(kind, _, _)| {
            kind == "audio_job"
                || kind.starts_with("plugin_")
                || kind == "match"
                || kind == "inspection"
        })
    }

    pub fn update_sample_stage<'a>(&mut self, media: Option<&'a dyn MediaProvider<'a>>) {
        let v = &mut self.sample_stage;
        if !v.open || v.revision == Some(self.timeline_revision) {
            return;
        }
        v.revision = Some(self.timeline_revision);
        let input = v.input.as_ref().cloned().unwrap_or_default();
        let id = input["region"].as_str().or_else(|| {
            if input.is_null() && self.selection.len() == 1 {
                self.selection.first().map(String::as_str)
            } else {
                None
            }
        });
        let region = id.and_then(|id| {
            self.arrangement
                .tracks
                .iter()
                .flat_map(|t| &t.regions)
                .find(|r| r.id == id)
        });
        v.region = region.map(|r| r.id.clone());
        v.range = region.map(|r| {
            let a = f64::from(r.mix.offset);
            a..a + r.duration * f64::from(r.mix.rate)
        });
        let Some(host) = &self.workspace else { return };
        let w = host.lock().unwrap();
        if let Some(spec) = input["library"].as_str() {
            v.range = input["start"]
                .as_f64()
                .zip(input["end"].as_f64())
                .map(|(a, b)| a..b);
            let key = format!("library:{spec}");
            if key == v.key {
                return;
            }
            v.clear(key);
            v.name = spec.rsplit('/').next().unwrap_or(spec).into();
            let Ok(path) = crate::projects::library::Source::parse(spec)
                .and_then(|s| w.catalog.indexed_path(&s))
            else {
                v.message = "Library sample unavailable".into();
                return;
            };
            let (tx, rx) = std::sync::mpsc::channel();
            v.loading = Some(rx);
            v.message = "Loading waveform…".into();
            std::thread::spawn(move || {
                let result = crate::projects::document::decode(&path).and_then(|audio| {
                    let AudioData::Preloaded(d) = audio else {
                        return Err("Audio unavailable".into());
                    };
                    let duration = d.samples.len() as f64 / d.sample_rate as f64;
                    Ok((
                        duration,
                        waveform_bins(&d, 0., duration, 2048, false)
                            .relative_peaks
                            .to_vec(),
                    ))
                });
                let _ = tx.send(result);
            });
            return;
        }
        let asset = w.current.as_ref().and_then(|s| {
            s.doc.assets.iter().find(|a| {
                Some(a.id.as_str()) == input["asset"].as_str()
                    || region.is_some_and(|r| r.sample == a.name)
            })
        });
        let Some(name) = asset
            .map(|a| a.name.as_str())
            .or_else(|| region.map(|r| r.sample.as_str()))
        else {
            v.clear(String::new());
            v.name.clear();
            v.message = "Select a region or open a sample from Project Media".into();
            return;
        };
        let key = format!("asset:{}", asset.map_or(name, |a| &a.id));
        if key != v.key {
            v.clear(key);
            v.name = name.into();
            v.recipe = asset
                .and_then(|a| a.processing.as_ref())
                .map(|p| p["recipe"].clone())
                .unwrap_or_default();
            drop(w);
            if let Some(AudioData::Preloaded(data)) = media.and_then(|m| m.resolve_audio(&v.name)) {
                v.duration = data.samples.len() as f64 / data.sample_rate as f64;
                v.waveform = Some(waveform_bins(data, 0., v.duration, 2048, false));
            } else {
                v.message = "Relink this sample to view its waveform".into()
            }
        }
        if let Some(r) = &mut v.range {
            r.end = r.end.min(v.duration);
            r.start = r.start.min(r.end)
        }
    }
}

impl StudioLayout {
    pub(crate) fn stage_tab_strip(&self) -> Rect {
        Rect::from_xywh(self.stage.left, self.stage.top, self.stage.width(), 35.)
    }
    pub(super) fn lower_editor_panel(&self) -> Rect {
        if self.sample_editor_expanded {
            return Rect::from_ltrb(
                if self.portrait {
                    0.
                } else {
                    self.timeline.left
                },
                0.,
                if self.portrait {
                    self.window_width
                } else {
                    self.timeline.right
                },
                self.timeline.bottom,
            );
        }
        Rect::from_ltrb(
            self.timeline.left,
            self.harmony_top(),
            self.timeline.right,
            self.timeline.bottom,
        )
    }

    pub(super) fn lower_editor_tabs(&self) -> [Rect; 2] {
        let panel = self.lower_editor_panel();
        let y = panel.top + 8.;
        [
            Rect::from_xywh(panel.left + 6., y, 78., 24.),
            Rect::from_xywh(panel.left + 84., y, 108., 24.),
        ]
    }

    pub(super) fn lower_editor_strip(&self) -> Rect {
        let panel = self.lower_editor_panel();
        Rect::from_xywh(panel.left, panel.top, panel.width(), 42.)
    }

    pub(crate) fn lower_editor_tab_bounds(&self) -> Option<Rect> {
        if self.harmonic_height <= 0. && !self.sample_editor_expanded {
            return None;
        }
        let strip = self.lower_editor_strip();
        Some(Rect::from_xywh(strip.left + 3., strip.top + 4., 198., 34.))
    }

    pub(crate) fn sample_editor_toolbar(&self) -> Option<Rect> {
        self.plugin_chain_panel()?;
        let strip = self.lower_editor_strip();
        let left = strip.left + 206.;
        let right = strip.right - 4.;
        (right - left >= 215.)
            .then(|| Rect::from_ltrb(left, strip.top + 4., right, strip.bottom - 4.))
    }

    fn sample_editor_content(&self) -> Rect {
        let mut panel = self.lower_editor_panel();
        panel.top = self.lower_editor_strip().bottom;
        panel
    }

    pub(crate) fn stage_content(&self) -> Rect {
        let mut content = self.stage;
        content.top = self.stage_tab_strip().bottom.min(content.bottom);
        content
    }
    pub(crate) fn plugin_chain_panel(&self) -> Option<Rect> {
        let stage = self.sample_editor_content();
        if !cfg!(any(target_os = "macos", windows)) || stage.width() < 215. || stage.height() < 155.
        {
            return None;
        }
        let width = if self.track_headers_visible() {
            self.track_header_width.max(184.)
        } else {
            218.
        }
        .min((stage.width() - 220.).max(80.));
        Some(Rect::from_xywh(
            stage.left,
            stage.top,
            width,
            stage.height(),
        ))
    }
    pub(crate) fn sample_details_visible(&self) -> bool {
        let panel = self.sample_editor_content();
        self.plugin_chain_panel()
            .is_some_and(|chain| panel.height() >= 300. && panel.right - chain.right >= 240.)
    }

    pub(crate) fn sample_editor_height(&self) -> f32 {
        self.lower_editor_panel().height()
    }

    pub(crate) fn editor_dock(&self) -> Option<Rect> {
        self.editor_dock_with_settings(false)
    }

    pub(crate) fn editor_dock_with_settings(&self, settings_open: bool) -> Option<Rect> {
        let chain = self.plugin_chain_panel()?;
        let panel = self.sample_editor_content();
        let width = panel.right - chain.right;
        let footer = if width >= 575. { 53. } else { 84. };
        let height = if settings_open {
            (panel.height() * 0.44).clamp(147., 248.)
        } else if self.sample_details_visible() {
            footer + 92.
        } else {
            footer
        }
        .min(panel.height() - 52.);
        Some(Rect::from_ltrb(
            chain.right,
            panel.bottom - height,
            panel.right,
            panel.bottom,
        ))
    }

    pub(super) fn draw_sample_stage(&self, ui: &Ink<'_>, v: &SampleStage, settings_open: bool) {
        v.lane_plot.set(None);
        let mut panel = self.sample_editor_content();
        let dock = self.editor_dock_with_settings(settings_open);
        if let (Some(chain), Some(dock)) = (self.plugin_chain_panel(), dock) {
            ui.fill(chain, SURFACE);
            ui.fill(dock, SURFACE);
            panel.left = chain.right;
            panel.bottom = dock.top;
        }
        ui.canvas.save();
        ui.canvas.clip_rect(panel, None, false);
        ui.fill(panel, CANVAS);
        if dock.is_some() {
            ui.fill(
                Rect::from_xywh(panel.left, panel.top, 1., panel.height()),
                LINE,
            );
        }
        let x = panel.left + 16.;
        let y = panel.top + 22.;
        let width = (panel.width() - 32.).max(1.);
        let label = |text: &str, baseline: f32, color, bold| {
            ui.clipped_text(
                text,
                Rect::from_xywh(x, baseline - 15., width, 19.),
                baseline,
                12.,
                color,
                bold,
            )
        };
        let mut title = v.name.clone();
        if v.duration > 0. {
            title.push_str(&format!("   ·   {:.3} s", v.duration));
            if let Some(range) = &v.range
                && (range.start > 0.001 || (range.end - v.duration).abs() > 0.001)
            {
                title.push_str(&format!("   ·   {:.3}–{:.3} s", range.start, range.end));
            }
        }
        label(&title, y, TEXT, true);
        if !v.message.is_empty() || v.duration <= 0. {
            label(&v.message, y + 24., QUIET, false);
            ui.canvas.restore();
            return;
        }
        let detailed = self.sample_details_visible() && !settings_open;
        let notes = if detailed {
            v.recipe["notes"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
        } else {
            &[]
        };
        let preview = v.lane_drag.as_ref().map(|d| {
            let mut recipe = v.lane_recipe.clone();
            recipe["automation"] = json!(
                d.points
                    .iter()
                    .filter(|p| p["parameter"] == d.param)
                    .collect::<Vec<_>>()
            );
            recipe
        });
        let lane_recipe = preview.as_ref().unwrap_or(&v.lane_recipe);
        let mut lanes = if !detailed {
            vec![]
        } else if lane_recipe.is_object() {
            SampleStage::recipe_lanes(lane_recipe)
        } else if let Some((i, key)) = &v.focus {
            let stage = if *i == 0 {
                &v.recipe
            } else {
                &v.recipe["effects"][*i - 1]
            };
            SampleStage::recipe_lanes(stage)
                .into_iter()
                .filter(|(_, k, _)| *k == key)
                .collect()
        } else {
            v.lanes()
        };
        lanes.truncate(1);
        let tempo = v.recipe["tempo"].as_f64().unwrap_or(120.).max(1.);
        let secs = |t: f64| x + width * (t / v.duration).clamp(0., 1.) as f32;
        let beat = |b: f64| secs(b * 60. / tempo);
        let ruler = panel.height() >= 100. && width >= 120.;
        let top = y + if ruler { 26. } else { 12. };
        let mut grid_x = Vec::new();
        if ruler {
            let grid_tempo = lane_recipe["tempo"].as_f64().unwrap_or(tempo);
            let unit = if v.beats_grid { 60. / grid_tempo } else { 1. };
            let origin = if v.beats_grid || v.snap > 0. {
                v.range.as_ref().map_or(0., |r| r.start)
            } else {
                0.
            };
            let rough = v.duration / unit / (width / 85.).floor().max(1.) as f64;
            let decade = 10_f64.powf(rough.log10().floor());
            let interval = [1., 2., 5., 10.]
                .into_iter()
                .map(|n| n * decade)
                .find(|n| *n >= rough)
                .unwrap_or(rough);
            let spacing = if v.snap > 0. {
                v.snap
            } else if v.beats_grid {
                2_f64.powf(rough.log2().ceil())
            } else {
                interval
            };
            let stride = (rough / spacing).ceil().max(1.) as i64;
            let step = spacing * unit;
            let density = ((v.duration / step) / (width as f64 / 3.)).ceil().max(1.) as usize;
            for n in ((-origin / step).ceil() as i64
                ..=((v.duration - origin) / step).floor() as i64)
                .step_by(density)
            {
                let t = origin + n as f64 * step;
                let left = secs(t);
                if detailed {
                    grid_x.push(left);
                }
                ui.fill(Rect::from_xywh(left, top - 4., 1., 4.), LINE);
                if left + 44. <= x + width && n.rem_euclid(stride) == 0 {
                    let tick = if v.beats_grid {
                        format!("{} b", (n as f64 * spacing * 100.).round() / 100.)
                    } else if step >= 1. && origin == 0. {
                        format!("{t:.0} s")
                    } else if interval >= 0.1 {
                        format!("{t:.1} s")
                    } else {
                        format!("{t:.2} s")
                    };
                    ui.clipped_text(
                        &tick,
                        Rect::from_xywh(left, top - 19., 55., 14.),
                        top - 7.,
                        10.,
                        QUIET,
                        false,
                    );
                }
            }
        }
        let bottom = (panel.bottom - 8.).max(top + 16.);
        let height = bottom - top;
        let mint = Color::from_rgb(137, 211, 163);
        let wave_h = if notes.is_empty() && lanes.is_empty() {
            height
        } else {
            if notes.is_empty() {
                height - (height * 0.29).clamp(64., 100.).min(height * 0.62)
            } else {
                height * 0.46
            }
        };
        let mid = top + wave_h / 2.;
        let peaks = v
            .waveform
            .as_ref()
            .map_or(v.peaks.as_slice(), |w| w.relative_peaks.as_ref());
        ui.fill(Rect::from_xywh(x, mid, width, 1.), LINE);
        let step = width / peaks.len().max(1) as f32;
        for (i, p) in peaks.iter().enumerate() {
            let a = p * wave_h * 0.43;
            ui.fill(
                Rect::from_xywh(x + i as f32 * step, mid - a, step.max(1.), 2. * a),
                mint,
            );
        }
        let mut row = top + wave_h;
        let remaining = height - wave_h;
        if !notes.is_empty() {
            let pitch = |n: &Value| n["pitch"].as_f64().unwrap_or(60.);
            let lo = notes.iter().map(pitch).fold(127., f64::min);
            let hi = notes.iter().map(pitch).fold(0., f64::max);
            let nh = if lanes.is_empty() {
                remaining
            } else {
                (remaining * 0.5).min((remaining - 60.).max(remaining * 0.25))
            };
            let unit = (nh - 4.).max(1.) / (hi - lo + 1.) as f32;
            ui.fill(Rect::from_xywh(x, row, width, 1.), LINE);
            for n in notes {
                let start = n["start"].as_f64().unwrap_or(0.);
                let end = start + n["duration"].as_f64().unwrap_or(0.);
                let cy = row + 2. + (hi - pitch(n)) as f32 * unit + unit / 2.;
                let size = unit.clamp(1., 8.);
                ui.fill(
                    Rect::from_xywh(
                        beat(start),
                        cy - size / 2.,
                        (beat(end) - beat(start)).max(1.),
                        size,
                    ),
                    mint.with_a((85. + n["velocity"].as_f64().unwrap_or(96.) * 1.3) as u8),
                );
            }
            row += nh;
        }
        let lane_h = (top + height - row) / lanes.len().max(1) as f32;
        let lane_top = row;
        for (index, (_, _, points)) in lanes.iter().enumerate() {
            ui.fill(Rect::from_xywh(x, row, width, 1.), LINE);
            for column in &grid_x {
                ui.fill(
                    Rect::from_xywh(*column, row + 1., 1., lane_h - 1.),
                    LINE.with_a(110),
                );
            }
            for fraction in [0.5, 0.75] {
                ui.fill(
                    Rect::from_xywh(x, row + lane_h * fraction, width, 1.),
                    LINE.with_a(110),
                );
            }
            let plot = LanePlot {
                bounds: Rect::from_ltrb(
                    x,
                    row + if lane_h >= 23. { 16. } else { 2. },
                    x + width,
                    row + lane_h - 2.,
                ),
                duration: v.duration,
                start: v.range.as_ref().map_or(0., |r| r.start),
                end: v.range.as_ref().map_or(v.duration, |r| r.end),
                snap_beats: if v.beats_grid {
                    v.snap
                } else {
                    v.snap * lane_recipe["tempo"].as_f64().unwrap_or(tempo) / 60.
                },
                tempo: lane_recipe["tempo"].as_f64().unwrap_or(tempo).max(1.),
            };
            if plot.bounds.height() > 1. && lane_recipe.is_object() {
                v.lane_plot.set(Some(plot));
            }
            if let Some([a, b]) = v.shape_range {
                let x0 = plot.position(a, 0.).x;
                let x1 = plot.position(b, 0.).x;
                ui.fill(
                    Rect::from_ltrb(x0.min(x1), plot.bounds.top, x0.max(x1), plot.bounds.bottom),
                    mint.with_a(30),
                );
            }
            let beat = |b: f64| plot.position(b, 0.).x;
            let line = |value: f64| plot.position(0., value).y;
            let mut path = fframes_skia_renderer::skia_safe::PathBuilder::new();
            path.move_to((beat(points[0].beat), line(points[0].value)));
            for pair in points.windows(2) {
                let (a, b) = (&pair[0], &pair[1]);
                let (x0, y0) = (beat(a.beat), line(a.value));
                let (x1, y1) = (beat(b.beat), line(b.value));
                if a.bend != 0. && a.interpolation != "step" {
                    for i in 1..=32 {
                        let t = i as f64 / 32.;
                        let w =
                            crate::studio::sample_stage::curve(t, a.interpolation, a.bend) as f32;
                        path.line_to((x0 + (x1 - x0) * t as f32, y0 + (y1 - y0) * w));
                    }
                    continue;
                }
                match a.interpolation {
                    "smooth" => {
                        // Cubic smoothstep with linear time, matching the helper.
                        let dx = (x1 - x0) / 3.;
                        path.cubic_to((x0 + dx, y0), (x1 - dx, y1), (x1, y1));
                    }
                    "linear" => {
                        path.line_to((x1, y1));
                    }
                    _ => {
                        path.line_to((x1, y0)).line_to((x1, y1));
                    }
                }
            }
            path.line_to((x + width, line(points.last().unwrap().value)));
            let mut paint = Ink::paint(if index % 2 == 0 { ORANGE } else { mint });
            paint
                .set_style(fframes_skia_renderer::skia_safe::PaintStyle::Stroke)
                .set_anti_alias(true)
                .set_stroke_width(1.5);
            ui.canvas.draw_path(&path.detach(), &paint);
            if preview.is_some() || lane_recipe["static"] != true {
                paint.set_style(fframes_skia_renderer::skia_safe::PaintStyle::Fill);
                for p in lane_recipe["automation"].as_array().into_iter().flatten() {
                    if let (Some(t), Some(val)) = (p["beat"].as_f64(), p["value"].as_f64()) {
                        ui.canvas.draw_circle(plot.position(t, val), 4., &paint);
                        if v.selected == Some(t) {
                            let mut ring = Ink::paint(Color::WHITE);
                            ring.set_style(fframes_skia_renderer::skia_safe::PaintStyle::Stroke)
                                .set_stroke_width(1.5);
                            ui.canvas.draw_circle(plot.position(t, val), 6., &ring);
                        }
                    }
                }
            }
            row += lane_h;
        }
        if let Some(r) = &v.range {
            let (a, b) = (secs(r.start), secs(r.end));
            ui.fill(Rect::from_xywh(a, top, b - a, height), mint.with_a(32));
            for edge in [a, b] {
                ui.fill(Rect::from_xywh(edge, top, 1.5, height), mint);
            }
            for (l, right) in [(x, a), (b, x + width)] {
                ui.fill(
                    Rect::from_xywh(l, top, right - l, height),
                    CANVAS.with_a(150),
                );
            }
        }
        if lane_h >= 23. {
            row = lane_top;
            for (plugin, key, _) in lanes {
                label(
                    &format!(
                        "{}  ·  {}{}",
                        plugin.rsplit('/').next().unwrap_or(plugin),
                        key.replace('_', " "),
                        if v.lane_recipe["static"] == true {
                            "  ·  Click to add a point"
                        } else {
                            ""
                        }
                    ),
                    row + 14.,
                    QUIET,
                    false,
                );
                row += lane_h;
            }
        }
        ui.canvas.restore();
    }
}

#[cfg(test)]
mod inline_automation_tests {
    use super::*;
    #[test]
    fn sweep_owns_crossed_times_only_on_its_parameter() {
        let make =
            |key, beat| json!({"parameter":key,"beat":beat,"value":0.5,"interpolation":"smooth"});
        let original = vec![
            make("mix", 2.),
            make("mix", 4.),
            make("drive", 2.),
            make("mix", 3.),
            make("mix", 6.),
        ];
        let mut drag = LaneDrag {
            input: Value::Null,
            plugin: Value::Null,
            stage: 0,
            param: "mix".into(),
            original: json!(original),
            points: original.clone(),
            index: 1,
            plot: LanePlot {
                bounds: Rect::from_ltrb(0., 0., 100., 100.),
                start: 0.,
                end: 8.,
                duration: 8.,
                tempo: 120.,
                snap_beats: 0.,
            },
            down: Point::new(0., 0.),
            start_beat: 4.,
            segment: false,
            range: false,
        };
        drag.move_point(2., 0.75);
        assert_eq!(drag.index, 0);
        assert_eq!(drag.points.len(), 3);
        assert_eq!(drag.points[1], original[2]);
        drag.move_point(6., 0.25);
        assert_eq!(drag.points.len(), 2);
        assert_eq!(
            drag.points[0],
            json!({"parameter":"mix","beat":6.,"value":0.25,"interpolation":"smooth"})
        );
        assert_eq!(drag.original, json!(original));
    }
    #[test]
    fn hit_testing_uses_the_waveform_clock_and_trim_origin() {
        let plot = LanePlot {
            bounds: Rect::from_ltrb(100., 10., 1100., 110.),
            duration: 10.,
            start: 2.,
            end: 8.,
            snap_beats: 0.,
            tempo: 120.,
        };
        let p = plot.position(4., 0.75);
        assert_eq!(p, Point::new(500., 35.));
        assert_eq!(plot.values(p), (4., 0.75));
        assert!(plot.values(Point::new(1200., 0.)).0 < 12.);
        let points = vec![
            json!({"parameter":"mix","beat":4.,"value":0.75}),
            json!({"parameter":"feedback","beat":4.,"value":0.75}),
        ];
        assert_eq!(plot.nearest(p, &points, "feedback"), Some(1));
        assert_eq!(
            plot.nearest(Point::new(550., 35.), &points, "feedback"),
            None
        );
    }
}
