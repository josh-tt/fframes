//! Background processing shares native workers; only Apply stages a song change.
use super::Draft;
use serde_json::{Value, json};
pub(super) fn schemas(plan: bool) -> Vec<Value> {
    let tool = |name: &str, description: &str, properties: Value, required: Value| json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}});
    let s = json!({"type":"string"});
    let ix = json!({"type":"integer","minimum":0});
    let n = json!({"type":"number"});
    let strings = json!({"type":"array","items":s});
    let id = json!({"id":s});
    let need = json!(["id"]);
    let mut v = vec![
        tool(
            "get_audio_processing",
            "Read an Agent audio job in this open project by ID. Ready outputs can be auditioned in Sample Editor.",
            id.clone(),
            need.clone(),
        ),
        tool(
            "get_corpus_job",
            "Read an Agent corpus job in this open project. A completed fit returns a dataset handle.",
            id.clone(),
            need.clone(),
        ),
    ];
    let plugin = json!({"plugin":s});
    v.extend([
        tool(
            "list_audio_plugins",
            "Find locally installed AU and VST3 candidates and built-in Reverb by name.",
            json!({"query":s}),
            json!([]),
        ),
        tool(
            "inspect_audio_plugin",
            "Read installed identity, the exact plugin_key accepted by Render, instrument flag and normalized parameter keys.",
            plugin,
            json!(["plugin"]),
        ),
        tool(
            "get_plugin_clip",
            "Read notes, automation, source and patch reference by project asset ID, including the asset returned by Apply earlier in this turn.",
            json!({"asset":s}),
            json!(["asset"]),
        ),
    ]);
    if plan {
        return v;
    }
    let input = json!({"type":"object","description":"Choose one library ID/path, committed project asset ID, or committed region ID. Optional bounds are in seconds.","properties":{"library":s,"asset":s,"region":s,"slice":ix,"start":n,"end":n},"additionalProperties":false});
    let automation = json!({"type":"array","items":{"type":"object","properties":{"beat":n,"parameter":s,"value":n,"interpolation":{"enum":["step","linear","smooth"],"description":"Shape from this point to the next on the same parameter. Default step holds, linear ramps, smooth eases in and out. Start at beat 0 for an immediate ramp."}},"required":["beat","parameter","value"],"additionalProperties":false}});
    let effects = json!({"type":"array","maxItems":16,"items":{"type":"object","properties":{"id":s,"plugin":s,"parameters":{"type":"object","additionalProperties":n},"automation":automation},"required":["plugin"],"additionalProperties":false}});
    v.extend([
        tool("remove_sample_plugin","Remove one plug-in from the current Sample Editor preview chain. Read sample_plugin_chain with get_session_state for slot numbers and names. Slots start at 1. Returns the remaining draft. Does not edit the arrangement or applied takes.",json!({"slot":{"type":"integer","minimum":1}}),json!(["slot"])),
        tool("render_audio_plugin","Preview an installed effect on project audio or an instrument phrase. When designing or modifying a patch, inspect the plug-in first and use its reported parameter keys. Optional effects is an ordered chain after the source; each stage uses an installed effect key or builtin/Reverb, normalized parameters and beat-relative automation. On revision omit effects to preserve the chain, or send the complete ordered list retaining existing stage IDs. tail_seconds covers the entire chain. Supply render_name for the take label shown in Project Media and Arrange. Revise from_job or from_asset with only the fields to replace. Note IDs are stable, times are clip-relative beats, channels 1–16. Each render including tail can be up to 90 seconds. Render one take at a time. Poll get_audio_processing until ready before starting the next. Keep each job ID for audition and Apply. Apply explicitly.",json!({"request":{"type":"object","properties":{"plugin":s,"effects":effects,"render_name":s,"kind":{"enum":["effect","instrument"]},"input":input,"tempo":n,"tail_seconds":n,"notes":{"type":"array","items":{"type":"object","properties":{"id":s,"pitch":ix,"velocity":ix,"channel":ix,"start":n,"duration":n},"required":["id","pitch","velocity","start","duration"],"additionalProperties":false}},"parameters":{"type":"object","additionalProperties":n},"automation":automation,"from_job":s,"from_asset":s},"additionalProperties":false}}),json!(["request"])),
        tool("run_audio_processing","Start a temporary Sample Editor job. Poll its ID. Outputs are zero-based. No song edit until apply_audio_processing.",json!({"track_id":s,"request":{"type":"object","properties":{"method":{"enum":["hpss","sines","transients","nmf","nmf_cross","audio_transport","nmf_filter","nmf_morph"]},"input":input,"other":input,"components":ix,"iterations":ix,"seed":ix,"interpolation":n,"event_threshold":n,"min_gap_seconds":n,"gains_db":{"type":"array","items":n}},"required":["method","input"],"additionalProperties":false}}),json!(["request"])),
        tool("cancel_audio_processing","Cancel an unfinished audio job by ID.",id.clone(),need.clone()),
        tool("audition_audio_processing","On request, play a ready output on the audition bus. Omit output to stop. Leaves the song and playhead alone.",json!({"id":s,"output":ix}),need.clone()),
        tool("apply_audio_processing","On request stage a ready output for import, placement at start seconds, or replacement by region ID. Omit output for a single-output render. Specify a zero-based output for multi-output jobs. Groove places activation hits using a project asset.",json!({"id":s,"request":{"type":"object","properties":{"action":{"enum":["import","place","replace","groove"]},"output":ix,"region":s,"track":s,"asset":s,"component":ix,"start":n},"required":["action"],"additionalProperties":false}}),json!(["id","request"])),
        tool("run_corpus_operation","Start a library dataset or model job. Fit uses fully approved library ID/folder scopes and ordered feature names. Poll for the dataset handle before using it in another operation. Rows and columns are zero-based. No song edits.",json!({"track_id":s,"request":{"type":"object","properties":{"operation":{"enum":["fit","describe","rows","neighbors","filter","stats","buffer","fit_model","predict","model_rows"]},"name":s,"scopes":strings,"features":strings,"hits":{"type":"boolean"},"dataset":s,"offset":ix,"row":ix,"k":ix,"exact":{"type":"boolean"},"contains":s,"radius":n,"column":ix,"comparison":s,"value":n,"standardized":{"type":"boolean"},"flatten":s,"model_id":s,"vector":{"type":"array","items":n},"model":{"type":"object","properties":{"kind":{"enum":["kmeans","pca","classify","regress"]},"clusters":ix,"dimensions":ix,"labels":{"type":"object","additionalProperties":s},"values":{"type":"object","additionalProperties":n},"k":ix},"required":["kind"],"additionalProperties":false}},"required":["operation"],"additionalProperties":false}}),json!(["request"])),
        tool("cancel_corpus_job","Request cancellation of an unfinished corpus operation.",id,need)
    ]);
    v
}
impl Draft {
    pub(super) fn job_tool(&mut self, name: &str, a: &Value) -> Result<Option<Value>, String> {
        if !matches!(
            name,
            "get_audio_processing"
                | "list_audio_plugins"
                | "inspect_audio_plugin"
                | "get_plugin_clip"
                | "remove_sample_plugin"
                | "render_audio_plugin"
                | "get_corpus_job"
                | "run_audio_processing"
                | "cancel_audio_processing"
                | "audition_audio_processing"
                | "apply_audio_processing"
                | "run_corpus_operation"
                | "cancel_corpus_job"
        ) {
            return Ok(None);
        }
        if self.plan
            && !matches!(
                name,
                "get_audio_processing"
                    | "get_corpus_job"
                    | "list_audio_plugins"
                    | "inspect_audio_plugin"
                    | "get_plugin_clip"
            )
        {
            return Err("Plan is read-only".into());
        }
        let m = self.media.as_mut().ok_or("Open a project")?;
        let id = || a["id"].as_str().ok_or("Missing job ID");
        let track = a
            .get("track_id")
            .map(|v| {
                v.as_str()
                    .filter(|id| self.song.tracks.iter().any(|t| t.id == *id))
                    .ok_or("Unknown track")
            })
            .transpose()?;
        Ok(Some(match name {
            "list_audio_plugins" => {
                crate::projects::processing::plugins::list(a["query"].as_str().unwrap_or(""))
            }
            "inspect_audio_plugin" => crate::projects::processing::plugins::inspect(
                a["plugin"].as_str().ok_or("Missing plug-in ID")?,
            )?,
            "get_plugin_clip" => m.plugin_clip(a["asset"].as_str().ok_or("Missing asset ID")?)?,
            "remove_sample_plugin" => m.remove_sample_plugin(
                serde_json::from_value(a["slot"].clone()).map_err(|_| "Expected a plug-in slot")?,
            )?,
            "render_audio_plugin" => m.render_plugin(
                serde_json::from_value(a["request"].clone()).map_err(|e| e.to_string())?,
            )?,
            "get_audio_processing" | "cancel_audio_processing" => {
                m.audio_status(id()?, name.starts_with("cancel"))?
            }
            "get_corpus_job" | "cancel_corpus_job" => {
                m.corpus_status(id()?, name.starts_with("cancel"))?
            }
            "run_audio_processing" => m.start_audio_job(
                serde_json::from_value(a["request"].clone()).map_err(|e| e.to_string())?,
                track,
            )?,
            "run_corpus_operation" => m.start_corpus_job(
                serde_json::from_value(a["request"].clone()).map_err(|e| e.to_string())?,
                track,
            )?,
            "audition_audio_processing" => m.preview_output(
                id()?,
                a.get("output")
                    .map(|v| serde_json::from_value(v.clone()))
                    .transpose()
                    .map_err(|e| e.to_string())?,
            )?,
            _ => {
                let v = m.apply_output(
                    &mut self.song,
                    &mut self.duration,
                    id()?,
                    a["request"].clone(),
                )?;
                self.media_edit = true;
                self.structural_edit = true;
                self.affected.extend(
                    v["regions"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|r| r.as_str().map(str::to_owned)),
                );
                v
            }
        }))
    }
}
