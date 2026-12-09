//! Edits to the private turn draft. Only the window thread publishes it.
use super::Draft;
use crate::{
    edit_history::ArrangementEdit,
    region_inspector::{self, Property},
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(super) fn schemas() -> Vec<Value> {
    let tool = |name: &str, description: &str, properties: Value, required: Value| json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}});
    let id = json!({"type":"string","minLength":1});
    let ids = json!({"type":"array","items":id,"uniqueItems":true});
    let flag = json!({"type":"boolean"});
    vec![
        tool(
            "set_track_mix",
            "Set track fader in dB and/or stereo pan (-1 left, 0 center, +1 right). Does not edit regions.",
            json!({"track_id":id,"gain_db":{"type":"number","minimum":-96,"maximum":24},"pan":{"type":"number","minimum":-1,"maximum":1}}),
            json!(["track_id"]),
        ),
        tool(
            "set_master_level",
            "Set project master level in dB before the limiter.",
            json!({"db":{"type":"number","minimum":-96,"maximum":24}}),
            json!(["db"]),
        ),
        tool(
            "select_tracks",
            "Select Arrange track headers by ID, first active. Preserve the region selection.",
            json!({"track_ids":{"type":"array","items":id,"minItems":1,"uniqueItems":true}}),
            json!(["track_ids"]),
        ),
        tool(
            "delete_tracks",
            "Delete unlocked tracks by ID, retaining Project Media. Check get_song first. For nonempty tracks ask the user to confirm removal of all their regions before supplying confirm_regions with the exact total, including outside the cycle.",
            json!({"track_ids":{"type":"array","items":id,"minItems":1,"uniqueItems":true},"confirm_regions":{"type":"integer","minimum":1}}),
            json!(["track_ids"]),
        ),
        tool(
            "move_tracks",
            "Move the specified unlocked tracks up or down one row together, preserving order and gaps. Read selected_track_ids with get_session_state.",
            json!({"track_ids":{"type":"array","items":id,"minItems":1,"uniqueItems":true},"direction":{"enum":["up","down"]}}),
            json!(["track_ids", "direction"]),
        ),
        tool(
            "set_track_state",
            "Set mute, solo or lock together on one track_id or a list of track_ids. Omitted flags are unchanged.",
            json!({"track_id":id,"track_ids":{"type":"array","items":id,"uniqueItems":true,"minItems":1},"muted":flag,"solo":flag,"locked":flag}),
            json!([]),
        ),
        tool(
            "set_timeline",
            "Change future placement defaults, loop matching, song end or a section anchor. Use on/off for auto_match and beats/time otherwise.",
            json!({"setting":{"enum":["default_anchor","end_anchor","auto_match","section_anchor"]},"value":{"enum":["beats","time","on","off"]},"section_id":id}),
            json!(["setting", "value"]),
        ),
        tool(
            "set_musical_grid",
            "Set tempo, meter, or both. Supply bpm or both meter fields. Beats anchors move with tempo. Time anchors stay fixed. Use extend only when extending the song is intended.",
            json!({"extend":{"type":"boolean"},"bpm":{"type":"number","minimum":1,"maximum":999},"numerator":{"type":"integer","minimum":1,"maximum":64},"denominator":{"enum":[1,2,4,8,16,32]}}),
            json!([]),
        ),
        tool(
            "rename_arrangement_section",
            "Rename a musical arrangement section by ID.",
            json!({"section_id":id,"name":id}),
            json!(["section_id", "name"]),
        ),
        tool(
            "move_section_boundary",
            "Move the start of a musical section and the end of its preceding section, in seconds.",
            json!({"section_id":id,"seconds":{"type":"number","minimum":0}}),
            json!(["section_id", "seconds"]),
        ),
        tool(
            "delete_selected_regions",
            "Remove whole region placements from Arrange. Defaults to the selected regions or accepts explicit IDs. Leaves Project Media unchanged. A locked track rejects the whole deletion.",
            json!({"regions":ids}),
            json!([]),
        ),
        tool(
            "duplicate_selected_regions",
            "Duplicate whole regions immediately after the end of the group on their original tracks. Defaults to the selection. Selects the copies and leaves the clipboard unchanged.",
            json!({"regions":ids}),
            json!([]),
        ),
        tool(
            "move_regions",
            "Move explicit regions together. Supply the ID of one of them as anchor, its destination in seconds, and an optional signed track offset. Set copy to true to duplicate and select the copies. Timing and row shifts clamp as in Arrange. Optional snap uses the division captured at Send.",
            json!({"regions":ids,"anchor":id,"seconds":{"type":"number"},"track_shift":{"type":"integer"},"snap":flag,"copy":flag}),
            json!(["regions", "anchor", "seconds"]),
        ),
        tool(
            "paste_at_playhead",
            "Paste the private turn clipboard on its original tracks at the position captured at Send.",
            json!({}),
            json!([]),
        ),
        tool(
            "select_track_regions",
            "Activate a track and select its regions. An enabled Cycle at Send restricts selection to overlapping regions.",
            json!({"track_id":id}),
            json!(["track_id"]),
        ),
        tool(
            "select_regions",
            "Replace Arrange selection with exact region IDs. An empty array clears the selection. Selection alone adds no undo.",
            json!({"regions":ids}),
            json!(["regions"]),
        ),
        tool(
            "apply_region_inspector_row",
            "Transpose (st) and Fine Tune (¢) preserve duration in Stretch. In Repitch they set Rate. Apply a native inspector action including effect parameters, addition, order and removal. Use the index and label returned by get_region_properties for these exact IDs. For source replacement use the Sample key row with a registered project sample name.",
            json!({"regions":ids,"index":{"type":"integer","minimum":0},"label":id,"value":{"type":"string"}}),
            json!(["regions", "index", "label"]),
        ),
    ]
}

