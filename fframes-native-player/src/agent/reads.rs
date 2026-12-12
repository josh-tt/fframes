//! Read-only observations. Window reads go through the bound native session so
//! expensive layout and lane data are collected only when a tool requests them.
use super::Draft;
use crate::session::SessionCommand;
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn observed(value: Value) -> Value {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    json!({"captured_at_unix_ms":now.as_millis() as u64,"value":value})
}

impl Draft {
    pub(super) fn read_tool(&self, name: &str, a: &Value) -> Result<Option<Value>, String> {
        let media = || {
            self.media
                .as_ref()
                .ok_or_else(|| "Open a project".to_owned())
        };
        let track = || {
            a["track_id"]
                .as_str()
                .ok_or_else(|| "Expected track_id".to_owned())
        };
        Ok(Some(match name {
            "get_library_analysis_capabilities" => {
                serde_json::from_str(include_str!("../../analysis_capabilities.json"))
                    .map_err(|e| e.to_string())?
            }
            "get_library_sample_metadata" | "get_library_sample_analysis" => {
                let source = serde_json::from_value(a["source"].clone())
                    .map_err(|_| "Expected library and relative path")?;
                let slice = a
                    .get("slice")
                    .map(|v| {
                        v.as_u64()
                            .and_then(|n| usize::try_from(n).ok())
                            .ok_or("Invalid slice")
                    })
                    .transpose()?;
                media()?.candidate_details(
                    &source,
                    a["track_id"].as_str(),
                    name.ends_with("analysis"),
                    slice,
                )?
            }
            "list_libraries" => media()?.library_status()?,
            "get_library_browser" => observed(media()?.browser_context()?),
            "get_track_roll_source" => media()?.roll_source(track()?, &self.song)?,
            "get_region_properties" => {
                let ids: BTreeSet<String> = match a.get("regions") {
                    Some(v) => {
                        serde_json::from_value(v.clone()).map_err(|_| "Expected region IDs")?
                    }
                    None => self.selected.clone(),
                };
                let regions: Vec<_> = self
                    .song
                    .tracks
                    .iter()
                    .flat_map(|t| &t.regions)
                    .filter(|r| ids.contains(&r.id))
                    .collect();
                if regions.len() != ids.len() {
                    return Err("Unknown region ID".into());
                }
                let sources: Vec<_> = self
                    .media
                    .as_ref()
                    .map(|m| m.asset_names().into_values().map(str::to_string).collect())
                    .unwrap_or_default();
                let rows=crate::region_inspector::rows_grid(&regions,&sources,false,self.song.music).into_iter().enumerate().map(|(i,r)|json!({"index":i,"label":r.label,"value":r.value,"actionable":r.property.is_some()})).collect::<Vec<_>>();
                json!({"region_ids":ids,"regions":regions,"rows":rows})
            }
            _ => {
                let command = match name {
                    "get_session_state" => SessionCommand::GetSessionState,
                    "get_visible_arrangement" => SessionCommand::GetVisibleArrangement,
                    "get_track_string_info" => SessionCommand::GetTrackStringInfo {
                        track: track()?.into(),
                    },
                    "list_lanes" => SessionCommand::ListLanes {
                        lane: a
                            .get("lane")
                            .map(|v| {
                                v.as_u64()
                                    .and_then(|n| usize::try_from(n).ok())
                                    .ok_or("Invalid lane")
                            })
                            .transpose()?,
                        at: a["at"].as_f64(),
                        start: a["start"].as_f64(),
                        end: a["end"].as_f64(),
                    },
                    "get_agent_activity" => {
                        let mut params = a.clone();
                        params
                            .as_object_mut()
                            .ok_or("Expected activity filters")?
                            .insert("command".into(), json!("get_agent_activity"));
                        serde_json::from_value(params).map_err(|e| e.to_string())?
                    }
                    "list_agent_turn_regions" => SessionCommand::ListAgentTurnRegions {
                        turn: a["turn_id"]
                            .as_str()
                            .or(self.last_changed_turn.as_deref())
                            .ok_or("No completed edit with region changes")?
                            .into(),
                    },
                    _ => return Ok(None),
                };
                let mut value = media()?.window_command(command)?;
                if name == "get_session_state" {
                    let mut summary = json!({});
                    for key in [
                        "energy_map_view",
                        "active_track_id",
                        "selected_track_ids",
                        "selected_region_ids",
                        "playing",
                        "playhead_seconds",
                        "playhead_musical",
                        "cycle",
                        "view",
                        "viewport",
                        "plugin_automation_lanes",
                        "sample_plugin_chain",
                        "sample_editor_view",
                        "focus_view",
                        "inspector",
                        "inspector_visible",
                        "track_headers_open",
                        "track_headers_visible",
                        "media_pane",
                        "layout",
                        "ruler",
                        "snap",
                        "effective_snap",
                        "snap_playhead",
                    ] {
                        summary[key] = value[key].take();
                    }
                    summary["displayed_string"] =
                        value["mix_visualizer"]["displayed_string"].take();
                    value = summary;
                }
                observed(value)
            }
        }))
    }
}
