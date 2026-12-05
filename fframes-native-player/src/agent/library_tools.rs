//! Chat schemas for the library's native search, inspection and assignment operations.
use super::Draft;
use crate::projects::{inspection::detail::CHANNELS, library::Source};
use serde_json::{Value, json};

pub(super) fn schemas(read_only: bool) -> Vec<Value> {
    let tool = |name: &str, description: &str, properties: Value, required: Value| json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}});
    let s = json!({"type":"string"});
    let n = json!({"type":"number"});
    let b = json!({"type":"boolean"});
    let ix = json!({"type":"integer","minimum":0});
    let src = json!({"type":"object","properties":{"library":s,"path":s},"required":["library","path"],"additionalProperties":false});
    let set = json!({"type":"object","properties":{"detector":{"enum":["onset","amplitude","novelty","transient","gate"]},"sensitivity":{"type":"integer","minimum":-2,"maximum":2}},"additionalProperties":false});
    let rule = json!({"type":"object","properties":{"field":s,"direction":{"enum":["match","contrast","higher","lower","range"]},"weight":n,"required":b,"min":n,"max":n,"threshold":n},"required":["field","direction"],"additionalProperties":false});
    let mut v = vec![
        tool(
            "find_library_matches",
            "Rank library candidates using native measurements. Supply a source (library ID/path) or a project region ID. Scope defaults to song pool for a source or its track pool for a region. Library mentions constrain the search. Poll the returned job ID in this turn.",
            json!({"source":s,"region":s,"slice":ix,"source_hit":b,"hits":b,"track":s,"song_pool":b,"preset":{"enum":["similar","contrast","layer"]},"criteria":{"type":"array","items":rule},"k":{"type":"integer","minimum":1,"maximum":200},"radius":n,"slice_set":set,"use_metadata":b,"use_analysis":b,"use_names":b,"tag":s,"name":s}),
            json!([]),
        ),
        tool(
            "get_library_matches",
            "Read a ranked search started in this turn. Each result carries its exact source, interval, and citation.",
            json!({"id":s}),
            json!(["id"]),
        ),
        tool(
            "cancel_library_matches",
            "Cancel a ranked search started in this turn.",
            json!({"id":s}),
            json!(["id"]),
        ),
        tool(
            "inspect_library_sample_detail",
            "Request one range or curve page from an authorized library source without opening its editor. Repeat the same arguments until ready.",
            json!({"source":src,"track_id":s,"request":{"type":"object","properties":{"channel":{"type":"string","enum":CHANNELS,"description":"Time series over the requested source interval. Pitch is in Hz and may be null for low-confidence frames. Confidence and envelope are available for the same interval."},"page":ix,"component":ix,"start":n,"end":n,"waveform_only":b,"set":set},"additionalProperties":false}}),
            json!(["source"]),
        ),
    ];
    if !read_only {
        v.extend([
        tool("set_library_pool","For explicit pool assignment requests only. Replace the song pool or a specific track pool with folders (empty clears). Supply inherit_song=true instead of folders to restore track inheritance.",json!({"track_id":s,"folders":{"type":"array","items":src},"inherit_song":b}),json!([])),
        tool("set_pool_folder_included","Explicitly include or exclude a folder subtree on the song pool or a track. An effective change on an inherited track first copies the song rules.",json!({"track_id":s,"folder":src,"included":b}),json!(["folder","included"])),
        tool("set_track_roll_source","Choose the source for future Roll on a track. Does not roll its regions.",json!({"track_id":s,"source":{"enum":["assigned-pool","original-library-folder"]}}),json!(["track_id","source"])),
        tool("roll_regions","Replace the samples on one track. Supply entire_track=true or specific region IDs. Repeated hits using one asset share its replacement.",json!({"track_id":s,"entire_track":b,"regions":{"type":"array","minItems":1,"items":s}}),json!(["track_id"]))
    ])
    }
    v
}
impl Draft {
    pub(super) fn library_read(&mut self, name: &str, a: &Value) -> Result<Option<Value>, String> {
        if !matches!(
            name,
            "find_library_matches"
                | "get_library_matches"
                | "cancel_library_matches"
                | "inspect_library_sample_detail"
        ) {
            return Ok(None);
        }
        let m = self.media.as_mut().ok_or("Open a project")?;
        Ok(Some(match name {
            "find_library_matches" => m.start_matches(
                &self.song,
                serde_json::from_value(a.clone()).map_err(|e| e.to_string())?,
            )?,
            "inspect_library_sample_detail" => m.inspect(
                serde_json::from_value(a["source"].clone()).map_err(|e| e.to_string())?,
                a["track_id"].as_str(),
                serde_json::from_value(a.get("request").cloned().unwrap_or(json!({})))
                    .map_err(|e| e.to_string())?,
            )?,
            _ => m.match_result(
                a["id"].as_str().ok_or("Missing search ID")?,
                name == "cancel_library_matches",
            )?,
        }))
    }
    pub(super) fn library_write(&mut self, name: &str, a: &Value) -> Result<Option<Value>, String> {
        if !matches!(
            name,
            "set_library_pool"
                | "set_pool_folder_included"
                | "set_track_roll_source"
                | "roll_regions"
        ) {
            return Ok(None);
        }
        let m = self.media.as_mut().ok_or("Open a project")?;
        let t = a
            .get("track_id")
            .map(|v| v.as_str().ok_or("Expected track_id"))
            .transpose()?;
        let changed = match name {
            "set_library_pool" => {
                let f = match (
                    a.get("folders"),
                    a["inherit_song"].as_bool().unwrap_or(false),
                ) {
                    (None, true) => None,
                    (Some(f), false) => Some(
                        serde_json::from_value::<Vec<Source>>(f.clone())
                            .map_err(|e| e.to_string())?,
                    ),
                    _ => return Err("Choose folders or inheritance".into()),
                };
                m.replace_pool(&self.song, t, f)?
            }
            "set_pool_folder_included" => m.include_folder(
                &self.song,
                t,
                serde_json::from_value(a["folder"].clone()).map_err(|e| e.to_string())?,
                a["included"].as_bool().ok_or("Expected included boolean")?,
            )?,
            "set_track_roll_source" => m.set_roll_source(
                &self.song,
                t.ok_or("Missing track ID")?,
                serde_json::from_value(a["source"].clone()).map_err(|e| e.to_string())?,
            )?,
            _ => {
                let ids = serde_json::from_value::<Vec<String>>(
                    a.get("regions").cloned().unwrap_or(json!([])),
                )
                .map_err(|e| e.to_string())?;
                let result = m.roll(
                    &mut self.song,
                    t.ok_or("Missing track ID")?,
                    a["entire_track"].as_bool().unwrap_or(false),
                    &ids,
                )?;
                self.affected.extend(
                    result["changes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|r| r["region_id"].as_str().map(str::to_owned)),
                );
                self.media_edit = true;
                self.structural_edit = true;
                return Ok(Some(result));
            }
        };
        self.media_edit |= changed;
        self.structural_edit |= changed;
        Ok(Some(json!({"changed":changed,"track_id":t})))
    }
}
