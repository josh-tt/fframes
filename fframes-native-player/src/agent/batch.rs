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
 "region_id":s,"track_id":s,"asset_id":s,"start_seconds":n,"start_quarters":n,"duration_seconds":n,"offset":n,"gain_db":n,"rate":n,"pan":n,"reverse":b,"muted":b,"fade_in":n,"fade_out":n,"fade_curve":{"type":"string","enum":["linear","equal_power","s_curve","exponential"]},"effects":{"type":"array","items":{"type":"object","description":"One native effect per object, e.g. highpass or lowpass with hz,q; peak with hz,q,db; low_shelf/high_shelf with hz,db; width with width; normalize_lufs with lufs; compress with threshold_db,ratio,attack,release,knee_db,makeup_db."}}}});
    json!({"name":"batch_edit_regions","description":"Place or edit different regions atomically. For a new hit give track_id, asset_id and start_seconds or zero-based start_quarters. For an update give region_id. Timing other than start_quarters is in seconds. Omitted fields stay unchanged. effects replaces the ordered chain, e.g. [{\"highpass\":{\"hz\":80,\"q\":0.707}}]. Correct rejected entries and retry the complete batch with the same batch_id.","inputSchema":{"type":"object","properties":{"batch_id":s,"edits":{"type":"array","minItems":1,"maxItems":4096,"items":item}},"required":["batch_id","edits"],"additionalProperties":false}})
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
                let e: Edit = serde_json::from_value(raw.clone()).map_err(|e| e.to_string())?;
                let start = match (e.start_seconds, e.start_quarters) {
                    (Some(_), Some(_)) => return Err("Supply only one start".into()),
                    (None, Some(n)) => Some(n * next.music.ok_or("Set tempo first")?.quarter()),
                    (s, None) => s,
                };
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
                        r.duration = v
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
        next.validate()?;
        self.song = next;
        self.duration = duration;
        self.affected.extend(ids.iter().cloned());
        self.structural_edit |= added > 0;
        self.media_edit |= added > 0;
        Ok(json!({"region_ids":ids,"added":added,"updated":edits.len()-added}))
    }
}
