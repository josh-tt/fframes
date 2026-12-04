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
