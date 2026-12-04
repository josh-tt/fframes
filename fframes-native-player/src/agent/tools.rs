use crate::region_inspector::Property;
use fframes::{RegionPosition, SampleArrangement};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub struct Draft {
    clipboard: Option<crate::time_range::TimeRangeCopy>,
    pub selected: BTreeSet<String>,
    pub cycle: Option<std::ops::Range<f64>>,
    pub selection_changed: bool,
    pub base: SampleArrangement,
    pub song: SampleArrangement,
    pub affected: BTreeSet<String>,
    pub plan: bool,
    pub duration: f64,
    pub failed: bool,
    pub structural_edit: bool,
}
impl Draft {
    pub fn new(song: SampleArrangement, duration: f64, plan: bool) -> Self {
        Self {
            clipboard: None,
            selected: Default::default(),
            cycle: None,
            selection_changed: false,
            base: song.clone(),
            song,
            affected: Default::default(),
            duration,
            plan,
            failed: false,
            structural_edit: false,
        }
    }
    pub fn catalog(&self) -> Vec<Value> {
        Self::catalog_for_mode(self.plan)
    }
    /// The same schemas advertised by the Edit MCP endpoint, for Plan feasibility checks.
    pub(super) fn edit_catalog() -> Vec<Value> {
        Self::catalog_for_mode(false)
    }
    fn catalog_for_mode(read_only: bool) -> Vec<Value> {
        let string = json!({"type":"string"});
        let ids = json!({"type":"array","items":string,"minItems":1});
        let tool = |name: &str, description: &str, properties: Value, required: Value| json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}});
        let mut v = vec![
            tool(
                "get_song",
                "Read track IDs, section starts, tempo, and track mute/solo/lock",
                json!({}),
                json!([]),
            ),
            tool(
                "list_regions",
                "Read a page of draft regions, optionally filtered by track ID or exact region IDs",
                json!({"track":string,"regions":ids,"offset":{"type":"integer","minimum":0}}),
                json!([]),
            ),
        ];
        if !read_only {
            let bar = json!({"type":"integer","minimum":1});
            let sec = json!({"type":"number","minimum":0});
            v.push(tool("select_regions_in_cycle","Select every whole region overlapping the captured Cycle on all tracks, including when Cycle is disabled. Updates the Arrange selection on completion.",json!({}),json!([])));
            v.push(tool(
                "copy_cycle_range",
                "Capture the marked Cycle into the private turn clipboard, trimming at its bounds.",
                json!({}),
                json!([]),
            ));
            v.push(tool("copy_selected_regions","Copy whole regions into the private turn clipboard, preserving gaps. Defaults to the captured selection or the result of select_regions_in_cycle. Optionally supply explicit region IDs.",json!({"regions":ids}),json!([])));
            v.push(tool("add_audio_tracks","Append empty audio tracks in one undoable edit. Supply count=1 for a single track, optionally with a name.",json!({"count":{"type":"integer","minimum":1,"maximum":1024},"name":string}),json!(["count"])));
            v.push(tool("copy_time_range","Capture editable regions across all tracks into this turn’s private clipboard. Use first_bar and last_bar_inclusive (one-based), OR start_seconds and end_seconds (end exclusive). Does not edit the song or move transport.",json!({"first_bar":bar,"last_bar_inclusive":bar,"start_seconds":sec,"end_seconds":sec}),json!([])));
            v.push(tool("paste_time_range","Place the captured regions on their original tracks at destination_bar (one-based) OR destination_seconds. Preserves destination material, extends duration if needed, leaves playhead and Cycle alone.",json!({"destination_bar":bar,"destination_seconds":sec}),json!([])));
            v.push(tool(
                "adjust_region_gain",
                "Change each region's existing gain by a relative dB amount",
                json!({"regions":ids,"db":{"type":"number"}}),
                json!(["regions", "db"]),
            ));
            v.push(tool("set_region_property","Set an absolute property on existing regions by ID; preserves region count",json!({"regions":ids,"property":{"enum":["gain_db","pan","rate","start","duration","offset","fade_in","fade_out","muted","reverse"]},"value":{"type":["number","boolean"]}}),json!(["regions","property","value"])));
        }
        v
    }
    pub fn call(&mut self, name: &str, a: &Value) -> Result<Value, String> {
        if name == "get_song" {
            return Ok(
                json!({"selected_region_ids":self.selected,"cycle":self.cycle,"duration_seconds":self.duration,"music":self.song.music,"sections":self.song.sections,"tracks":self.song.tracks.iter().enumerate().map(|(i,t)|json!({"id":t.id,"label":format!("A{}",i+1),"name":t.name,"state":t.state,"region_count":t.regions.len()})).collect::<Vec<_>>()}),
            );
        }
        let ids: BTreeSet<String> =
            serde_json::from_value(a.get("regions").cloned().unwrap_or(json!([])))
                .map_err(|_| "Expected region IDs")?;
        if name == "list_regions" {
            let rows = self
                .song
                .tracks
                .iter()
                .filter(|t| a["track"].as_str().is_none_or(|id| id == t.id))
                .flat_map(|t| {
                    t.regions
                        .iter()
                        .filter(|r| ids.is_empty() || ids.contains(&r.id))
                        .map(move |r| json!({"track":t.id,"region":r}))
                })
                .skip(a["offset"].as_u64().unwrap_or(0) as usize)
                .take(100)
                .collect::<Vec<_>>();
            return Ok(json!(rows));
        }
        if self.plan {
            return Err("Plan is read-only".into());
        }
        let result = self.edit(name, a, &ids);
        if result.is_err() {
            self.failed = true;
        }
        result
    }
    fn edit(&mut self, name: &str, a: &Value, ids: &BTreeSet<String>) -> Result<Value, String> {
        match name {
            "add_audio_tracks" => {
                let count = a["count"]
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or("Expected track count")?;
                let added = crate::projects::append_audio_tracks(
                    &mut self.song,
                    count,
                    a.get("name")
                        .map(|v| v.as_str().ok_or("Expected track name").map(str::to_owned))
                        .transpose()?,
                )?;
                self.structural_edit = true;
                return Ok(json!({"created_track_ids":added}));
            }
            "select_regions_in_cycle" => {
                self.selected = crate::time_range::TimeRangeCopy::intersecting(
                    &self.song,
                    self.cycle.as_ref().ok_or("No marked Cycle")?,
                );
                self.selection_changed = true;
                return Ok(json!({"selected_region_ids":self.selected}));
            }
            "copy_cycle_range" | "copy_selected_regions" => {
                let c = if name == "copy_cycle_range" {
                    crate::time_range::TimeRangeCopy::capture(
                        &self.song,
                        self.cycle.clone().ok_or("No marked Cycle")?,
                        self.duration,
                    )?
                } else {
                    crate::time_range::TimeRangeCopy::selected(
                        &self.song,
                        if a.get("regions").is_some() {
                            ids
                        } else {
                            &self.selected
                        },
                    )?
                };
                let count = c.count();
                self.clipboard = Some(c);
                return Ok(json!({"copied_regions":count}));
            }
            _ => (),
        }
        if matches!(name, "copy_time_range" | "paste_time_range") {
            let pos = |bar: &str, sec: &str, inclusive_end: bool| -> Result<f64, String> {
                match (a.get(bar), a.get(sec)) {
                    (Some(v), None) => {
                        let n = v
                            .as_u64()
                            .and_then(|n| u32::try_from(n).ok())
                            .filter(|n| *n > 0)
                            .ok_or("Expected a positive bar number")?;
                        let grid = self.song.music.ok_or("Bars require a musical grid")?;
                        Ok(f64::from(if inclusive_end { n } else { n - 1 }) * grid.bar())
                    }
                    (None, Some(v)) => v.as_f64().ok_or_else(|| "Expected seconds".into()),
                    _ => Err(format!("Specify exactly one of {bar} or {sec}")),
                }
            };
            if name == "copy_time_range" {
                if a.get("first_bar").is_some() != a.get("last_bar_inclusive").is_some() {
                    return Err("Use matching range units".into());
                }
                let range = pos("first_bar", "start_seconds", false)?
                    ..pos("last_bar_inclusive", "end_seconds", true)?;
                let c =
                    crate::time_range::TimeRangeCopy::capture(&self.song, range, self.duration)?;
                let count = c.count();
                self.clipboard = Some(c);
                return Ok(json!({"copied_regions":count}));
            }
            let at = pos("destination_bar", "destination_seconds", false)?;
            let (ids, end) = self
                .clipboard
                .as_ref()
                .ok_or("Copy a time range in this turn first")?
                .paste(&mut self.song, at)?;
            let count = ids.len();
            self.affected.extend(ids);
            self.structural_edit = true;
            self.duration = self.duration.max(end);
            return Ok(
                json!({"pasted_regions":count,"destination_seconds":at,"duration_seconds":self.duration}),
            );
        }
        if ids.is_empty()
            || self.song.selection_locked(ids, 0)
            || self
                .song
                .tracks
                .iter()
                .flat_map(|t| &t.regions)
                .filter(|r| ids.contains(&r.id))
                .count()
                != ids.len()
        {
            return Err("Missing or locked target region".into());
        }
        let mut next = self.song.clone();
        if name == "adjust_region_gain"
            || name == "set_region_property" && a["property"] == "gain_db"
        {
            let db = a[if name == "adjust_region_gain" {
                "db"
            } else {
                "value"
            }]
            .as_f64()
            .ok_or("Expected dB")? as f32;
            if !db.is_finite() {
                return Err("Expected finite gain".into());
            }
            let changed = if name == "adjust_region_gain" {
                next.adjust_selected_gain(ids, db)
            } else {
                next.set_selected_gain(ids, db)
            };
            if changed.is_empty() {
                return Ok(json!({"changed":0}));
            }
        } else if name == "set_region_property" {
            for r in next
                .tracks
                .iter_mut()
                .flat_map(|t| &mut t.regions)
                .filter(|r| ids.contains(&r.id))
            {
                let p = match a["property"].as_str() {
                    Some("muted") => {
                        r.mix.muted = a["value"].as_bool().ok_or("Expected boolean")?;
                        continue;
                    }
                    Some("reverse") => {
                        r.mix.reverse = a["value"].as_bool().ok_or("Expected boolean")?;
                        continue;
                    }
                    Some("pan") => Property::Pan,
                    Some("rate") => Property::Rate,
                    Some("start") => Property::Start,
                    Some("duration") => Property::Duration,
                    Some("offset") => Property::Offset,
                    Some("fade_in") => Property::FadeIn,
                    Some("fade_out") => Property::FadeOut,
                    _ => return Err("Unknown property".into()),
                };
                p.apply(r, &a["value"].to_string(), "", self.duration)?;
            }
        } else {
            return Err("Unsupported tool".into());
        }
        self.song = next;
        self.affected.extend(ids.iter().cloned());
        Ok(json!({"region_ids":ids}))
    }
    pub fn changes(&self, live: &SampleArrangement) -> Result<Vec<RegionPosition>, String> {
        if self.failed {
            return Err("Discarded draft after a rejected edit".into());
        }
        if self.affected.is_empty() && !self.structural_edit && !self.selection_changed {
            return Ok(vec![]);
        }
        if serde_json::to_vec(live).unwrap() != serde_json::to_vec(&self.base).unwrap() {
            return Err("Arrangement changed during this turn. Draft discarded.".into());
        }
        Ok(self
            .song
            .tracks
            .iter()
            .flat_map(|t| &t.regions)
            .filter(|r| self.affected.contains(&r.id))
            .map(|r| RegionPosition {
                id: r.id.clone(),
                start: r.start,
            })
            .collect())
    }
}