impl Draft {
    pub(super) fn arrangement_edit(
        &mut self,
        name: &str,
        a: &Value,
        ids: &BTreeSet<String>,
    ) -> Result<Option<Value>, String> {
        let text = |k: &str| a[k].as_str().ok_or_else(|| format!("Expected {k}"));
        let number = |k: &str| {
            a[k].as_f64()
                .filter(|v| v.is_finite())
                .ok_or_else(|| format!("Expected finite {k}"))
        };
        let flag = |k: &str| {
            a.get(k)
                .map(|v| v.as_bool().ok_or_else(|| format!("Expected boolean {k}")))
                .transpose()
        };
        let result = match name {
            "delete_tracks" => {
                let group: BTreeSet<String> = serde_json::from_value(a["track_ids"].clone())
                    .map_err(|_| "Expected track_ids")?;
                let confirmed = a["confirm_regions"]
                    .as_u64()
                    .and_then(|v| usize::try_from(v).ok());
                let removed = ArrangementEdit::delete_tracks(&mut self.song, &group, |n| {
                    ArrangementEdit::confirm_track_regions(n, confirmed)
                })?
                .ok_or("Cancelled")?;
                self.selected.retain(|id| !removed.contains(id));
                self.affected.extend(removed.iter().cloned());
                self.structural_edit = true;
                self.selection_changed = true;
                if let Some(ids) = &mut self.selected_tracks {
                    ids.retain(|id| !group.contains(id));
                    if ids.is_empty() {
                        self.selected_tracks = None;
                    }
                }
                json!({"removed_track_ids":group,"removed_region_ids":removed})
            }
            "delete_selected_regions" => {
                let targets = if a.get("regions").is_some() {
                    ids.clone()
                } else {
                    self.selected.clone()
                };
                self.song.delete_selected_regions(&targets)?;
                self.selected.retain(|id| !targets.contains(id));
                self.affected.extend(targets.iter().cloned());
                self.structural_edit = true;
                self.selection_changed = true;
                json!({"removed_region_ids":targets,"selected_region_ids":self.selected})
            }
            "duplicate_selected_regions" => {
                let selection = if a.get("regions").is_some() {
                    ids
                } else {
                    &self.selected
                };
                let (copies, end) =
                    crate::time_range::TimeRangeCopy::duplicate_after(&mut self.song, selection)?;
                self.duration = self.duration.max(end);
                self.selected = copies.iter().cloned().collect();
                self.affected.extend(copies.iter().cloned());
                self.structural_edit = true;
                self.selection_changed = true;
                json!({"selected_region_ids":copies})
            }
            "set_track_mix" => {
                let id = text("track_id")?;
                let t = self
                    .song
                    .tracks
                    .iter_mut()
                    .find(|t| t.id == id)
                    .ok_or("Unknown track")?;
                let opt = |k| a.get(k).map(|_| number(k).map(|n| n as f32)).transpose();
                let changed = t.state.set_mix(opt("gain_db")?, opt("pan")?)?;
                self.mixer_changed |= changed;
                json!({"track_id":id,"state":t.state,"changed":changed})
            }
            "set_master_level" => {
                let db = number("db")? as f32;
                if !(-96.0..=24.0).contains(&db) {
                    return Err("Gain must be -96 to +24 dB".into());
                }
                let changed = self.song.master_gain_db.unwrap_or(0.) != db;
                if changed {
                    self.song.master_gain_db = Some(db);
                    self.mixer_changed = true;
                }
                json!({"master_gain_db":db,"changed":changed})
            }
            "select_tracks" | "move_tracks" => {
                let tracks: Vec<String> = serde_json::from_value(a["track_ids"].clone())
                    .map_err(|_| "Expected track_ids")?;
                let group: BTreeSet<_> = tracks.iter().cloned().collect();
                if name == "select_tracks" {
                    ArrangementEdit::validate_tracks(&self.song, &group)?;
                    self.selected_tracks = Some(tracks.clone());
                    json!({"selected_track_ids":tracks,"active_track_id":tracks[0]})
                } else {
                    let direction = serde_json::from_value(a["direction"].clone())
                        .map_err(|_| "Expected up or down")?;
                    ArrangementEdit::shift_tracks(&mut self.song, &group, direction)?;
                    self.structural_edit = true;
                    json!({"track_ids":tracks,"direction":direction,"changed":true})
                }
            }
            "set_track_state" => {
                let targets: BTreeSet<String> = match (a.get("track_id"), a.get("track_ids")) {
                    (Some(_), None) => [text("track_id")?.to_owned()].into(),
                    (None, Some(v)) => serde_json::from_value(v.clone())
                        .map_err(|_| "Expected a list of track IDs")?,
                    _ => return Err("Specify track_id or track_ids".into()),
                };
                let patch = crate::session::TrackPatch {
                    muted: flag("muted")?,
                    solo: flag("solo")?,
                    locked: flag("locked")?,
                };
                let changed =
                    ArrangementEdit::patch_tracks(&mut self.song, &targets, patch)?.is_some();
                self.metadata_changed |= changed;
                let tracks = self
                    .song
                    .tracks
                    .iter()
                    .filter(|t| targets.contains(&t.id))
                    .map(|t| json!({"track_id":t.id,"state":t.state}))
                    .collect::<Vec<_>>();
                if a.get("track_id").is_some() {
                    json!({"track_id":a["track_id"],"state":tracks[0]["state"],"changed":changed})
                } else {
                    json!({"tracks":tracks,"changed":changed})
                }
            }
            "set_timeline" => {
                self.song.set_timeline(
                    text("setting")?,
                    text("value")?,
                    a["section_id"].as_str(),
                )?;
                self.structural_edit = true;
                json!(self.song.timing)
            }
            "set_musical_grid" => {
                let mut g = self.song.music.unwrap_or_default();
                if let Some(b) = a.get("bpm") {
                    g.bpm = b.as_f64().ok_or("Expected BPM")?
                }
                match (a.get("numerator"), a.get("denominator")) {
                    (Some(n), Some(d)) => {
                        g.numerator =
                            serde_json::from_value(n.clone()).map_err(|_| "Invalid numerator")?;
                        g.denominator =
                            serde_json::from_value(d.clone()).map_err(|_| "Invalid denominator")?;
                    }
                    (None, None) if a.get("bpm").is_some() => (),
                    _ => return Err("Specify tempo or both meter fields".into()),
                }
                g.validate()?;
                let (next, end) =
                    self.song
                        .retime(g, self.duration, a["extend"].as_bool().unwrap_or(false))?;
                self.metadata_changed |= self.song.music != Some(g);
                self.structural_edit |=
                    self.song.music.is_some_and(|old| old.bpm != g.bpm) || end != self.duration;

                if self.cycle_beats
                    && let Some(c) = &mut self.cycle
                    && let Some(old) = self.song.music
                {
                    let scale = old.bpm / g.bpm;
                    c.start *= scale;
                    c.end *= scale;
                }
                self.duration = end;
                self.song = next;
                json!(g)
            }
            "rename_arrangement_section" | "move_section_boundary" => {
                let id = text("section_id")?;
                let (kind, value) = if name == "rename_arrangement_section" {
                    ("section", text("name")?.to_owned())
                } else {
                    ("boundary", number("seconds")?.to_string())
                };
                let mut next = self.song.clone();
                let old = ArrangementEdit::apply_metadata(&mut next, kind, id, &value)?;
                next.validate()?;
                if next
                    .sections
                    .last()
                    .is_some_and(|s| s.start >= self.duration)
                {
                    return Err("Boundary outside song".into());
                }
                self.metadata_changed |= old != value;
                self.song = next;
                json!({"sections":self.song.sections})
            }
            "select_track_regions" => {
                let id = text("track_id")?;
                let t = self
                    .song
                    .tracks
                    .iter()
                    .find(|t| t.id == id)
                    .ok_or("Unknown track")?;
                let cycle = self.cycle.as_ref().filter(|_| self.cycle_enabled);
                self.selected = t
                    .regions
                    .iter()
                    .filter(|r| {
                        cycle.is_none_or(|c| r.start < c.end && r.start + r.duration > c.start)
                    })
                    .map(|r| r.id.clone())
                    .collect();
                self.selected_tracks = Some(vec![id.into()]);
                self.selection_changed = true;
                json!({"track_id":id,"selected_region_ids":self.selected})
            }
            "select_regions" | "move_regions" | "apply_region_inspector_row" => {
                let regions: Vec<_> = self
                    .song
                    .tracks
                    .iter()
                    .flat_map(|t| &t.regions)
                    .filter(|r| ids.contains(&r.id))
                    .collect();
                if !a["regions"].is_array() || ids.len() != regions.len() {
                    return Err("Expected known region IDs".into());
                }
                if name == "select_regions" {
                    self.selected = ids.clone();
                    self.selection_changed = true;
                    json!({"selected_region_ids":ids})
                } else if name == "move_regions" {
                    let anchor = text("anchor")?;
                    let from = regions
                        .iter()
                        .find(|r| r.id == anchor)
                        .ok_or("Anchor must belong to group")?
                        .start;
                    let mut target = number("seconds")?;
                    if flag("snap")?.unwrap_or(false)
                        && from != target
                        && let Some(grid) = self.song.music
                    {
                        target = grid.snap(target, self.snap);
                    }
                    let shift: isize =
                        serde_json::from_value(a.get("track_shift").cloned().unwrap_or(json!(0)))
                            .map_err(|_| "Invalid track_shift")?;
                    let shift = self.song.track_shift(ids, shift);
                    if self.song.selection_locked(ids, shift) {
                        return Err("Move includes a locked track".into());
                    }
                    if flag("copy")?.unwrap_or(false) {
                        let copies = crate::time_range::TimeRangeCopy::duplicate(
                            &mut self.song,
                            ids,
                            target - from,
                            shift,
                            self.duration,
                        )?;
                        self.structural_edit = true;
                        self.affected.extend(copies.iter().cloned());
                        self.selected = copies.iter().cloned().collect();
                        self.selection_changed = true;
                        return Ok(Some(json!({"selected_region_ids":copies})));
                    }
                    let moves =
                        self.song
                            .move_selected_across(ids, target - from, self.duration, shift);
                    self.affected.extend(moves.iter().map(|p| p.id.clone()));
                    json!({"positions":moves})
                } else {
                    if ids.is_empty() || self.song.selection_locked(ids, 0) {
                        return Err("Select unlocked regions".into());
                    }
                    let sources: Vec<_> = self
                        .media
                        .as_ref()
                        .map(|m| m.asset_names().into_values().map(str::to_owned).collect())
                        .unwrap_or_default();
                    let rows =
                        region_inspector::rows_grid(&regions, &sources, false, self.song.music);
                    let i: usize = serde_json::from_value(a["index"].clone())
                        .map_err(|_| "Expected row index")?;
                    let label = text("label")?;
                    let row = rows
                        .get(i)
                        .filter(|r| r.label == label)
                        .ok_or("Inspector row changed; read properties again")?;
                    let p = row.property.ok_or("Inspector heading")?;
                    let value = a
                        .get("value")
                        .map(|v| v.as_str().ok_or("Expected text value"))
                        .transpose()?
                        .unwrap_or("");
                    if p == Property::ChooseSource {
                        return Err("Use the Sample key row to choose a project sample".into());
                    }
                    if p == Property::Source
                        && !self
                            .media
                            .as_ref()
                            .ok_or("Open a project")?
                            .source_available(value)?
                    {
                        return Err("Unknown or unavailable project sample".into());
                    }
                    let trim = if let Property::Trim(left) = p {
                        let delta = region_inspector::trim_delta(
                            &self.song,
                            ids,
                            left,
                            value
                                .parse()
                                .map_err(|_| "Enter a signed delta in seconds")?,
                            self.duration,
                            |name| self.media.as_ref()?.source_seconds(name),
                        )?;
                        Some((left, delta))
                    } else {
                        None
                    };
                    let mut next = self.song.clone();
                    for r in next
                        .tracks
                        .iter_mut()
                        .flat_map(|t| &mut t.regions)
                        .filter(|r| ids.contains(&r.id))
                    {
                        if let Some((left, delta)) = trim {
                            region_inspector::trim(r, left, delta)
                        } else {
                            p.apply_grid(r, value, &row.value, self.duration, next.music)?;
                        }
                    }
                    next.validate()?;
                    self.song = next;
                    self.affected.extend(ids.iter().cloned());
                    json!({"region_ids":ids})
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(result))
    }
}
