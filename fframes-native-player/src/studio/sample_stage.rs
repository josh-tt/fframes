use super::*;
use serde_json::{Value, json};
use std::sync::mpsc::Receiver;

struct AutomationPoint<'a> {
    beat: f64,
    value: f64,
    interpolation: &'a str,
}

#[derive(Default)]
pub(crate) struct SampleStage {
    pub open: bool,
    // Explicit file choices take priority until the next Arrange selection.
    pub input: Option<Value>,
    revision: Option<u64>,
    key: String,
    name: String,
    region: Option<String>,
    range: Option<Range<f64>>,
    duration: f64,
    waveform: Option<Waveform>,
    recipe: Value,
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
        json!({"source":self.name,"region_id":self.region,"duration_seconds":self.duration,"highlight_seconds":self.range.as_ref().map(|r|[r.start,r.end]),"notes":self.recipe["notes"].as_array().map_or(0,Vec::len),"automation_lanes":self.lanes().len(),"loading":self.pending(),"message":self.message})
    }
    fn lanes(&self) -> Vec<(&str, &str, Vec<AutomationPoint<'_>>)> {
        let mut lanes = vec![];
        for stage in std::iter::once(&self.recipe)
            .chain(self.recipe["effects"].as_array().into_iter().flatten())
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
    pub(super) fn draw_sample_stage(&self, ui: &Ink<'_>, v: &SampleStage) {
        let panel = self.stage;
        ui.canvas.save();
        ui.canvas.clip_rect(panel, None, false);
        ui.fill(panel, CANVAS);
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
            if let Some(range) = &v.range {
                title.push_str(&format!("   ·   {:.3}–{:.3} s", range.start, range.end));
            }
        }
        label(&title, y, TEXT, true);
        if !v.message.is_empty() || v.duration <= 0. {
            label(&v.message, y + 24., QUIET, false);
            ui.canvas.restore();
            return;
        }
        let notes = v.recipe["notes"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let lanes = v.lanes();
        let tempo = v.recipe["tempo"].as_f64().unwrap_or(120.).max(1.);
        let secs = |t: f64| x + width * (t / v.duration).clamp(0., 1.) as f32;
        let beat = |b: f64| secs(b * 60. / tempo);
        let top = y + 12.;
        let bottom = (panel.bottom - 44.).max(top + 16.);
        let h = bottom - top;
        let mint = Color::from_rgb(138, 194, 168);
        let details = std::iter::once(&v.recipe)
            .chain(v.recipe["effects"].as_array().into_iter().flatten())
            .filter_map(|s| {
                let name = s["plugin"].as_str()?.rsplit('/').next()?;
                let values = s["parameters"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(k, val)| format!("{k} {:.0}%", val.as_f64().unwrap_or(0.) * 100.))
                    .collect::<Vec<_>>()
                    .join("   ");
                Some(format!("{name}  {values}"))
            })
            .collect::<Vec<_>>()
            .join("   →   ");
        let footer = if details.is_empty() { 0. } else { 22. };
        let height = (h - footer).max(12.);
        let wave_h = if notes.is_empty() && lanes.is_empty() {
            height
        } else {
            height * 0.46
        };
        let mid = top + wave_h / 2.;
        let peaks = v
            .waveform
            .as_ref()
            .map_or(v.peaks.as_slice(), |w| w.relative_peaks.as_ref());
        ui.fill(Rect::from_xywh(x, mid, width, 1.), LINE);
        let step = width / peaks.len().max(1) as f32;
        for (i, p) in peaks.iter().enumerate() {
            let a = p * wave_h * 0.48;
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
                remaining * 0.5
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
        for (_, _, points) in &lanes {
            ui.fill(Rect::from_xywh(x, row, width, 1.), LINE);
            let line = |value: f64| {
                row + lane_h
                    - 2.
                    - (lane_h - if lane_h >= 23. { 18. } else { 4. }).max(1.) * value as f32
            };
            let mut path = fframes_skia_renderer::skia_safe::PathBuilder::new();
            path.move_to((beat(points[0].beat), line(points[0].value)));
            for pair in points.windows(2) {
                let (a, b) = (&pair[0], &pair[1]);
                let (x0, y0) = (beat(a.beat), line(a.value));
                let (x1, y1) = (beat(b.beat), line(b.value));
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
            let mut paint = Ink::paint(ORANGE);
            paint
                .set_style(fframes_skia_renderer::skia_safe::PaintStyle::Stroke)
                .set_anti_alias(true)
                .set_stroke_width(1.5);
            ui.canvas.draw_path(&path.detach(), &paint);
            row += lane_h;
        }
        if let Some(r) = &v.range {
            let (a, b) = (secs(r.start), secs(r.end));
            ui.fill(Rect::from_xywh(a, top, b - a, height), mint.with_a(32));
            for edge in [a, b] {
                ui.fill(Rect::from_xywh(edge, top, 1.5, height), ORANGE);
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
                    &format!("{} · {key}", plugin.rsplit('/').next().unwrap_or(plugin)),
                    row + 14.,
                    QUIET,
                    false,
                );
                row += lane_h;
            }
        }
        if footer > 0. {
            label(&details, bottom - 4., QUIET, false);
        }
        ui.canvas.restore();
    }
}
