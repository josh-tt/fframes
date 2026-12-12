//! Heterogeneous Agent edits share a single private arrangement and publish only on success.
use super::Draft;
use crate::region_inspector::Property;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

pub(super) fn schema() -> Value {
    let n = json!({"type":"number"});
    let s = json!({"type":"string"});
    let b = json!({"type":"boolean"});
    let item = json!({"type":"object","additionalProperties":false,"properties":{
 "anchor":{"enum":["beats","time"]},"source_bpm":{"type":"number"},"playback":{"enum":["stretch","repitch"]},"follow_tempo":{"type":"boolean"},"fit_bars":{"type":"number"},"transpose":{"type":"integer"},"fine_tune":{"type":"number"},"region_id":s,"track_id":s,"asset_id":s,"start_seconds":n,"start_quarters":n,"duration_seconds":n,"offset":n,"gain_db":n,"rate":n,"pan":n,"reverse":b,"muted":b,"fade_in":n,"fade_out":n,"fade_curve":{"type":"string","enum":["linear","equal_power","s_curve","exponential"]},"effects":{"type":"array","items":{"type":"object","description":"One native effect per object, e.g. highpass or lowpass with hz,q; peak with hz,q,db; low_shelf/high_shelf with hz,db; width with width; normalize_lufs with lufs; compress with threshold_db,ratio,attack,release,knee_db,makeup_db."}}}});
    json!({"name":"batch_edit_regions","description":"Place or edit different regions atomically. For a new hit give track_id, asset_id and start_seconds or zero-based start_quarters. For an update give region_id without track_id or asset_id. Rate requires Repitch with Follow Tempo off on existing regions. Timing other than start_quarters is in seconds. Omitted fields stay unchanged. effects replaces the ordered chain, e.g. [{\"highpass\":{\"hz\":80,\"q\":0.707}}]. Correct rejected entries and retry the complete batch with the same batch_id.","inputSchema":{"type":"object","properties":{"batch_id":s,"edits":{"type":"array","minItems":1,"maxItems":4096,"items":item}},"required":["batch_id","edits"],"additionalProperties":false}})
}
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Edit {
    region_id: Option<String>,
    track_id: Option<String>,
    asset_id: Option<String>,
    start_seconds: Option<f64>,
    start_quarters: Option<f64>,
    duration_seconds: Option<f64>,
    offset: Option<f64>,
    gain_db: Option<f32>,
    rate: Option<f64>,
    pan: Option<f64>,
    reverse: Option<bool>,
    muted: Option<bool>,
    fade_in: Option<f64>,
    fade_out: Option<f64>,
    fade_curve: Option<String>,
    effects: Option<Vec<fframes::Effect>>,
}
pub(super) fn timing(
    r: &mut fframes::SampleRegion,
    grid: Option<fframes::MusicalGrid>,
    args: &Value,
    new: bool,
) -> Result<(), String> {
    let manual = args.get("rate").is_some() || args["follow_tempo"] == false;
    if new && manual && r.mix.timing.follow_tempo {
        r.duration = r.source_span();
        r.follow(false, grid)?;
        r.set_stretch(false);
        r.mix.rate = 1.;
    }
    if args.get("fit_bars").is_some()
        && (args["follow_tempo"] == false || args["playback"] == "repitch")
    {
        return Err("Fit to bars requires Stretch and Follow Tempo".into());
    }
    for (name, p) in [
        ("anchor", Property::Anchor),
        ("playback", Property::Playback),
        ("source_bpm", Property::Bpm),
        ("fit_bars", Property::Fit),
        ("follow_tempo", Property::Follow),
        ("transpose", Property::Transpose),
        ("fine_tune", Property::FineTune),
    ] {
        if let Some(v) = args.get(name) {
            let value = v
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| v.to_string());
            p.apply_grid(r, &value, "", f64::MAX, grid)?;
        }
    }
    Ok(())
}
impl Draft {
    pub(super) fn batch(&mut self, args: &Value) -> Result<Value, String> {
        let edits = args["edits"]
            .as_array()
            .filter(|v| (1..=4096).contains(&v.len()))
            .ok_or("Supply 1–4096 edits")?;
        let mut next = self.song.clone();
        let mut duration = self.duration;
        let index = next
            .tracks
            .iter()
            .enumerate()
            .flat_map(|(i, t)| {
                t.regions
                    .iter()
                    .enumerate()
                    .map(move |(j, r)| (r.id.clone(), (i, j)))
            })
            .collect::<HashMap<_, _>>();
        let mut ids = vec![];
        let mut added = 0;
        let mut errors = vec![];
        for (i, raw) in edits.iter().enumerate() {
            let result = (|| -> Result<String, String> {
                if raw
                    .as_object()
                    .is_none_or(|m| m.is_empty() || m.values().any(Value::is_null))
                {
                    return Err("Supply explicit fields".into());
                }
                let mut base = raw.clone();
                for key in [
                    "anchor",
                    "playback",
                    "source_bpm",
                    "follow_tempo",
                    "fit_bars",
                    "transpose",
                    "fine_tune",
                ] {
                    base.as_object_mut().unwrap().remove(key);
                }
                let e: Edit = serde_json::from_value(base).map_err(|e| e.to_string())?;
                let start = match (e.start_seconds, e.start_quarters) {
                    (Some(_), Some(_)) => return Err("Supply only one start".into()),
                    (None, Some(n)) => Some(n * next.music.ok_or("Set tempo first")?.quarter()),
                    (s, None) => s,
                };
                let grid = next.music;
                let old_end = duration;
                let r = if let Some(id) = &e.region_id {
                    if e.track_id.is_some() || e.asset_id.is_some() {
                        return Err("Use track_id and asset_id only for placement".into());
                    }
                    let &(lane, pos) = index.get(id).ok_or("Unknown region")?;
                    let t = &mut next.tracks[lane];
                    if t.state.locked {
                        return Err("Track is locked".into());
                    }
                    let r = &mut t.regions[pos];
                    if let Some(v) = start {
                        r.start = v
                    }
                    if let Some(v) = e.duration_seconds {
                        if r.mix.timing.pitch_cents.is_some() {
                            r.resize_stretched(v, grid)?
                        } else {
                            r.duration = v;
                            r.sync_slice()
                        }
                    }
                    if r.start < 0. || r.duration < 0.0001 || r.start + r.duration > duration + 1e-8
                    {
                        return Err("Invalid region bounds".into());
                    }
                    r
                } else {
                    let track = e.track_id.as_deref().ok_or("Missing track_id")?;
                    self.media.as_ref().ok_or("Open a project")?.place(
                        &mut next,
                        &mut duration,
                        track,
                        e.asset_id.as_deref().ok_or("Missing asset_id")?,
                        &[start.ok_or("Missing start")?],
                        e.duration_seconds,
                    )?;
                    added += 1;
                    next.tracks
                        .iter_mut()
                        .find(|t| t.id == track)
                        .unwrap()
                        .regions
                        .last_mut()
                        .unwrap()
                };
                timing(r, grid, raw, e.region_id.is_none())?;
                if e.region_id.is_none() {
                    duration = old_end.max(r.start + r.duration)
                } else if r.start + r.duration > duration + 1e-8 {
                    return Err("Region exceeds song length".into());
                }
                for (p, v) in [
                    (Property::Offset, e.offset),
                    (Property::Rate, e.rate),
                    (Property::Pan, e.pan),
                    (Property::FadeIn, e.fade_in),
                    (Property::FadeOut, e.fade_out),
                ] {
                    if let Some(v) = v {
                        p.apply(r, &v.to_string(), "", duration)?
                    }
                }
                if let Some(v) = e.gain_db {
                    if !v.is_finite() {
                        return Err("Expected finite gain".into());
                    }
                    r.mix.gain_db = v
                }
                if let Some(v) = e.reverse {
                    r.mix.reverse = v
                }
                if let Some(v) = e.muted {
                    r.mix.muted = v
                }
                if let Some(v) = e.fade_curve {
                    if v.is_empty() {
                        return Err("Empty curve".into());
                    }
                    Property::Curve.apply(r, &v, "", duration)?
                }
                if let Some(fx) = e.effects {
                    crate::region_inspector::replace_effects(r, fx, duration)?
                }
                if let Some(m) = &self.media {
                    let len = m.source_seconds(&r.sample).ok_or("Missing audio")?;
                    if r.mix.offset as f64 >= len {
                        return Err("Offset outside source".into());
                    }
                }
                Ok(r.id.clone())
            })();
            match result {
                Ok(id) => ids.push(id),
                Err(e) => errors.push(format!("edits[{i}]: {e}")),
            }
        }
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        next.sync_positions();
        next.validate()?;
        // A rolled-back batch resolves nothing. Only explicit writes to
        // existing regions count, never incidental changes to derived fields.
        for edit in edits {
            if self.rejected_properties.is_empty() {
                break;
            }
            let Some(region) = edit["region_id"].as_str() else {
                continue;
            };
            for field in edit.as_object().expect("validated edit").keys() {
                let property = match field.as_str() {
                    "region_id" | "effects" => continue,
                    "start_seconds" | "start_quarters" => "start",
                    "duration_seconds" => "duration",
                    key => key,
                };
                self.rejected_properties.remove(&(region.into(), property.into()));
            }
        }
        self.song = next;
        self.duration = duration;
        self.affected.extend(ids.iter().cloned());
        self.structural_edit |= added > 0;
        self.media_edit |= added > 0;
        Ok(json!({"region_ids":ids,"added":added,"updated":edits.len()-added}))
    }
}
