use super::*;
use crate::projects::processing::plugins::{live_identity, set_points};
use serde_json::{Value, json};

impl App<'_, '_> {
    pub(super) fn sample_automation(
        &mut self,
        action: &str,
        value: Option<&str>,
    ) -> Result<Value, String> {
        let host = self
            .config
            .studio
            .workspace
            .clone()
            .ok_or("No open project")?;
        let mut w = host.lock().unwrap();
        let v = &mut self.config.studio.sample_stage;
        let text = value.unwrap_or("");
        let number = || {
            text.parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or("Enter a finite number")
        };
        if !v.open && action != "stop" {
            return Err("Open Sample Editor first".into());
        }
        match action {
            "stop" => {
                v.live = None;
                #[cfg(feature = "audio")]
                if let Some(output) = self.audition_output {
                    output.audition(None);
                }
                self.config.studio.media_playing = None;
                self.config.studio.media_playing_region = None;
                w.auditioning = None;
            }
            "tempo" | "song-tempo" => {
                let tempo = if action == "tempo" {
                    let bpm = number()?;
                    if !(1.0..=999.0).contains(&bpm) {
                        return Err("Processing tempo must be between 1 and 999 BPM".into());
                    }
                    bpm
                } else {
                    self.config
                        .studio
                        .arrangement
                        .music
                        .ok_or("Song has no musical tempo")?
                        .bpm
                };
                w.select_editor()?;
                let q = &mut w
                    .browser
                    .as_mut()
                    .ok_or("Open Sample Editor first")?
                    .plugin_draft;
                if !q["plugin"].is_string() {
                    return Err("Choose a plug-in first".into());
                }
                q["tempo"] = json!(tempo);
            }
            "arrange-region" => {
                #[cfg(feature = "audio")]
                {
                    let id = v
                        .region
                        .as_deref()
                        .ok_or("Open a region from Arrange first")?;
                    let r = self
                        .config
                        .studio
                        .arrangement
                        .tracks
                        .iter()
                        .flat_map(|t| &t.regions)
                        .find(|r| r.id == id)
                        .ok_or("Region is no longer in Arrange")?;
                    let output = self.audition_output.ok_or("Audio output unavailable")?;
                    v.live = None;
                    output.audition_region(
                        r,
                        self.config.media.ok_or("Project media unavailable")?,
                    )?;
                    self.config.studio.media_playing_region = Some(r.id.clone());
                    self.config.studio.media_playing = Some(r.sample.clone());
                }
                #[cfg(not(feature = "audio"))]
                return Err("Audio output unavailable".into());
            }
            "live" => {
                if v.live.is_none() {
                    let live = w.start_live()?;
                    #[cfg(feature = "audio")]
                    if let Some(output) = self.audition_output {
                        output.audition(None);
                    }
                    v.live = Some(live);
                }
            }
            "grid" => {
                v.beats_grid = match text {
                    "beats" => true,
                    "seconds" => false,
                    _ => return Err("Choose seconds or beats".into()),
                };
                v.snap = 0.;
            }
            "snap" => {
                let n = number()?;
                if n != 0. && !(0.001..=64.).contains(&n) {
                    return Err("Snap spacing must be 0 or between 0.001 and 64".into());
                }
                v.snap = n;
            }
            "cycles" => {
                let n = text.parse::<u8>().map_err(|_| "Choose 1 to 16 cycles")?;
                if !(1..=16).contains(&n) {
                    return Err("Choose 1 to 16 cycles".into());
                }
                v.shape_cycles = Some(n);
            }
            "depth" => {
                let n = number()?;
                if !(0.0..=1.).contains(&n) {
                    return Err("Depth must be between 0 and 1".into());
                }
                v.shape_depth = Some(n);
            }
            "clear" => {
                v.selected = None;
                v.shape_range = None;
            }
            "range" => {
                let (a, b) = text.split_once(',').ok_or("Enter start,end in beats")?;
                let (a, b) = (
                    a.parse::<f64>().map_err(|_| "Invalid start")?,
                    b.parse::<f64>().map_err(|_| "Invalid end")?,
                );
                let plot = v.lane_plot.get().ok_or("Show the lane first")?;
                if !(0.0..b).contains(&a) || b > (plot.end - plot.start) * plot.tempo / 60. {
                    return Err("Range must be inside the sample".into());
                }
                v.shape_range = Some([a, b]);
            }
            _ => {
                let (stage, param) = v
                    .focus
                    .clone()
                    .or_else(|| {
                        Some((
                            v.lane_recipe["laneStage"].as_u64()? as usize,
                            v.lane_recipe["laneKey"].as_str()?.into(),
                        ))
                    })
                    .ok_or("Touch a parameter first")?;
                w.select_editor()?;
                let b = w.browser.as_mut().ok_or("No sample editor")?;
                let q = &mut b.plugin_draft;
                let slot = if stage == 0 {
                    &*q
                } else {
                    &q["effects"][stage - 1]
                };
                let mut points = slot["automation"].as_array().cloned().unwrap_or_default();
                let find = |beat: f64| {
                    points
                        .iter()
                        .position(|p| p["beat"].as_f64() == Some(beat) && p["parameter"] == param)
                };
                match action {
                    "select" => {
                        let t = number()?;
                        find(t).ok_or("No point at that beat")?;
                        v.selected = Some(t);
                    }
                    "segment" | "bend" | "value" => {
                        let i = v
                            .selected
                            .and_then(find)
                            .ok_or("Select a point or a segment in the lane")?;
                        match action {
                            "value" => {
                                let n = number()?;
                                if !(0.0..=1.).contains(&n) {
                                    return Err("Value must be between 0 and 1".into());
                                }
                                points[i]["value"] = json!(n)
                            }
                            "segment" => {
                                if !["linear", "step", "smooth"].contains(&text) {
                                    return Err("Choose step, linear or smooth".into());
                                }
                                points[i]["interpolation"] = json!(text);
                                points[i].as_object_mut().unwrap().remove("bend");
                            }
                            _ => {
                                let n = number()?;
                                if !(-1.0..=1.).contains(&n) {
                                    return Err("Bend must be between -1 and 1".into());
                                }
                                points[i]["bend"] = json!(n);
                                if points[i]["interpolation"] == "step" {
                                    points[i]["interpolation"] = json!("linear")
                                }
                            }
                        }
                        set_points(q, stage, &json!(points).to_string())?;
                    }
                    "shape" => {
                        let plot = v.lane_plot.get().ok_or("Expand to show the lane")?;
                        let end =
                            (((plot.end - plot.start) * plot.tempo / 60.) - 0.001).clamp(0., 2048.);
                        let [a, b] = v.shape_range.unwrap_or_else(|| {
                            let from = v.selected.unwrap_or(0.);
                            let to = v
                                .selected
                                .and_then(|_| {
                                    points
                                        .iter()
                                        .filter(|p| p["parameter"] == param)
                                        .filter_map(|p| p["beat"].as_f64())
                                        .filter(|t| *t > from)
                                        .min_by(f64::total_cmp)
                                })
                                .unwrap_or(end);
                            [from, to]
                        });
                        let b = b.min(end);
                        if b - a < 0.01 {
                            return Err("Select a longer range".into());
                        }
                        let sine: Vec<_> = (0..=16)
                            .map(|i| {
                                let f = i as f64 / 16.;
                                (f, 0.5 + 0.5 * (std::f64::consts::TAU * f).sin(), "linear")
                            })
                            .collect();
                        let keys: &[(f64, f64, &str)] = match text {
                            "sine" => &sine,
                            "triangle" => {
                                &[(0., 0., "linear"), (0.5, 1., "linear"), (1., 0., "linear")]
                            }
                            "square" => &[(0.,1.,"step"), (0.5,0.,"step"), (1.,1.,"step")],
                            "pulse" => &[(0.,1.,"step"), (0.25,0.,"step"), (1.,1.,"step")],
                            "saw" => &[(0.,0.,"linear"), (1.,1.,"linear")],
                            "saw-down" => &[(0.,1.,"linear"), (1.,0.,"linear")],
                            "staircase" => &[(0.,0.,"step"), (0.25,1./3.,"step"), (0.5,2./3.,"step"), (0.75,1.,"step"), (1.,1.,"step")],
                            "pump" => &[(0.,0.,"smooth"), (0.12,0.04,"smooth"), (0.55,0.88,"smooth"), (0.8,1.,"step"), (1.,1.,"step")],
                            "envelope" => &[
                                (0., 0., "linear"),
                                (0.12, 1., "smooth"),
                                (0.4, 0.6, "linear"),
                                (0.7, 0.6, "smooth"),
                                (1., 0., "linear"),
                            ],
                            _ => return Err("Choose sine, triangle, square, pulse, saw, saw-down, staircase, pump or envelope".into()),
                        };
                        points.retain(|p| {
                            p["parameter"] != param
                                || p["beat"].as_f64().is_none_or(|t| t < a || t > b)
                        });
                        let cycles = v.shape_cycles.unwrap_or(1);
                        for cycle in 0..cycles {
                            for &(f, val, mode) in keys {
                                let saw_reset = f == 1.
                                    && cycle + 1 < cycles
                                    && matches!(text, "saw" | "saw-down");
                                if f == 1. && cycle + 1 < cycles && !saw_reset {
                                    continue;
                                }
                                // Keep the ramp tip one audio sample before the next cycle resets.
                                let beat = if saw_reset {
                                    let period = (b - a) / f64::from(cycles);
                                    a + (cycle as f64 + 1.) * period
                                        - (plot.tempo / (60. * 48_000.)).min(period * 0.01)
                                } else if f == 1. && cycle + 1 == cycles {
                                    b
                                } else {
                                    a + (cycle as f64 + f) * (b - a) / f64::from(cycles)
                                };
                                points.push(json!({"parameter":param,"beat":beat,"value":0.5+(val-0.5)*v.shape_depth.unwrap_or(1.),"interpolation":mode}));
                            }
                        }
                        set_points(q, stage, &json!(points).to_string())?;
                        v.selected = Some(a);
                    }
                    _ => return Err("Unknown automation operation".into()),
                }
            }
        }
        self.needs_redraw = true;
        Ok(v.info())
    }
    pub(super) fn sync_live_sample(&mut self) {
        let v = &mut self.config.studio.sample_stage;
        let Some(l) = &mut v.live else { return };
        if let Some(e) = l.error() {
            v.live = None;
            self.region_save_error = Some(e);
            self.needs_redraw = true;
            return;
        }
        let Some(host) = &self.config.studio.workspace else {
            v.live = None;
            return;
        };
        let w = host.lock().unwrap();
        let Some(b) = w.sample_editor() else {
            v.live = None;
            return;
        };
        if !v.open || live_identity(&b.processing_input, &b.plugin_draft) != l.identity {
            v.live = None;
            return;
        }
        if let Some(d) = &v.lane_drag {
            if !d.range {
                let mut q = b.plugin_draft.clone();
                let slot = if d.stage == 0 {
                    &mut q
                } else {
                    &mut q["effects"][d.stage - 1]
                };
                slot["automation"] = json!(d.points);
                l.send(q);
            }
        } else if l.last != b.plugin_draft {
            l.send(b.plugin_draft.clone())
        }
    }
}
