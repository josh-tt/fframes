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
    let settings = json!({"type":"object","properties":{"enabled":b,"strength":{"type":"integer","minimum":0,"maximum":100},"description":s},"additionalProperties":false});
    let mut roll_settings = settings.clone();
    roll_settings["properties"]["required_tags"] = s.clone();
    roll_settings["properties"]["same_type"] = b.clone();
    roll_settings["properties"]["same_subtype"] = b.clone();
    let mut v = vec![
        tool(
            "get_roll_analysis",
            "Read the most recent explicit Roll reference analysis status for this project.",
            json!({}),
            json!([]),
        ),
        tool(
            "get_semantic_library",
            "Read model readiness and saved coverage. For an approved library named in the prompt, pass its exact display name or ID from get_library_pool. No @ mention is required.",
            json!({"library_id":s}),
            json!([]),
        ),
        tool(
            "detect_metadata_sources",
            "Find compatible metadata catalogs for a registered library. Does not read audio, attach metadata or change the library.",
            json!({"library_id":s}),
            json!(["library_id"]),
        ),
        tool(
            "find_library_matches",
            "Rank library candidates by acoustic measurements and optional local semantic embeddings. Text-only search uses semantic.enabled=true, strength=100 and a description with no reference. Layer accepts brightness and decay. Rhythm presets compare whole 4/4 loops by sixteenth accents or gaps. all_libraries explicitly searches all registered libraries. Supply a source (library ID/path) or a project region ID. Scope defaults to song pool for a source or its track pool for a region. Library mentions constrain the search. Each request queues a job. Poll returned IDs via get_library_matches in this turn. A running or queued search has no final results yet. Cancel only when abandoning the search.",
            json!({"semantic":settings,"property_filter":s,"source":s,"region":s,"slice":ix,"source_hit":b,"hits":b,"track":s,"song_pool":b,"preset":{"enum":["similar","contrast","layer","similar_rhythm","interlocking_rhythm"]},"all_libraries":b,"brightness":{"enum":["any","brighter","darker"]},"decay":{"enum":["any","shorter","longer"]},"criteria":{"type":"array","items":rule},"k":{"type":"integer","minimum":1,"maximum":200},"radius":n,"slice_set":set,"use_metadata":b,"use_analysis":b,"use_names":b,"tag":s,"name":s}),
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
        tool("analyze_roll_source","Only on explicit user request, analyze one project asset locally for Character or Semantic Roll. Saves only that reference and returns its status. Never starts a library scan.",json!({"asset_id":s,"filter":{"enum":["semantic","character"]}}),json!(["asset_id","filter"])),
        tool("control_library_indexing","Pause or resume one approved whole library or one analysis stage within it. Preserves parent holds and saved evidence.",json!({"library_id":s,"group":{"enum":["all","catalog","analysis","semantic","harmonic","tags"]},"operation":{"enum":["pause","resume"]}}),json!(["library_id","group","operation"])),
        tool("retry_library_analysis","On request retry only failed files for one approved whole library. Use semantic for CLAP. Does not rescan folders or enable analysis.",json!({"library_id":s,"group":{"enum":["audio","metadata","semantic","harmonic"]}}),json!(["library_id","group"])),
        tool("configure_derived_tags","Configure whole-file or hit labels for an approved entire library, using existing vectors and measurements. Experimental predictions need explicit consent.",json!({"library_id":s,"files":b,"hits":b,"experimental":b,"acoustic":b}),json!(["library_id","files","hits","experimental","acoustic"])),
        tool("configure_harmonic_library","On request enable or disable background harmonic analysis for one approved whole library. Requires installed JIT-MPE.",json!({"library_id":s,"enabled":b}),json!(["library_id","enabled"])),tool("configure_semantic_library","Opt an approved whole library into file or hit indexing.",json!({"library_id":s,"files":b,"hits":b}),json!(["library_id","files","hits"])),
        tool("set_semantic_roll","Set ranking, same_type or same_subtype, and required_tags (auto:kick acoustic:bright trained:industrial) for Roll.",json!({"track_id":s,"settings":roll_settings}),json!(["track_id","settings"])),
        tool("audition_library_match","Only on explicit request, play or stop a completed match by search id and zero-based result. Aligned matches tempo by shifting candidate pitch. Omit id for stop.",json!({"id":s,"mode":{"enum":["reference","candidate","together","aligned","stop"]},"result":ix}),json!(["mode"])),
        tool("set_library_rhythm_timing","On explicit request correct local loop timing for a registered library ID/path. Supply BPM and first beat in seconds, or clear=true. Leaves audio and embedded tags unchanged.",json!({"source":s,"bpm":n,"origin":n,"clear":b}),json!(["source"])),
        tool("request_library_action","On explicit request, open a native library dialog. Register opens a folder picker. Locate and remove require library_id. Metadata requires library_id and source (csv opens a picker, or use a detected catalog). The user reviews metadata before attaching or confirms removal. Return awaiting_user as pending, never as completed. list_libraries reports the outcome; scan_requested means indexing is still separate. These are machine-wide actions.",json!({"action":{"enum":["register","locate","remove","metadata"]},"library_id":s,"source":{"enum":["csv","apple-content","logic-loops"]}}),json!(["action"])),
        tool("refresh_library","Refresh one registered library by ID when requested. Starts a live background rescan on this machine. Check list_libraries for completion. Does not approve or repair a saved pool. Finish the refresh before making project edits in a later turn.",json!({"library_id":s}),json!(["library_id"])),
        tool("set_library_pool","To repair a pool, diagnose with get_library_pool and identify registered folders with list_library_folders. If the user has not specified the replacement and target, explain the proposed change and ask first. For explicit pool assignment requests only. Replace the song pool or a specific track pool with folders (empty clears). Supply inherit_song=true instead of folders to restore track inheritance.",json!({"track_id":s,"folders":{"type":"array","items":src},"inherit_song":b}),json!([])),
        tool("set_pool_folder_included","Explicitly include or exclude a folder subtree on the song pool or a track. An effective change on an inherited track first copies the song rules.",json!({"track_id":s,"folder":src,"included":b}),json!(["folder","included"])),
        tool("set_track_roll_state","Configure future Roll for one or more track_ids in one undo step. Choose one change action. only sets folder as the sole pool, folder sets included for a subtree, inherit uses the song pool. These select assigned-pool. source switches between assigned-pool and original-library-folder without changing assignments. filter sets a similarity filter and enabled. reset-filters clears all filters including advanced tags while preserving source, pools, strength and description. auto-tags sets choice to off, same-type, same-subtype or a named automatic tag ID. track-name matches each current track name against candidate filenames, folders and cached whole-file tags within the chosen source. Use get_track_roll_source and get_library_pool for readback. Use roll_tracks separately to replace samples.",json!({"track_ids":{"type":"array","items":s,"minItems":1,"uniqueItems":true},"change":{"type":"object","properties":{"action":{"enum":["only","folder","inherit","source","filter","auto-tags","reset-filters"]},"choice":s,"folder":src,"included":b,"source":{"enum":["assigned-pool","original-library-folder"]},"filter":{"enum":["character","filename","track-name","family","folder-name","tags","rhythm","semantic"]},"enabled":b},"additionalProperties":false,"required":["action"]}}),json!(["track_ids","change"])),
        tool("roll_tracks","Roll all regions on explicit tracks together using each track’s own settings. By default a blocked populated track cancels the edit. Only with user approval use skip_affected to roll eligible tracks and return skipped names and reasons.",json!({"skip_affected":b,"track_ids":{"type":"array","minItems":1,"uniqueItems":true,"items":s}}),json!(["track_ids"])),
        tool("roll_regions","Replace the samples on one track. Supply entire_track=true or specific region IDs. Repeated hits using one asset share its replacement.",json!({"track_id":s,"entire_track":b,"regions":{"type":"array","minItems":1,"items":s}}),json!(["track_id"]))
    ])
    }
    v
}
impl Draft {
    pub(super) fn library_read(&mut self, name: &str, a: &Value) -> Result<Option<Value>, String> {
        if name == "get_roll_analysis" {
            return Ok(Some(
                self.media
                    .as_ref()
                    .ok_or("Open a project")?
                    .roll_analysis_status()?,
            ));
        }
        if name == "get_semantic_library" {
            return Ok(Some(
                self.media
                    .as_ref()
                    .ok_or("Open a project")?
                    .semantic_library(a["library_id"].as_str(), None)?,
            ));
        }
        if name == "detect_metadata_sources" {
            return Ok(Some(
                self.media
                    .as_ref()
                    .ok_or("Open a project")?
                    .detect_metadata_sources(
                        a["library_id"].as_str().ok_or("Missing library ID")?,
                    )?,
            ));
        }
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
        if name == "analyze_roll_source" {
            return self
                .media
                .as_ref()
                .ok_or("Open a project")?
                .analyze_roll_source(
                    a["asset_id"].as_str().ok_or("Missing asset")?,
                    serde_json::from_value(a["filter"].clone()).map_err(|e| e.to_string())?,
                )
                .map(Some);
        }
        if name == "control_library_indexing" {
            return Ok(Some(
                self.media
                    .as_ref()
                    .ok_or("Open a project")?
                    .control_library_indexing(
                        a["library_id"].as_str().ok_or("Missing library")?,
                        serde_json::from_value(a["group"].clone()).map_err(|e| e.to_string())?,
                        serde_json::from_value(a["operation"].clone())
                            .map_err(|e| e.to_string())?,
                    )?,
            ));
        }
        if name == "retry_library_analysis" {
            let media = self.media.as_ref().ok_or("Open a project")?;
            return Ok(Some(media.retry_library_analysis(
                a["library_id"].as_str().ok_or("Missing library")?,
                a["group"].as_str().ok_or("Missing group")?,
            )?));
        }
        if name == "configure_derived_tags" {
            let flag = |k: &str| a[k].as_bool().ok_or("Missing tag option");
            let v = self
                .media
                .as_ref()
                .ok_or("Open a project")?
                .configure_tags(
                    a["library_id"].as_str().ok_or("Missing library")?,
                    flag("files")?,
                    flag("hits")?,
                    flag("experimental")?,
                    flag("acoustic")?,
                )?;
            return Ok(Some(v));
        }
        if name == "configure_harmonic_library" {
            return Ok(Some(
                self.media
                    .as_ref()
                    .ok_or("Open a project")?
                    .configure_harmony(
                        a["library_id"].as_str().ok_or("Missing library")?,
                        a["enabled"].as_bool().ok_or("Missing enabled")?,
                    )?,
            ));
        }
        if name == "configure_semantic_library" {
            return Ok(Some(
                self.media
                    .as_ref()
                    .ok_or("Open a project")?
                    .semantic_library(
                        Some(a["library_id"].as_str().ok_or("Missing library ID")?),
                        Some((
                            a["files"].as_bool().ok_or("Missing files")?,
                            a["hits"].as_bool().ok_or("Missing hits")?,
                        )),
                    )?,
            ));
        }
        if matches!(name, "audition_library_match" | "set_library_rhythm_timing") {
            use crate::session::SessionCommand::*;
            let cmd = if name == "audition_library_match" {
                AuditionLibraryMatch {
                    id: a["id"].as_str().unwrap_or_default().into(),
                    mode: a["mode"].as_str().ok_or("Missing mode")?.into(),
                    result: a["result"].as_u64().map(|i| i as usize),
                }
            } else {
                let clear = a["clear"] == true;
                if clear && (a.get("bpm").is_some() || a.get("origin").is_some()) {
                    return Err("Choose clear or timing".into());
                }
                let bpm = if clear {
                    None
                } else {
                    Some(a["bpm"].as_f64().ok_or("Specify BPM or clear")?)
                };
                SetLibraryRhythmTiming {
                    source: a["source"].as_str().ok_or("Specify source")?.into(),
                    bpm,
                    origin: a["origin"].as_f64(),
                }
            };
            return self
                .media
                .as_ref()
                .ok_or("Open a project")?
                .match_command(cmd)
                .map(Some);
        }
        if name == "request_library_action" {
            return Ok(Some(
                self.media
                    .as_ref()
                    .ok_or("Open a project")?
                    .request_library_action(
                        serde_json::from_value(a["action"].clone())
                            .map_err(|_| "Unknown library action")?,
                        a["library_id"].as_str().map(str::to_owned),
                        a["source"].as_str().map(str::to_owned),
                    )?,
            ));
        }
        if name == "refresh_library" {
            let m = self.media.as_ref().ok_or("Open a project")?;
            let id = a["library_id"].as_str().ok_or("Missing library ID")?;
            return m.refresh_library(id).map(Some);
        }
        if name == "set_track_roll_state" {
            let tracks = serde_json::from_value::<Vec<String>>(a["track_ids"].clone())
                .map_err(|e| e.to_string())?;
            let change = serde_json::from_value(a["change"].clone()).map_err(|e| e.to_string())?;
            let changed = self
                .media
                .as_mut()
                .ok_or("Open a project")?
                .set_track_roll_state(&self.song, &tracks, &change)?;
            self.media_edit |= changed;
            self.structural_edit |= changed;
            return Ok(Some(json!({"changed":changed,"track_ids":tracks})));
        }
        if !matches!(
            name,
            "set_library_pool"
                | "set_pool_folder_included"
                | "set_semantic_roll"
                | "roll_regions"
                | "roll_tracks"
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
            "set_semantic_roll" => m.set_semantic_roll(
                &self.song,
                t.ok_or("Missing track ID")?,
                serde_json::from_value(a["settings"].clone()).map_err(|e| e.to_string())?,
            )?,
            _ => {
                let ids = serde_json::from_value::<Vec<String>>(
                    a.get("regions").cloned().unwrap_or(json!([])),
                )
                .map_err(|e| e.to_string())?;
                let skip = name == "roll_tracks" && a["skip_affected"].as_bool().unwrap_or(false);
                let tracks = if name == "roll_tracks" {
                    crate::projects::populated_roll_tracks(
                        &self.song,
                        serde_json::from_value(a["track_ids"].clone())
                            .map_err(|e| e.to_string())?,
                        skip,
                    )?
                } else {
                    vec![t.ok_or("Missing track ID")?.to_owned()]
                };
                let result = m.roll(
                    &mut self.song,
                    &tracks,
                    name == "roll_tracks" || a["entire_track"].as_bool().unwrap_or(false),
                    &ids,
                    skip,
                )?;
                if result["changes"].as_array().is_some_and(Vec::is_empty) {
                    return Ok(Some(result));
                }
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
