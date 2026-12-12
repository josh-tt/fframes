use crate::region_inspector::Property;
use fframes::{RegionPosition, SampleArrangement};
use serde_json::{Value, json};
use std::collections::BTreeSet;

mod composition;

const SUMMARY_FIELDS: &str = "Cached whole-source summary [max frame dB, centroid Hz, onset count, BPM, first bar 16th energies 0-9, estimated key, JIT-MPE note range then up to four confident chord changes or none for no stable pitches, up to 3 CLAP auto-tag IDs (estimates), estimated rhythmic feel when clear]. Missing fields null or omitted at end. Details via get_project_asset_analysis or get_library_sample_analysis (all cached auto-tags and scores), analyze_harmony and analyze_rhythm_grid.";

use super::settings::AgentSettings;

pub struct Draft {
    pub(super) settings: AgentSettings,
    sounds: Vec<composition::Sound>,
    pub(super) record: super::activity::Record,
    pub(super) citation_turn: usize,
    pub citations: std::collections::BTreeMap<String, super::Citation>,
    pub(crate) media: Option<crate::projects::agent_media::MediaDraft>,
    pub(crate) media_edit: bool,
    pub(super) last_changed_turn: Option<String>,
    clipboard: Option<crate::time_range::TimeRangeCopy>,
    pub selected: BTreeSet<String>,
    pub cycle: Option<std::ops::Range<f64>>,
    pub selected_tracks: Option<Vec<String>>,
    pub(super) snap: fframes::SnapDivision,
    pub(super) playhead_seconds: Option<f64>,
    pub(super) cycle_enabled: bool,
    pub(super) cycle_beats: bool,
    pub(crate) metadata_changed: bool,
    pub(crate) mixer_changed: bool,
    pub selection_changed: bool,
    pub base: SampleArrangement,
    pub song: SampleArrangement,
    pub affected: BTreeSet<String>,
    pub plan: bool,
    pub region_search: Option<String>,
    pub audio_previews: Vec<String>,
    pub duration: f64,
    pub failed: bool,
    rejected_placements: Vec<(Value, &'static str, String)>,
    rejected_applies: std::collections::BTreeMap<(String, String), String>,
    rejected_pools: std::collections::BTreeMap<Option<String>, String>,
    pub(super) rejected_properties: std::collections::BTreeMap<(String, String), String>,
    rejected_batches: std::collections::BTreeMap<String, String>,
    rejected_sections: std::collections::BTreeMap<String, String>,
    pub structural_edit: bool,
}
impl Draft {
    /// Existing feature tests exercise the full tool set. Real turns always pass a snapshot.
    #[cfg(test)]
    pub fn new(song: SampleArrangement, duration: f64, plan: bool) -> Self {
        Self::with_settings(song, duration, plan, AgentSettings::preset(true))
    }
    pub(super) fn with_settings(
        song: SampleArrangement,
        duration: f64,
        plan: bool,
        settings: AgentSettings,
    ) -> Self {
        Self {
            settings,
            sounds: Vec::new(),
            record: Default::default(),
            citation_turn: 1,
            citations: Default::default(),
            media: None,
            media_edit: false,
            last_changed_turn: None,
            clipboard: None,
            selected: Default::default(),
            cycle: None,
            selected_tracks: None,
            snap: Default::default(),
            playhead_seconds: None,
            cycle_enabled: false,
            cycle_beats: false,
            metadata_changed: false,
            mixer_changed: false,
            selection_changed: false,
            base: song.clone(),
            song,
            affected: Default::default(),
            duration,
            plan,
            region_search: None,
            audio_previews: Vec::new(),
            failed: false,
            rejected_placements: Vec::new(),
            rejected_applies: Default::default(),
            rejected_pools: Default::default(),
            rejected_properties: Default::default(),
            rejected_batches: Default::default(),
            rejected_sections: Default::default(),
            structural_edit: false,
        }
    }
    pub fn catalog(&self) -> Vec<Value> {
        Self::catalog_for_mode(self.plan, self.settings)
    }
    /// The same schemas advertised by the Edit MCP endpoint, for Plan feasibility checks.
    #[cfg(test)]
    pub(super) fn edit_catalog() -> Vec<Value> {
        Self::catalog_for_mode(false, AgentSettings::preset(true))
    }
    pub(super) fn catalog_for_mode(read_only: bool, settings: AgentSettings) -> Vec<Value> {
        let string = json!({"type":"string"});
        let ids = json!({"type":"array","items":string,"minItems":1});
        let tool = |name: &str, description: &str, properties: Value, required: Value| json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}});
        let mut v = vec![
            tool(
                "analyze_mix",
                "Measure the current draft through the master limiter. Whole song by default. Choose a cycle, section ID or second range, optionally restrict to track IDs. Reports LUFS, true peak, clipping, silence, stereo correlation and band energy shares.",
                json!({"track_ids":ids,"cycle":{"type":"boolean"},"section_id":string,"start_seconds":{"type":"number"},"end_seconds":{"type":"number"}}),
                json!([]),
            ),
            tool(
                "analyze_energy_map",
                "Measure the current draft per bar (one-second intervals without musical timing). Returns RMS, five bands and shares, onsets, density and LUFS curves. Choose a combined track group or master and one optional range, cycle or section. Follow next_offset for more.",
                json!({"track_ids":ids,"cycle":{"type":"boolean"},"section_id":string,"start_seconds":{"type":"number"},"end_seconds":{"type":"number"},"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":128}}),
                json!([]),
            ),
            tool(
                "listen_to_mix",
                "Hear the current draft as stereo audio through the master. Returns up to the first 20 seconds of the requested second range, cycle, section or song. Optionally restrict to track IDs. Use start_seconds to hear later passages.",
                json!({"track_ids":ids,"cycle":{"type":"boolean"},"section_id":string,"start_seconds":{"type":"number"},"end_seconds":{"type":"number"}}),
                json!([]),
            ),
            tool(
                "analyze_rhythm_grid",
                "Measure accents, RMS, density and estimated feel (straight, swung, triplet or unknown). Use 12 for eighth triplets or 24 for sixteenth triplets (default 16). Choose a library source with the search track scope, project asset_id or edited region_id. Sources use explicit bpm, saved loop timing or metadata, falling back to song tempo. Optional beat-one origin_seconds. Regions follow the song. Request bands for band levels. Page via next_offset.",
                json!({"source":{"type":"object","properties":{"library":string,"path":string},"required":["library","path"],"additionalProperties":false},"track_id":string,"asset_id":string,"region_id":string,"bpm":{"type":"number"},"origin_seconds":{"type":"number"},"subdivision":{"type":"integer","enum":[4,8,12,16,24,32]},"offset":{"type":"integer","minimum":0},"bands":{"type":"boolean"}}),
                json!([]),
            ),
            tool(
                "get_song",
                "Read project identity, draft duration, track IDs, section starts, tempo and track flags",
                json!({}),
                json!([]),
            ),
            tool(
                "list_regions",
                &format!(
                    "Read up to 100 draft regions per page, optionally filtered by track ID or exact region IDs. First occurrence per sample may include analysis. {SUMMARY_FIELDS}"
                ),
                json!({"track":string,"regions":ids,"offset":{"type":"integer","minimum":0}}),
                json!([]),
            ),
        ];
        v.push(tool("search_regions_by_sample_name","Find placed timeline regions by case-insensitive sample filename substring. Returns counts by asset and displays a navigable grouped result in chat. Pass asset_id to read ten exact placements at offset. Set show_in_chat=false for internal lookups.",json!({"query":string,"asset_id":string,"offset":{"type":"integer","minimum":0},"show_in_chat":{"type":"boolean"}}),json!(["query"])));
        let source = json!({"type":"object","properties":{"library":string,"path":string},"required":["library","path"],"additionalProperties":false});
        v.push(tool("list_library_folders","Discover available registered packs and folders for setup. Use list_libraries to diagnose offline roots. Empty query lists roots. Use library name with trailing slash for immediate children, otherwise recursive text search. Returns results with approved recursive audio counts (eligible_samples), total and next_offset. Follow until null. Listing never grants access.",json!({"query":string,"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":500}}),json!([])));
        v.push(tool("get_library_pool","Diagnose the song or effective track pool: empty, inherited, local approval, and each folder online, offline, unavailable or unknown. Unknown IDs cannot be refreshed. Inspect before proposing a replacement.",json!({"track_id":string}),json!([])));
        let details = if settings.search_metadata {
            " Rows include available metadata, measurements, derived family, folder and estimated key."
        } else {
            ""
        };
        let rhythm = if settings.rhythm {
            " Eligible loops include estimated rhythmic feel, sixteenth accents by bar and strongest positions. First five include low/mid/high band_accents."
        } else {
            ""
        };
        let search = format!(
            "Search the song pool by default. For a library named in plain text, use library_id with its exact display name or pool ID. Put only sample terms in query. Harmonic indexes support chord:Am7 and contains-note:C4.{details}{rhythm} An explicit library mention scopes this request; otherwise optional track_id searches the effective track pool. For multiple embedded tags, combine tag:WORD filters in one query. All must match on the same file. Each result includes matched_tags with the actual authored values. Attached sources are searchable by text, bpm:146 and pack:Pack_Name; additional_metadata gives the source and values. Empty query lists eligible samples."
        );
        v.push(tool("search_library_samples",&search,json!({"library_id":string,"query":string,"track_id":string,"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":100}}),json!([])));
        let details = if settings.project_details {
            " Includes available metadata, file properties, whole-file measurements and derived key and family."
        } else {
            ""
        };
        let rhythm = if settings.rhythm {
            " Eligible loops include estimated rhythmic feel, sixteenth accents by bar and low/mid/high band_accents."
        } else {
            ""
        };
        v.push(tool(
            "list_project_assets",
            &format!(
                "List assets, usage and availability including staged imports.{details}{rhythm}"
            ),
            json!({}),
            json!([]),
        ));
        v.push(tool("get_project_asset_analysis","Read cached signal measurements by exact project asset ID. Applied renders use their own background analysis; library imports use their indexed source. Check audio_file_analysis_status. Returns whole-file families and pitch confidence/coverage when available; supply slice for one zero-based hit. Null pitch means no reliable estimate.",json!({"asset_id":string,"slice":{"type":"integer","minimum":0}}),json!(["asset_id"])));
        v.push(tool("get_project_asset_metadata","Read embedded file metadata and technical properties for the exact project asset's indexed library source. Separate from measured audio analysis.",json!({"asset_id":string}),json!(["asset_id"])));
        v.push(tool(
            "get_library_analysis_capabilities",
            "List supported analysis families, descriptors and scopes.",
            json!({}),
            json!([]),
        ));
        v.push(tool("analyze_harmony","Estimate timed chords or notes (MIDI pitch, cents and strength) in the current draft selection, region IDs, a project asset or an approved library source. Region times are on the timeline before effects. Set notes true for pitches. Estimates can be ambiguous.",json!({"source":source,"track_id":string,"asset_id":string,"regions":ids,"notes":{"type":"boolean"},"start_seconds":{"type":"number"},"end_seconds":{"type":"number"},"limit":{"type":"integer","minimum":1,"maximum":128},"offset":{"type":"integer","minimum":0}}),json!([])));
        v.push(tool("get_library_sample_analysis","Read cached measurements of an approved library candidate before import. Use the search result identity and the same track scope. Default is a whole-file summary.",json!({"source":source,"track_id":string,"slice":{"type":"integer","minimum":0}}),json!(["source"])));
        v.push(tool("get_library_sample_metadata","Read authored file metadata for an approved candidate before import. Use its search result identity and the same track scope.",json!({"source":source,"track_id":string}),json!(["source"])));
        v.push(tool("list_libraries","List registered library IDs, names, online status and scan progress. Discovery does not grant sample access.",json!({}),json!([])));
        v.push(tool("get_library_browser","Read timestamped library location, layout and assignment target. Browsing does not grant access.",json!({}),json!([])));
        v.push(tool(
            "get_track_roll_source",
            "Read the effective Roll source and enabled similarity filters of a track by ID.",
            json!({"track_id":string}),
            json!(["track_id"]),
        ));
        v.push(tool("get_region_properties","Read draft inspector rows, mixed values and native inspector actions for region IDs or the captured selection.",json!({"regions":ids}),json!([])));
        v.push(tool("get_session_state","Observe current window transport, selection and view with capture time. Use get_song for draft values.",json!({}),json!([])));
        v.push(tool(
            "get_visible_arrangement",
            "Read timestamped visible rows, time bounds and inspector in the live window.",
            json!({}),
            json!([]),
        ));
        v.push(tool(
            "get_track_string_info",
            "Observe the track string and displayed sample at the current playhead.",
            json!({"track_id":string}),
            json!(["track_id"]),
        ));
        v.push(tool("list_lanes","Read packed display lanes and clips. Filter by one-based lane, point at, or half-open start/end in seconds.",json!({"lane":{"type":"integer","minimum":1},"at":{"type":"number","minimum":0},"start":{"type":"number","minimum":0},"end":{"type":"number","minimum":0}}),json!([])));
        v.push(tool("get_agent_activity","Recall prior tool evidence, not intent. Latest matching turn by default. Use group or details for rows, offset for next 10.",json!({"turn_id":string,"tool":string,"category":{"enum":["search","inspection","import","placement","read","other"]},"sample":string,"group":{"type":"integer","minimum":0},"details":{"type":"boolean"},"offset":{"type":"integer","minimum":0}}),json!([])));
        v.push(tool("list_agent_turn_regions","Read exact changed region IDs and groups from a completed turn, including deleted IDs. Defaults to the most recent completed edit with changed regions.",json!({"turn_id":string}),json!([])));
        v.extend(super::library_tools::schemas(read_only));
        v.extend(super::job_tools::schemas(read_only));
        if !read_only {
            v.push(tool("set_library_width", "Resize the native media sidebar in logical pixels and remember it on this machine.",json!({"width":{"type":"number","minimum":176}}),json!(["width"])));
            for (name, description) in [
                (
                    "set_track_headers",
                    "Show or hide the left track headers in the live Arrange view.",
                ),
                (
                    "set_inspector",
                    "Show or hide the right Inspector in the live Arrange view.",
                ),
                (
                    "set_snap_playhead",
                    "Enable or disable snapping the playhead to the current grid when clicking or scrubbing in Arrange. Exact navigation remains available.",
                ),
            ] {
                v.push(tool(
                    name,
                    description,
                    json!({"enabled":{"type":"boolean"}}),
                    json!(["enabled"]),
                ));
            }
            v.extend(super::arrangement::schemas());
            v.push(tool("import_library_sample","Stage or reuse a project asset from a search result. Supply the same track_id used in the search, if any. Does not assign a pool or place a region.",json!({"source":source,"track_id":string}),json!(["source"])));
            v.push(super::batch::schema());
            v.push(tool("place_sample_regions","Place one project asset as editable audio hits on a track. Use the returned asset_id, never a filename. Retry an unknown ID with the same placement and the corrected ID. Supply an array of exact start_seconds OR zero-based quarter-note offsets from song start in start_quarters. Both units inherit the project anchor unless overridden. Whole recognized loops use the song’s Match loops preference. Optional duration_seconds trims each hit. Never changes the track pool.",json!({"anchor":{"enum":["beats","time"]},"source_bpm":{"type":"number"},"playback":{"enum":["stretch","repitch"]},"follow_tempo":{"type":"boolean"},"fit_bars":{"type":"number"},"transpose":{"type":"integer"},"fine_tune":{"type":"number"},"track_id":string,"asset_id":string,"start_seconds":{"type":"array","items":{"type":"number","minimum":0}},"start_quarters":{"type":"array","items":{"type":"number","minimum":0}},"duration_seconds":{"type":"number","exclusiveMinimum":0}}),json!(["track_id","asset_id"])));
            let bar = json!({"type":"integer","minimum":1});
            let sec = json!({"type":"number","minimum":0});
            v.push(tool("select_all_regions","Select every region on every track, including locked tracks, regardless of Cycle or viewport.",json!({}),json!([])));
            v.push(tool("select_regions_in_cycle","Select every whole region overlapping the captured Cycle on all tracks, including when Cycle is disabled. Updates the Arrange selection on completion.",json!({}),json!([])));
            v.push(tool(
                "copy_cycle_range",
                "Capture the marked Cycle into the private turn clipboard, trimming at its bounds.",
                json!({}),
                json!([]),
            ));
            v.push(tool("copy_selected_regions","Copy whole regions into the private turn clipboard, preserving gaps. Defaults to the captured selection or the result of select_regions_in_cycle. Optionally supply explicit region IDs.",json!({"regions":ids}),json!([])));
            v.push(tool("create_arrangement_section","Create a named musical section. Supply start_bar (one-based) OR start_seconds. Start must be within the current song duration. If a placement extends the song, you can retry a rejected section with the same name. Ends at the next section or song end. A first section after zero also creates an Opening section from zero. Does not create a video scene.",json!({"name":string,"start_bar":bar,"start_seconds":sec}),json!(["name"])));
            v.push(tool("move_track","Move an unlocked audio track by stable ID to its final one-based position in the song. Read ordered tracks and positions with get_song. All other tracks keep their relative order.",json!({"track_id":string,"position":{"type":"integer","minimum":1}}),json!(["track_id","position"])));
            v.push(tool("rename_track","Rename an existing arrangement track by stable track ID. Preserves its regions and library assignment.",json!({"track_id":string,"name":string}),json!(["track_id","name"])));
            let mut add_tracks =
                json!({"count":{"type":"integer","minimum":1,"maximum":1024},"name":string});
            let description = if settings.batching {
                add_tracks["names"] =
                    json!({"type":"array","items":string,"minItems":1,"maxItems":1024});
                "Append tracks in one edit. For multiple named tracks pass names in creation order with count, instead of separate rename_track calls. For one track optionally supply name."
            } else {
                "Append empty audio tracks in one undoable edit. Supply count=1 for a single track, optionally with a name."
            };
            v.push(tool(
                "add_audio_tracks",
                description,
                add_tracks,
                json!(["count"]),
            ));
            v.push(tool("copy_time_range","Capture editable regions across all tracks into this turn’s private clipboard. Use first_bar and last_bar_inclusive (one-based), OR start_seconds and end_seconds (end exclusive). Does not edit the song or move transport.",json!({"first_bar":bar,"last_bar_inclusive":bar,"start_seconds":sec,"end_seconds":sec}),json!([])));
            v.push(tool("paste_time_range","Place the captured regions on their original tracks at destination_bar (one-based) OR destination_seconds. Preserves destination material, extends duration if needed, leaves playhead and Cycle alone.",json!({"destination_bar":bar,"destination_seconds":sec}),json!([])));
            v.push(tool(
                "adjust_region_gain",
                "Change each region's existing gain by a relative dB amount",
                json!({"regions":ids,"db":{"type":"number"}}),
                json!(["regions", "db"]),
            ));
            v.push(tool("set_region_property","Set an absolute region property by stable ID. Rate is derived during Stretch or Follow Tempo. To recover a rejection, explicitly retry that property on every affected region here or in a valid batch. Anchor is beats/time, playback is stretch/repitch. fit_bars enables Stretch and tempo following. Follow_tempo, voice and ducking accept booleans. Fade curves are linear, equal_power, s_curve or exponential.",json!({"regions":ids,"property":{"enum":["gain_db","pan","rate","anchor","playback","follow_tempo","source_bpm","fit_bars","transpose","fine_tune","start","duration","offset","fade_in","fade_out","muted","reverse","voice","ducking","fade_curve"]},"value":{"type":["number","boolean","string"]}}),json!(["regions","property","value"])));
        }
        if settings.composition {
            composition::advertise(&mut v, read_only, settings);
        }
        if !settings.batching {
            return v;
        }
        for entry in &mut v {
            if let Some(max) = batch_limit(entry["name"].as_str().unwrap_or_default()) {
                let single = entry["inputSchema"].clone();
                entry["inputSchema"]["properties"]["requests"] =
                    json!({"type":"array","minItems":1,"maxItems":max,"items":single});
                entry["inputSchema"]["required"] = json!([]);
                let write = matches!(
                    entry["name"].as_str(),
                    Some("import_library_sample" | "create_arrangement_section" | "set_track_mix")
                );
                let behavior = if write {
                    "The batch is atomic. On error correct and retry the entire batch. Ordered results correspond to the requests."
                } else {
                    "Returns results in input order, one response or error per item."
                };
                entry["description"] = json!(format!(
                    "{} For multiple independent requests use only requests (1–{max} single-call argument objects). {behavior}",
                    entry["description"].as_str().unwrap_or_default()
                ));
            }
        }
        v
    }
    #[cfg(test)]
    pub fn call(&mut self, name: &str, a: &Value) -> Result<Value, String> {
        self.call_cancellable(name, a, &std::sync::atomic::AtomicBool::new(false))
    }
    pub(super) fn call_cancellable(
        &mut self,
        name: &str,
        a: &Value,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<Value, String> {
        if !self.settings.batching && name == "add_audio_tracks" && a.get("names").is_some() {
            return Err("Bulk naming is disabled".into());
        }
        if !self.settings.composition
            && matches!(
                name,
                "find_compatible_sounds" | "create_arrangement" | "update_arrangement"
            )
        {
            return Err("High-level composition is disabled".into());
        }
        if self.settings.composition {
            match name {
                "find_compatible_sounds" if a.get("requests").is_none() => {
                    return self.find_sounds(a, stop, None);
                }
                "create_arrangement" | "update_arrangement" if !self.plan => {
                    return self.compose(a, stop, name == "update_arrangement");
                }
                _ => (),
            }
        }
        if let Some(max) = batch_limit(name)
            && let Some(requests) = a.get("requests")
        {
            if !self.settings.batching {
                return Err("Request batching is disabled".into());
            }
            let rows = requests
                .as_array()
                .filter(|r| (1..=max).contains(&r.len()))
                .ok_or_else(|| format!("Expected 1–{max} requests"))?;
            if a.as_object().is_none_or(|obj| obj.len() != 1)
                || rows
                    .iter()
                    .any(|q| !q.is_object() || q.get("requests").is_some())
            {
                return Err("Supply only requests, each a single argument object".into());
            }
            if matches!(
                name,
                "import_library_sample" | "create_arrangement_section" | "set_track_mix"
            ) {
                if self.plan {
                    return Err("Plan is read-only".into());
                }
                // Faders never mutate regions. Keep rollback independent of song length.
                let mixer = (name == "set_track_mix").then(|| {
                    (
                        self.mixer_changed,
                        self.song.tracks.iter().map(|t| t.state).collect::<Vec<_>>(),
                    )
                });
                let sections = self.song.sections.clone();
                let checkpoint = self.media.as_ref().map(|m| m.import_checkpoint());
                let flags = (self.failed, self.structural_edit, self.media_edit);
                let rejected = self.rejected_sections.clone();
                let mut results = Vec::with_capacity(rows.len());
                for (i, q) in rows.iter().enumerate() {
                    let item = if stop.load(std::sync::atomic::Ordering::Relaxed) {
                        Err("Cancelled".to_string())
                    } else {
                        self.call_cancellable(name, q, stop)
                    };
                    match item {
                        Ok(v) => results.push(v),
                        Err(e) => {
                            if let Some((changed, states)) = mixer {
                                self.mixer_changed = changed;
                                for (track, state) in self.song.tracks.iter_mut().zip(states) {
                                    track.state = state;
                                }
                            }
                            self.song.sections = sections;
                            if let (Some(m), Some(mark)) = (&mut self.media, checkpoint) {
                                m.restore_imports(mark);
                            }
                            (self.failed, self.structural_edit, self.media_edit) = flags;
                            self.rejected_sections = rejected;
                            return Err(format!(
                                "requests[{i}]: {e}. Batch rolled back. Retry the full batch."
                            ));
                        }
                    }
                }
                return Ok(json!({"results":results}));
            }
            if name == "find_compatible_sounds" {
                return self.find_roles(rows, stop);
            }
            if name == "analyze_mix"
                && rows.len() > 1
                && let Some(media) = &self.media
            {
                return media.measure(&self.song, self.duration, self.cycle.clone(), name, a, stop);
            }
            let mut results = Vec::with_capacity(rows.len());
            for q in rows {
                if stop.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                let value = self
                    .call_cancellable(name, q, stop)
                    .unwrap_or_else(|error| json!({"error":error}));
                results.push(value);
            }
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            if matches!(name, "search_library_samples" | "get_library_matches") {
                return Ok(json!({"batched":true,"results":results}));
            }
            return Ok(json!({"results":results}));
        }
        if name == "analyze_harmony" {
            return self.media.as_ref().ok_or("Open a project")?.harmony(
                &self.song,
                &self.selected,
                a,
                stop,
            );
        }
        if matches!(
            name,
            "analyze_mix" | "analyze_energy_map" | "listen_to_mix" | "analyze_rhythm_grid"
        ) {
            return self.media.as_ref().ok_or("Open a project")?.measure(
                &self.song,
                self.duration,
                self.cycle.clone(),
                name,
                a,
                stop,
            );
        }
        if matches!(
            name,
            "search_library_samples"
                | "get_library_pool"
                | "get_library_sample_analysis"
                | "get_library_sample_metadata"
                | "import_library_sample"
                | "inspect_library_sample_detail"
        ) && let Some(t) = a.get("track_id")
            && !self
                .song
                .tracks
                .iter()
                .any(|lane| t.as_str() == Some(lane.id.as_str()))
        {
            return Err("Unknown track".into());
        }
        if name != "apply_audio_processing"
            && let Some(result) = self.job_tool(name, a)?
        {
            if matches!(name, "run_audio_processing" | "render_audio_plugin")
                && let Some(id) = result["id"].as_str()
            {
                self.audio_previews.push(id.to_owned());
            }
            return Ok(result);
        }
        if let Some(result) = self.library_read(name, a)? {
            return Ok(result);
        }
        if let Some(result) = self.read_tool(name, a)? {
            return Ok(result);
        }
        if name == "search_regions_by_sample_name" {
            let query = a["query"].as_str().ok_or("Missing query")?;
            let result = super::region_search::search(
                &self.song,
                self.media
                    .as_ref()
                    .map(|m| m.asset_names())
                    .unwrap_or_default(),
                query,
                a["asset_id"].as_str(),
                a["offset"].as_u64().unwrap_or(0) as usize,
            )?;
            if a["show_in_chat"].as_bool().unwrap_or(true) {
                self.region_search = Some(query.to_owned())
            }
            return Ok(result);
        }
        if matches!(
            name,
            "get_project_asset_analysis" | "get_project_asset_metadata"
        ) {
            let id = a["asset_id"].as_str().ok_or("Expected project asset_id")?;
            let slice = a
                .get("slice")
                .map(|v| {
                    v.as_u64()
                        .and_then(|i| usize::try_from(i).ok())
                        .ok_or("Expected a zero-based slice index")
                })
                .transpose()?;
            if name == "get_project_asset_metadata" && slice.is_some() {
                return Err("Metadata has no slices".into());
            }
            return self.media.as_ref().ok_or("Open a project")?.asset_details(
                id,
                name == "get_project_asset_analysis",
                slice,
            );
        }
        if name == "get_song" {
            return Ok(
                json!({"project": self.media.as_ref().map(|m|m.project_identity()), "selected_region_ids":self.selected,"master_gain_db":self.song.master_gain_db.unwrap_or(0.),"captured_playhead_seconds":self.playhead_seconds,"cycle_enabled":self.cycle_enabled,"cycle":self.cycle,"duration_seconds":self.duration,"music":self.song.music,"timeline":self.song.timing,"sections":self.song.sections,"tracks":self.song.tracks.iter().enumerate().map(|(i,t)|json!({"id":t.id,"position":i+1,"label":format!("A{}",i+1),"name":t.name,"state":t.state,"region_count":t.regions.len()})).collect::<Vec<_>>()}),
            );
        }
        if matches!(
            name,
            "list_library_folders"
                | "get_library_pool"
                | "search_library_samples"
                | "list_project_assets"
        ) {
            let m = self
                .media
                .as_ref()
                .ok_or("Open a library-enabled project")?;
            let t = a["track_id"].as_str();
            let q = a["query"].as_str().unwrap_or("");
            return match name {
                "list_library_folders" => m.folders(
                    q,
                    a["offset"].as_u64().unwrap_or(0) as usize,
                    a["limit"]
                        .as_u64()
                        .unwrap_or(if q.is_empty() || q.ends_with('/') {
                            500
                        } else {
                            100
                        })
                        .clamp(1, 500) as usize,
                ),
                "get_library_pool" => m.pool(t),
                "list_project_assets" => m.assets(&self.song),
                _ => m.agent_search(
                    a["library_id"].as_str(),
                    t,
                    q,
                    a["offset"].as_u64().unwrap_or(0) as usize,
                    (a["limit"].as_u64().unwrap_or(24) as usize).clamp(1, 100),
                ),
            };
        }
        let ids: BTreeSet<String> =
            serde_json::from_value(a.get("regions").cloned().unwrap_or(json!([])))
                .map_err(|_| "Expected region IDs")?;
        if name == "list_regions" {
            self.song.sync_positions();
            let grid = self.song.music;
            let mut rows = self
                .song
                .tracks
                .iter()
                .filter(|t| a["track"].as_str().is_none_or(|id| id == t.id))
                .flat_map(|t| {
                    t.regions
                        .iter()
                        .filter(|r| ids.is_empty() || ids.contains(&r.id))
                        .map(move |r| json!({"track":t.id,"region":r,"anchor":if r.mix.timing.start_quarters.is_some(){"beats"}else{"time"},"playback":if r.mix.timing.pitch_cents.is_some(){"stretch"}else{"repitch"},"position":grid.map(|g|g.position(r.start))}))
                })
                .skip(a["offset"].as_u64().unwrap_or(0) as usize)
                .take(100)
                .collect::<Vec<_>>();
            if let Some(media) = &self.media {
                media.summarize_regions(&mut rows);
            }
            return Ok(Value::Array(rows));
        }
        if self.plan {
            return Err("Plan is read-only".into());
        }
        if matches!(
            name,
            "set_track_headers" | "set_inspector" | "set_snap_playhead"
        ) {
            use crate::session::SessionCommand;
            let enabled = a["enabled"].as_bool().ok_or("Expected boolean enabled")?;
            let command = match name {
                "set_track_headers" => SessionCommand::SetTrackHeaders { enabled },
                "set_inspector" => SessionCommand::SetInspector { enabled },
                _ => SessionCommand::SetSnapPlayhead { enabled },
            };
            let state = self
                .media
                .as_ref()
                .ok_or("Open a project")?
                .window_command(command)?;
            if name == "set_snap_playhead" {
                return Ok(json!({
                    "snap_playhead": state["snap_playhead"],
                    "snap": state["snap"],
                    "effective_snap": state["effective_snap"],
                }));
            }
            return Ok(json!({
                "track_headers_open": state["track_headers_open"],
                "track_headers_visible": state["track_headers_visible"],
                "inspector": state["inspector"],
                "inspector_visible": state["inspector_visible"],
            }));
        }
        if name == "set_library_width" {
            let width = a["width"]
                .as_f64()
                .ok_or("Supply width in logical pixels")? as f32;
            let state = self
                .media
                .as_ref()
                .ok_or("Open a project")?
                .window_command(crate::session::SessionCommand::SetLayout {
                    library_width: Some(width),
                    header_width: None,
                    inspector_width: None,
                    picture_fraction: None,
                })?;
            return Ok(state["layout"].clone());
        }
        if name == "batch_edit_regions" {
            let id = a["batch_id"]
                .as_str()
                .filter(|v| !v.trim().is_empty())
                .ok_or("Supply batch_id")?
                .to_owned();
            let result = self.batch(a);
            match &result {
                Ok(_) => {
                    self.rejected_batches.remove(&id);
                }
                Err(e) => {
                    self.rejected_batches.insert(id, e.clone());
                }
            }
            return result;
        }
        let result = self.edit(name, a, &ids);
        // Placements are validated on a private song copy. A corrected ID
        // resolves one rejection, never another placement or an unrelated edit.
        if name == "place_sample_regions" {
            if let Err(reason) = result {
                let field = if self.media.as_ref().is_some_and(|m| {
                    !m.asset_names()
                        .contains_key(a["asset_id"].as_str().unwrap_or_default())
                }) {
                    "asset_id"
                } else if !self.song.tracks.iter().any(|t| t.id == a["track_id"]) {
                    "track_id"
                } else {
                    self.failed = true;
                    return Err(reason);
                };
                let message = format!(
                    "{reason} ({field} = {}). Retry the same placement with the correct {field}.",
                    a[field]
                );
                if !self.rejected_placements.iter().any(|(q, _, _)| q == a) {
                    self.rejected_placements
                        .push((a.clone(), field, message.clone()));
                }
                return Err(message);
            }
            if let Some(i) = self.rejected_placements.iter().position(|(q, field, _)| {
                let mut corrected = q.clone();
                corrected[*field] = a[*field].clone();
                corrected == *a
            }) {
                self.rejected_placements.remove(i);
            }
            return result;
        }
        // Section validation is atomic. A successful retry of the same named
        // section resolves its rejection without clearing unrelated errors.
        if name == "create_arrangement_section" {
            let section = a["name"].as_str().unwrap_or("").trim().to_owned();
            match &result {
                Ok(_) => {
                    self.rejected_sections.remove(&section);
                }
                Err(reason) => {
                    self.rejected_sections.insert(section, reason.clone());
                }
            }
        } else if name == "set_library_pool"
            && (a.get("track_id").is_none() || a["track_id"].is_string())
        {
            // Replacing a pool validates all folders before changing the draft.
            // Only a successful replacement of this same pool resolves its error.
            let target = a["track_id"].as_str().map(str::to_owned);
            match &result {
                Ok(_) => {
                    self.rejected_pools.remove(&target);
                }
                Err(reason) => {
                    self.rejected_pools.insert(target, reason.clone());
                }
            }
        } else if name == "apply_audio_processing" {
            // Apply validates and stages privately before changing the draft.
            // Resolve only a retry for this destination, never unrelated edits.
            let q = &a["request"];
            let target =
                json!([q["action"], q["track"], q["region"], q["start"], q["asset"]]).to_string();
            let job = a["id"].as_str().unwrap_or_default().to_owned();
            match &result {
                Ok(_) => {
                    self.rejected_applies.remove(&(job, target.clone()));
                    self.rejected_applies.remove(&(String::new(), target));
                }
                Err(reason) => {
                    let known = self.media.as_ref().is_some_and(|m| m.has_audio_job(&job));
                    self.rejected_applies.insert(
                        (if known { job } else { String::new() }, target),
                        reason.clone(),
                    );
                }
            }
        } else if name == "set_region_property"
            && !ids.is_empty()
            && let Some(property) = a["property"].as_str()
        {
            // The whole selection rolls back on error, including targets
            // visited before the rejected one. Each needs its own correction.
            for id in ids {
                let key = (id, property.to_owned());
                match &result {
                    Ok(_) => {
                        self.rejected_properties.remove(&key);
                    }
                    Err(reason) => {
                        self.rejected_properties.insert(key, reason.clone());
                    }
                }
            }
        } else if result.is_err() {
            self.failed = true;
        }
        result
    }
    fn edit(&mut self, name: &str, a: &Value, ids: &BTreeSet<String>) -> Result<Value, String> {
        if name == "apply_audio_processing"
            && let Some(result) = self.job_tool(name, a)?
        {
            return Ok(result);
        }
        if let Some(result) = self.library_write(name, a)? {
            return Ok(result);
        }
        if let Some(result) = self.arrangement_edit(name, a, ids)? {
            return Ok(result);
        }
        match name {
            "import_library_sample" => {
                let m = self.media.as_mut().ok_or("Open a project")?;
                let v = m.import(
                    serde_json::from_value(a["source"].clone())
                        .map_err(|_| "Expected a library/path search result")?,
                    a["track_id"].as_str(),
                )?;
                self.structural_edit = true;
                self.media_edit = true;
                return Ok(v);
            }
            "place_sample_regions" => {
                let (v, unit) = match (a.get("start_seconds"), a.get("start_quarters")) {
                    (Some(v), None) => (v, 1.),
                    (None, Some(v)) => (
                        v,
                        self.song.music.ok_or("Set tempo or use seconds")?.quarter(),
                    ),
                    _ => return Err("Specify start_seconds or start_quarters".into()),
                };
                let mut starts: Vec<f64> = serde_json::from_value(v.clone())
                    .map_err(|_| "Expected numeric start positions")?;
                for n in &mut starts {
                    *n *= unit;
                }
                let mut next = self.song.clone();
                let mut end = self.duration;
                let ids = self.media.as_ref().ok_or("Open a project")?.place(
                    &mut next,
                    &mut end,
                    a["track_id"].as_str().ok_or("Missing track_id")?,
                    a["asset_id"].as_str().ok_or("Missing asset_id")?,
                    &starts,
                    a.get("duration_seconds")
                        .map(|v| v.as_f64().ok_or("Invalid duration"))
                        .transpose()?,
                )?;
                let lane = next
                    .tracks
                    .iter_mut()
                    .find(|t| t.id == a["track_id"])
                    .ok_or("Unknown track")?;
                end = self.duration;
                for r in lane.regions.iter_mut().rev().take(ids.len()) {
                    super::batch::timing(r, next.music, a, true)?;
                    end = end.max(r.start + r.duration);
                }
                next.validate()?;
                self.song = next;
                self.duration = end;
                self.affected.extend(ids.iter().cloned());
                self.structural_edit = true;
                self.media_edit = true;
                return Ok(json!({"region_ids":ids}));
            }
            "create_arrangement_section" => {
                let bar = a
                    .get("start_bar")
                    .map(|v| serde_json::from_value(v.clone()).map_err(|_| "Invalid start_bar"))
                    .transpose()?;
                let seconds = a
                    .get("start_seconds")
                    .map(|v| v.as_f64().ok_or("Invalid start_seconds"))
                    .transpose()?;
                let id = crate::edit_history::ArrangementEdit::create_arrangement_section(
                    &mut self.song,
                    a["name"].as_str().ok_or("Missing name")?,
                    bar,
                    seconds,
                    self.duration,
                )?;
                self.structural_edit = true;
                return Ok(json!({"section_id":id}));
            }
            "move_track" => {
                let track = a["track_id"].as_str().ok_or("Missing track_id")?;
                let position = a["position"]
                    .as_u64()
                    .and_then(|p| usize::try_from(p).ok())
                    .ok_or("Expected a positive integer position")?;
                let changed = crate::edit_history::ArrangementEdit::move_track(
                    &mut self.song,
                    track,
                    position,
                )?;
                self.structural_edit |= changed;
                return Ok(json!({"track_id":track,"position":position,"changed":changed}));
            }
            "rename_track" => {
                let id = a["track_id"].as_str().ok_or("Missing track_id")?;
                let name = a["name"].as_str().ok_or("Missing name")?;
                let before = crate::edit_history::ArrangementEdit::apply_metadata(
                    &mut self.song,
                    "track",
                    id,
                    name,
                )?;
                self.structural_edit |= before != name;
                return Ok(json!({"track_id":id,"name":name}));
            }
            "add_audio_tracks" => {
                let count = a["count"]
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or("Expected track count")?;
                let names = a
                    .get("names")
                    .map(|v| {
                        serde_json::from_value::<Vec<String>>(v.clone()).map_err(|e| e.to_string())
                    })
                    .transpose()?;
                if let Some(names) = &names
                    && (a.get("name").is_some()
                        || names.len() != count
                        || names.iter().any(|n| n.trim().is_empty()))
                {
                    return Err(
                        "Supply one nonempty name per track and omit name when using names".into(),
                    );
                }
                let added = crate::projects::append_audio_tracks(
                    &mut self.song,
                    count,
                    a.get("name")
                        .map(|v| v.as_str().ok_or("Expected track name").map(str::to_owned))
                        .transpose()?,
                )?;
                if let Some(names) = names {
                    let start = self.song.tracks.len() - count;
                    for (track, name) in self.song.tracks[start..].iter_mut().zip(names) {
                        track.name = name;
                    }
                }
                self.structural_edit = true;
                return Ok(json!({"created_track_ids":added}));
            }
            "select_all_regions" => {
                self.selected = crate::time_range::all_region_ids(&self.song);
                self.selection_changed = true;
                return Ok(json!({"selected_region_ids":self.selected}));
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
        if matches!(
            name,
            "copy_time_range" | "paste_time_range" | "paste_at_playhead"
        ) {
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
            let at = if name == "paste_at_playhead" {
                self.playhead_seconds
                    .ok_or("No playhead captured for this message")?
            } else {
                pos("destination_bar", "destination_seconds", false)?
            };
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
                    Some("voice") => Property::Voice,
                    Some("ducking") => Property::Duck,
                    Some("fade_curve") => Property::Curve,
                    Some("pan") => Property::Pan,
                    Some("rate") => Property::Rate,
                    Some("anchor") => Property::Anchor,
                    Some("playback") => Property::Playback,
                    Some("follow_tempo") => Property::Follow,
                    Some("source_bpm") => Property::Bpm,
                    Some("fit_bars") => Property::Fit,
                    Some("transpose") => Property::Transpose,
                    Some("fine_tune") => Property::FineTune,
                    Some("start") => Property::Start,
                    Some("duration") => Property::Duration,
                    Some("offset") => Property::Offset,
                    Some("fade_in") => Property::FadeIn,
                    Some("fade_out") => Property::FadeOut,
                    _ => return Err("Unknown property".into()),
                };
                let input = a["value"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| a["value"].to_string());
                if input.is_empty() {
                    return Err("Specify an explicit value".into());
                }
                p.apply_grid(r, &input, "", self.duration, next.music)?;
            }
        } else {
            return Err("Unsupported tool".into());
        }
        self.song = next;
        self.affected.extend(ids.iter().cloned());
        Ok(json!({"region_ids":ids}))
    }
    pub fn region_change_groups(&self) -> std::collections::BTreeMap<String, String> {
        let index = |song: &SampleArrangement| {
            song.tracks
                .iter()
                .flat_map(|t| {
                    t.regions
                        .iter()
                        .filter(|r| self.affected.contains(&r.id))
                        .map(|r| (r.id.clone(), (t.id.clone(), json!(r))))
                })
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let before = index(&self.base);
        let after = index(&self.song);
        self.affected
            .iter()
            .filter_map(|id| {
                let group = match (before.get(id), after.get(id)) {
                    (None, Some(_)) => "Added",
                    (Some(_), None) => "Removed",
                    (Some((old_track, a)), Some((track, b))) => {
                        if a == b && old_track == track {
                            return None;
                        }
                        if a["mix"]["muted"] != b["mix"]["muted"] {
                            if b["mix"]["muted"] == true {
                                "Muted"
                            } else {
                                "Unmuted"
                            }
                        } else if a["sample"] != b["sample"] {
                            "Sample replaced"
                        } else if old_track != track || a["start"] != b["start"] {
                            "Moved"
                        } else if a["duration"] != b["duration"] {
                            "Resized"
                        } else {
                            let x = &a["mix"];
                            let y = &b["mix"];
                            let keys: Vec<_> = y
                                .as_object()?
                                .keys()
                                .filter(|k| x[*k] != y[*k])
                                .map(String::as_str)
                                .collect();
                            match keys.as_slice() {
                                ["gain_db"] => "Gain changed",
                                ["pan"] => "Pan changed",
                                ["effects"] => "Effects changed",
                                ["rate"] => "Rate changed",
                                keys if keys.iter().all(|k| k.starts_with("fade_")) => {
                                    "Fades changed"
                                }
                                _ => "Edited",
                            }
                        }
                    }
                    _ => return None,
                };
                Some((id.clone(), group.to_owned()))
            })
            .collect()
    }

    pub fn changes(&self, live: &SampleArrangement) -> Result<Vec<RegionPosition>, String> {
        if let Some((id, e)) = self.rejected_batches.iter().next() {
            return Err(format!("Batch {id} rejected. {e}. Draft discarded."));
        }
        if let Some((name, reason)) = self.rejected_sections.iter().next() {
            return Err(format!(
                "Could not create arrangement section ‘{name}’. {reason}. Draft discarded."
            ));
        }
        if let Some((track, reason)) = self.rejected_pools.iter().next() {
            let target = track
                .as_ref()
                .map_or_else(|| "song pool".into(), |id| format!("pool for track {id}"));
            return Err(format!("Could not set {target}. {reason} Draft discarded."));
        }
        if let Some(reason) = self.rejected_applies.values().next() {
            return Err(format!(
                "An audio Apply was not completed: {reason}. Draft discarded."
            ));
        }
        if let Some((_, _, reason)) = self.rejected_placements.first() {
            return Err(format!(
                "Unresolved sample placement. {reason} Draft discarded."
            ));
        }
        if let Some(((region, property), reason)) = self.rejected_properties.first_key_value() {
            return Err(format!(
                "Unresolved {property} edit on region {region}. {reason}. Draft discarded."
            ));
        }
        if self.failed {
            return Err("Discarded draft after a rejected edit".into());
        }
        if self.affected.is_empty()
            && !self.structural_edit
            && !self.mixer_changed
            && !self.metadata_changed
            && self.selected_tracks.is_none()
            && !self.selection_changed
        {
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

fn batch_limit(name: &str) -> Option<usize> {
    match name {
        "find_library_matches" => Some(crate::projects::matching::MAX_QUEUED),
        "find_compatible_sounds"
        | "list_regions"
        | "set_track_mix"
        | "import_library_sample"
        | "create_arrangement_section"
        | "get_library_matches"
        | "cancel_library_matches"
        | "search_library_samples"
        | "analyze_mix"
        | "analyze_rhythm_grid"
        | "get_project_asset_analysis"
        | "get_project_asset_metadata"
        | "get_library_sample_analysis"
        | "get_library_sample_metadata" => Some(64),
        _ => None,
    }
}
