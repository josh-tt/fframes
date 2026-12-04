use crate::region_inspector::Property;
use fframes::{RegionPosition, SampleArrangement};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub struct Draft {
    pub base: SampleArrangement,
    pub song: SampleArrangement,
    pub affected: BTreeSet<String>,
    pub plan: bool,
    pub duration: f64,
    pub failed: bool,
    pub copied_regions: bool,
}
impl Draft {
    pub fn new(song: SampleArrangement, duration: f64, plan: bool) -> Self {
        Self {
            base: song.clone(),
            song,
            affected: Default::default(),
            duration,
            plan,
            failed: false,
            copied_regions: false,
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
            v.push(tool("copy_bars_as_regions", "Copy a range of complete bars across all tracks to a one-based destination bar. Places independent editable region copies on their original tracks, clips boundary overlaps, leaves existing material in place, and extends song duration to include the full range. One undo step for the turn. No bounce or new assets.", json!({"first_bar":bar,"last_bar_inclusive":bar,"destination_bar":bar}),json!(["first_bar","last_bar_inclusive","destination_bar"])));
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
                json!({"duration_seconds":self.duration,"music":self.song.music,"sections":self.song.sections,"tracks":self.song.tracks.iter().enumerate().map(|(i,t)|json!({"id":t.id,"label":format!("A{}",i+1),"name":t.name,"state":t.state,"region_count":t.regions.len()})).collect::<Vec<_>>()}),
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
        if name == "copy_bars_as_regions" {
            return self.copy_bars(a);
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
    fn copy_bars(&mut self, args: &Value) -> Result<Value, String> {
        let grid = self.song.music.ok_or("The project needs tempo and meter")?;
        grid.validate()?;
        let bar = |key: &str| {
            args[key]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or("Expected a positive bar number")
        };
        let first = bar("first_bar")?;
        let last = bar("last_bar_inclusive")?;
        let dest = bar("destination_bar")?;
        let start = f64::from(first - 1) * grid.bar();
        let end = f64::from(last) * grid.bar();
        let at = f64::from(dest - 1) * grid.bar();
        if last < first || end > self.duration + 1e-8 {
            return Err("Source bars must lie within the song".into());
        }
        let mut next = self.song.clone();
        let mut ids = Vec::new();
        for track in &mut next.tracks {
            let mut copies = Vec::new();
            for r in &track.regions {
                let left = start.max(r.start);
                let right = end.min(r.start + r.duration);
                if right - left <= 1e-8 {
                    continue;
                }
                if track.state.locked {
                    return Err(format!("Track {} is locked", track.name));
                }
                let mut copy = r.clone();
                copy.id = crate::projects::document::id();
                copy.start = at + (left - start);
                copy.duration = right - left;
                let skipped = if r.mix.reverse {
                    r.start + r.duration - right
                } else {
                    left - r.start
                };
                copy.mix.offset += skipped as f32 * r.mix.rate;
                ids.push(copy.id.clone());
                copies.push(copy);
            }
            track.regions.extend(copies);
        }
        if ids.is_empty() {
            return Err("No regions overlap the source bars".into());
        }
        self.song = next;
        self.duration = self.duration.max(at + (end - start));
        self.affected.extend(ids.iter().cloned());
        self.copied_regions = true;
        Ok(
            json!({"copied_regions":ids.len(),"destination_seconds":at,"duration_seconds":self.duration}),
        )
    }
    pub fn changes(&self, live: &SampleArrangement) -> Result<Vec<RegionPosition>, String> {
        if self.failed {
            return Err("Discarded draft after a rejected edit".into());
        }
        if self.affected.is_empty() {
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
