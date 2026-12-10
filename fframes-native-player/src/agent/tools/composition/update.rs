//! Resolve an existing draft's destinations before running the shared score expander.
use super::*;
use crate::time_range::TimeRangeCopy;

pub(super) enum Input {
    Library(usize),
    Asset(String),
}
pub(super) struct Slot {
    pub lane: usize,
    pub source: Input,
    pub rename: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Track {
    track_id: Option<String>,
    name: Option<String>,
    source_id: Option<usize>,
    asset_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Phrase {
    start: Option<f64>,
    end: Option<f64>,
    region_ids: Option<Vec<String>>,
    unit: Option<Unit>,
    #[serde(default)]
    copy_to: Vec<f64>,
    move_to: Option<f64>,
}

pub(super) fn schema(create: &Value, timing: &str) -> Value {
    let mut entry = create.clone();
    entry["name"] = json!("update_arrangement");
    entry["description"] = json!(format!(
        "Develop an existing song in one edit. Preserve existing tracks, grid, master and original audio unless explicitly moving it. Supply tracks and blocks, phrases, or both. Each zero-based slot in tracks takes asset_id from list_project_assets OR source_id from find_compatible_sounds OR source_ref from a selected sample citation. Give track_id for an existing lane or omit it to append a new lane with optional name. Use repeat=true for repeating project assets. Phrases reuse the original draft on the original tracks with effects intact: give region_ids (relative to earliest start) OR start and end (all tracks, end exclusive), and copy_to positions and/or one move_to position. Copies trim to range, moves require whole regions. duration_seconds can extend the song. {timing}"
    ));
    let schema = &mut entry["inputSchema"];
    schema["required"] = json!([]);
    let props = &mut schema["properties"];
    for field in ["numerator", "denominator", "bpm"] {
        props.as_object_mut().unwrap().remove(field);
    }
    let id = json!({"type":"string","minLength":1});
    let time = json!({"type":"number","minimum":0});
    props["tracks"] = json!({"type":"array","minItems":1,"maxItems":128,"items":{
        "type":"object","additionalProperties":false,"properties":{"track_id":id,"asset_id":id,"name":id,"source_ref":id,"source_id":{"type":"integer","minimum":0}},
        "oneOf":[{"required":["source_id"]},{"required":["asset_id"]},{"required":["source_ref"]}]
    }});
    props["phrases"] = json!({"type":"array","minItems":1,"maxItems":128,"items":{
        "type":"object","additionalProperties":false,"properties":{"start":time,"end":time,"unit":props["unit"],"region_ids":{"type":"array","items":id,"minItems":1,"maxItems":16384,"uniqueItems":true},"copy_to":{"type":"array","items":time,"minItems":1,"maxItems":1024},"move_to":time}
    }});
    entry
}

pub(super) fn prepare(
    a: &Value,
    original: &SampleArrangement,
    song: &mut SampleArrangement,
    duration: f64,
    affected: &mut BTreeSet<String>,
    stop: &AtomicBool,
) -> Result<(Score, Vec<Slot>), String> {
    let mut input = a.clone();
    let obj = input
        .as_object_mut()
        .ok_or("Expected an arrangement update")?;
    if ["bpm", "numerator", "denominator"]
        .iter()
        .any(|k| obj.contains_key(*k))
    {
        return Err(
            "Updates inherit the song grid. Use set_musical_grid to change it explicitly.".into(),
        );
    }
    for field in ["tracks", "phrases"] {
        if obj
            .get(field)
            .is_some_and(|items| items.as_array().is_none_or(Vec::is_empty))
        {
            return Err(format!("Omit {field} or supply a nonempty array"));
        }
    }
    let tracks: Vec<Track> = serde_json::from_value(obj.remove("tracks").unwrap_or(json!([])))
        .map_err(|e| e.to_string())?;
    let phrases: Vec<Phrase> = serde_json::from_value(obj.remove("phrases").unwrap_or(json!([])))
        .map_err(|e| e.to_string())?;
    if tracks.len() > 128 || phrases.len() > 128 || (tracks.is_empty() && phrases.is_empty()) {
        return Err("Supply up to 128 placement slots and/or 128 phrases".into());
    }
    // The shared window validator indexes locally resolved slots, not library handles.
    obj.insert(
        "tracks".into(),
        json!((0..tracks.len()).collect::<Vec<_>>()),
    );
    obj.entry("blocks").or_insert(json!([]));
    obj.entry("duration_seconds").or_insert(json!(duration));
    let score: Score = serde_json::from_value(input).map_err(|e| e.to_string())?;
    if score.duration_seconds < duration
        || score.duration_seconds > 3600.
        || score.duration_seconds <= 0.
    {
        return Err("An update may extend the song up to 3600 seconds, never shorten it".into());
    }
    if tracks.is_empty() != score.blocks.is_empty() || score.blocks.len() > 1024 {
        return Err("Supply tracks together with 1–1024 blocks".into());
    }
    if !phrases.is_empty() {
        for phrase in phrases {
            if stop.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            phrase.apply(original, song, duration, &score, affected)?;
        }
    }
    let mut slots = Vec::new();
    for t in tracks {
        let source = match (t.asset_id, t.source_id) {
            (Some(id), None) => Input::Asset(id),
            (None, Some(id)) => Input::Library(id),
            _ => return Err("Specify exactly one asset_id or source_id per slot".into()),
        };
        let rename = t.track_id.is_none() && t.name.is_none();
        let lane = if let Some(id) = t.track_id {
            if t.name.is_some() {
                return Err("Use rename_track to rename existing tracks".into());
            }
            let i = song
                .tracks
                .iter()
                .position(|x| x.id == id)
                .ok_or("Unknown track_id")?;
            if song.tracks[i].state.locked {
                return Err("Track is locked".into());
            }
            i
        } else {
            crate::projects::append_audio_tracks(song, 1, t.name)?;
            song.tracks.len() - 1
        };
        slots.push(Slot {
            lane,
            source,
            rename,
        });
    }
    Ok((score, slots))
}

impl Phrase {
    fn apply(
        self,
        original: &SampleArrangement,
        song: &mut SampleArrangement,
        duration: f64,
        score: &Score,
        affected: &mut BTreeSet<String>,
    ) -> Result<(), String> {
        let seconds = |v| {
            self.unit
                .unwrap_or(score.unit)
                .seconds(v, original.music.unwrap_or_default())
        };
        let (clip, ids) = match (self.region_ids, self.start, self.end) {
            (Some(ids), None, None) => {
                let n = ids.len();
                let ids: BTreeSet<_> = ids.into_iter().collect();
                if n > 16384 || ids.len() != n {
                    return Err("Expected at most 16384 distinct region IDs".into());
                }
                (TimeRangeCopy::selected(original, &ids)?, ids)
            }
            (None, Some(lo), Some(hi)) => {
                let range = seconds(lo)..seconds(hi);
                let clip = TimeRangeCopy::capture(original, range.clone(), duration)?;
                let ids = TimeRangeCopy::intersecting(original, &range);
                (clip, ids)
            }
            _ => return Err("Give region_ids or start and end for each phrase".into()),
        };
        let count = self.copy_to.len() + usize::from(self.move_to.is_some());
        if count == 0 || self.copy_to.len() > 1024 || affected.len() + count * clip.count() > 16384
        {
            return Err(
                "Expected copy_to or move_to, at most 1024 copies and 16384 affected regions"
                    .into(),
            );
        }
        let destination = |v| {
            let at = seconds(v);
            if at < 0.
                || !at.is_finite()
                || at + clip.range.end - clip.range.start > score.duration_seconds + 1e-8
            {
                return Err(
                    "Phrase destination outside song. Extend duration_seconds if needed"
                        .to_string(),
                );
            }
            Ok(at)
        };
        if let Some(pos) = self.move_to {
            let delta = destination(pos)? - clip.range.start;
            for lane in &mut song.tracks {
                for r in lane.regions.iter_mut().filter(|r| ids.contains(&r.id)) {
                    if lane.state.locked
                        || !affected.insert(r.id.clone())
                        || r.start < clip.range.start - 1e-8
                        || r.start + r.duration > clip.range.end + 1e-8
                    {
                        return Err("Move whole, unlocked regions only once per update".into());
                    }
                    r.start = (r.start + delta).max(0.);
                }
            }
        }
        for pos in self.copy_to {
            affected.extend(clip.paste(song, destination(pos)?)?.0);
        }
        Ok(())
    }
}
