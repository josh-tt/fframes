use super::*;
use crate::projects::processing::plugins::automation_lanes;
use crate::projects::{
    MenuAction,
    library::{Browser, LibraryLayout, TrackRollSource as RollSource},
};

impl Studio {
    pub(crate) fn library_pool_actions(&self, b: &Browser) -> Vec<(MenuAction, String)> {
        use MenuAction::*;
        if let Some(sources) = &b.metadata_choices {
            let mut items = sources
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(i, v)| {
                    (
                        LibraryPickMetadataSource(i),
                        v["name"].as_str().unwrap_or("Catalog").to_owned(),
                    )
                })
                .collect::<Vec<_>>();
            items.push((
                LibraryPickMetadataSource(items.len()),
                "Choose CSV file…".into(),
            ));
            return items;
        }
        use crate::projects::index_control::{GROUPS, Operation};
        let mut actions = Vec::new();
        for (group, title) in GROUPS {
            for (op, verb) in [
                (Operation::Pause, "Pause"),
                (Operation::Resume, "Resume"),
                (Operation::Stop, "Stop"),
                (Operation::Start, "Start"),
            ] {
                if b.indexing.available(group, op) {
                    actions.push((
                        IndexControl(group, op),
                        match (group, op) {
                            (crate::projects::index_control::Group::All, Operation::Resume) => {
                                "Resume paused indexing".into()
                            }
                            (crate::projects::index_control::Group::All, Operation::Start) => {
                                "Start stopped indexing".into()
                            }
                            _ => format!("{verb} {}", title.to_lowercase()),
                        },
                    ));
                }
            }
        }
        actions.push((CorpusOpen(true), "Corpus tools…".into()));
        let sem = &b.semantic_state;
        actions.push((
            SemanticAction("install"),
            if sem["installed"] == true {
                "Verify or repair semantic model…"
            } else {
                "Install semantic model…"
            }
            .into(),
        ));
        let h = &b.harmonic_state;
        actions.push((
            SemanticAction("harmonic-install"),
            if h["installed"] == true {
                "Verify or repair harmonic model"
            } else {
                "Install harmonic model (JIT-MPE)"
            }
            .into(),
        ));
        if h["installed"] == true {
            if let Some(src) = &b.location {
                actions.push(if h["libraries"][&src.library]["enabled"] == true {
                    (
                        SemanticAction("harmonic-disable"),
                        "Disable harmonic analysis for this library".into(),
                    )
                } else {
                    (
                        SemanticAction("harmonic-enable"),
                        "Enable harmonic analysis for this library".into(),
                    )
                });
            }
            if b.selected.is_some() {
                actions.push((
                    SemanticAction("inspect-harmony"),
                    "Show sample harmonic analysis".into(),
                ));
            }
            actions.push((
                SemanticAction("harmonic-refresh"),
                "Refresh harmony in all enabled libraries".into(),
            ));
            actions.push((
                SemanticAction("harmonic-remove"),
                "Remove harmonic model".into(),
            ));
        }
        if sem["installed"] == true {
            actions.push((SemanticAction("remove"), "Remove semantic model".into()));
        }
        if let Some(src) = &b.location {
            let st = &sem["libraries"][&src.library];
            let tags = &b.tag_state;
            let cfg = &tags["libraries"][&src.library];
            for (action, key, title) in [
                ("tags-files", "files", "Auto · whole files"),
                ("tags-hits", "hits", "Auto · detected hits"),
                (
                    "tags-experimental",
                    "experimental",
                    "Allow experimental predictions",
                ),
                (
                    "tags-acoustic",
                    "acoustic",
                    "Acoustic · measured properties",
                ),
            ] {
                actions.push((
                    SemanticAction(action),
                    format!("{}{title}", if cfg[key] == true { "✓ " } else { "" }),
                ));
            }
            actions.push((SemanticAction("tags-term"), "Edit custom auto tag…".into()));
            if b.selected.is_some() {
                actions.push((
                    SemanticAction("tags-review"),
                    "Review selected file tag…".into(),
                ));
            }
            actions.push((
                SemanticAction("tags-model"),
                "Publish Corpus classifications…".into(),
            ));
            if tags["status"] != "running"
                && b.indexing.tags == crate::projects::index_control::Mode::Enabled
            {
                actions.push((
                    SemanticAction("tags-refresh"),
                    "Refresh tags in all enabled libraries".into(),
                ));
            }
            actions.push((
                SemanticAction("tags-clear"),
                "Clear this library’s derived tags".into(),
            ));
            for (key, label) in [
                ("files", "Index whole files"),
                ("hits", "Index detected hits"),
            ] {
                actions.push((
                    SemanticAction(key),
                    format!(
                        "{}Semantic · {label}",
                        if st[key] == true { "✓ " } else { "" }
                    ),
                ));
            }
            actions.push((
                SemanticAction("query"),
                "Search by sound description…".into(),
            ));
            actions.push((
                SemanticAction("clear"),
                "Clear this library’s semantic index".into(),
            ));
        }
        if b.indexing.semantic == crate::projects::index_control::Mode::Enabled
            && sem["libraries"].as_object().is_some_and(|libraries| {
                libraries
                    .values()
                    .any(|v| v["errors"].as_u64().unwrap_or_default() > 0)
            })
        {
            actions.push((
                SemanticAction("retry"),
                "Retry failed CLAP files in all libraries".into(),
            ));
        }
        if sem["status"] == "installing" {
            actions.push((SemanticAction("cancel"), "Cancel model download".into()));
        }
        if b.location.is_some() {
            actions.push((LibraryMetadataSource, "Add metadata source…".into()));
            actions.push((LibraryRefresh, "Refresh library".into()));
            if b.location.as_ref().is_some_and(|s| s.path.is_empty()) {
                actions.push((LibraryLocate, "Locate folder…".into()));
                actions.push((LibraryRemove, "Remove from Libraries…".into()));
            }
            actions.push((ReplaceSongPool, "Replace song pool".into()));
            if b.track.is_some() || self.active_arrangement_track().is_some() {
                actions.push((ReplaceTrackPool, "Replace track pool".into()));
            }
        }
        actions.push((ClearLibraryPool, "Clear pool".into()));
        if let Some(id) = &b.track
            && let Some(i) = self.arrangement.tracks.iter().position(|t| &t.id == id)
        {
            actions.push((InheritSongPool, "Inherit song pool".into()));
            for source in RollSource::CHOICES {
                actions.push((
                    TrackRollSource(i, source),
                    format!(
                        "{}Roll source · {}",
                        if Some(source) == b.track_roll_source {
                            "✓ "
                        } else {
                            ""
                        },
                        source.label()
                    ),
                ));
            }
        }
        actions
    }
    pub(crate) fn library_track_target_label(&self, b: &Browser) -> String {
        let target = b
            .track
            .as_deref()
            .or_else(|| self.active_arrangement_track().map(|t| t.id.as_str()));
        target.and_then(|id| self.numbered_track(id)).map_or_else(
            || "Track pool".into(),
            |(index, t)| format!("Track {}: {}", audio_track_number(index), t.name),
        )
    }
}
impl StudioLayout {
    pub(crate) fn library_pool_button(panel: Rect, tab_height: f32) -> Rect {
        Rect::from_xywh(panel.right - 34., tab_height + 62., 26., 23.)
    }
    // Fixed header shared by both layouts. Only the entries / pool menu scroll.
    pub(super) const LIBRARY_ROWS_TOP: f32 = 150.;
    fn library_geometry(&self, b: &Browser) -> (usize, f32, f32) {
        let width = self.media_panel().map_or(176., |p| p.width());
        let grid = b.layout == LibraryLayout::Grid;
        let cols = if grid {
            ((width - 12.) / 135.).floor().max(1.) as usize
        } else {
            1
        };
        (
            cols,
            (width - 16.) / cols as f32,
            if grid { 94. } else { 42. },
        )
    }
    pub(crate) fn library_scroll_limit(&self, b: &Browser) -> f32 {
        let (cols, _, h) = self.library_geometry(b);
        let height = if b.processing_open && b.match_search.is_null() {
            (22 + automation_lanes(&b.plugin_draft).len()
                + b.missing_take_plugins.len()
                + usize::from(!b.missing_take_plugins.is_empty()) * 2
                + b.plugin_candidates.as_ref().map_or(0, Vec::len)
                + b.plugin_info["parameters"]
                    .as_object()
                    .map_or(0, |p| p.len())
                + b.plugin_draft["effects"].as_array().map_or(0, Vec::len)
                + b.plugin_info["selected_fx"]["info"]["parameters"]
                    .as_object()
                    .map_or(0, |params| params.len() + 3)
                + b.plugin_draft["notes"].as_array().map_or(0, Vec::len)
                + b.processing_state["result"]["outputs"]
                    .as_array()
                    .map_or(0, Vec::len)
                    * 5) as f32
                * 27.
        } else if b.corpus_open {
            (24 + b.corpus_state["result"].as_object().map_or(0, |o| {
                o.values()
                    .filter_map(|v| v.as_array())
                    .map(Vec::len)
                    .sum::<usize>()
            })) as f32
                * 27.
        } else if !b.match_search.is_null() {
            (18 + if b.match_selected.is_some() { 8 } else { 0 }
                + b.match_search["criteria"].as_array().map_or(0, Vec::len) * 2
                + b.match_search["results"].as_array().map_or(0, Vec::len)) as f32
                * 27.
        } else if !b.inspection.is_null() {
            (10 + self.inspection_rows(&b.inspection).len()) as f32 * 27.
        } else if b.inline_pool_menu() {
            (14 + usize::from(b.location.is_some()) * 19 + usize::from(b.track.is_some()) * 3)
                as f32
                * 27.
        } else {
            b.entries.len().div_ceil(cols) as f32 * h
        };
        (Self::LIBRARY_ROWS_TOP + height + 6. - self.media_panel().map_or(0., |r| r.bottom)).max(0.)
    }
    fn inspection_rows(&self, v: &serde_json::Value) -> Vec<String> {
        let mut out = vec![format!(
            "{} · {}",
            v["source"]
                .as_str()
                .unwrap_or("")
                .split('/')
                .next_back()
                .unwrap_or(""),
            v["status"].as_str().unwrap_or("")
        )];
        if !v["custom_range"].is_array() {
            for t in v["derived_tags"].as_array().into_iter().flatten() {
                let value = if t["confirmed"] == true {
                    "confirmed".into()
                } else if let Some(x) = t["value"].as_f64() {
                    if t["provider"] == "auto" {
                        format!("experimental · cosine {x:.3}")
                    } else {
                        format!(
                            "{x:.3} {}",
                            if t["term"].as_str().is_some_and(|s| s.contains('_')) {
                                "s"
                            } else {
                                "Hz"
                            }
                        )
                    }
                } else {
                    "classifier".into()
                };
                out.push(format!(
                    "{} · {} · {value}",
                    t["provider"].as_str().unwrap_or_default(),
                    t["term"].as_str().unwrap_or_default()
                ));
            }
        }
        if v["online"] == false {
            out.push("Offline · cached measurements".into())
        }
        if let Some(e) = v["error"].as_str() {
            out.push(e.into())
        }
        out.push(format!(
            "{}  {:.3}–{:.3} s",
            v["slice"].as_u64().map_or(
                if v["custom_range"].is_array() {
                    "Custom range".into()
                } else {
                    "Whole file".into()
                },
                |n| format!("Hit {}", n + 1)
            ),
            v["start"].as_f64().unwrap_or_default(),
            v["end"].as_f64().unwrap_or_default()
        ));
        let pitch = &v["families"]["pitch"];
        if !pitch.is_null() {
            out.push(
                match (
                    pitch["nearest_note"].as_str(),
                    pitch["nearest_midi_note"].as_i64(),
                    pitch["nearest_note_cents_offset"].as_f64(),
                    pitch["median_voiced_pitch_hz"].as_f64(),
                ) {
                    (Some(n), Some(m), Some(c), Some(hz)) => format!(
                        "Nearest note · {n} {:+}¢ ({hz:.1} Hz) · MIDI {m}",
                        c.round() as i32
                    ),
                    _ => "Nearest note · No reliable pitch".into(),
                },
            );
        }
        let key = &v["musical_estimate"];
        if !key.is_null() {
            out.push(format!(
                "Estimated key · {}",
                key["likely_musical_key"]
                    .as_str()
                    .or(key["reason"].as_str())
                    .unwrap_or("Unknown")
            ));
            out.push(format!(
                "Experimental score · {:.2}",
                key["likely_musical_key_confidence"]
                    .as_f64()
                    .unwrap_or_default()
            ));
        }
        let d = &v["detail"];
        if let Some(ch) = d["channel"].as_str() {
            out.push(format!(
                "{ch} ({}) · page {} of {}",
                d["unit"].as_str().unwrap_or(""),
                1 + d["page"].as_u64().unwrap_or(0),
                d["pages"]
            ));
            let n = d["request"]["component"].as_u64().unwrap_or(0) as usize;
            if let Some(stats) = d["page_statistics"].get(n).and_then(|v| v.as_array()) {
                for (k, val) in d["statistics_fields"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .zip(stats)
                {
                    out.push(format!(
                        "{}   {:.3}",
                        k.as_str().unwrap_or(""),
                        val.as_f64().unwrap_or(0.)
                    ))
                }
            }
        }
        for g in ["timing", "level", "pitch", "timbre"] {
            if let Some(m) = v["families"][g].as_object() {
                out.push(g.to_uppercase());
                for (k, val) in m {
                    if matches!(
                        k.as_str(),
                        "onset_seconds"
                            | "nearest_note"
                            | "nearest_midi_note"
                            | "nearest_note_cents_offset"
                    ) {
                        continue;
                    }
                    let label = match k.as_str() {
                        "peak_to_last_minus20db_seconds" => "Tail to −20 dB (s)".into(),
                        "time_to_peak_seconds" => "Time to peak (s)".into(),
                        _ => k.replace('_', " "),
                    };
                    if let Some(a) = val.as_array() {
                        out.push(label);
                        for (j, c) in a.chunks(4).enumerate() {
                            out.push(format!(
                                "{}   {}",
                                j * 4,
                                c.iter()
                                    .map(|x| format!("{:.3}", x.as_f64().unwrap_or_default()))
                                    .collect::<Vec<_>>()
                                    .join("  ")
                            ))
                        }
                    } else {
                        out.push(format!(
                            "{label}   {}",
                            val.as_f64()
                                .map_or("No reliable estimate".into(), |x| format!("{x:.3}"))
                        ))
                    }
                }
            }
        }
        out.push("Embedded metadata".into());
        if let Some(m) = v["metadata"]["audio_file_metadata"]["tags"].as_object() {
            for (k, x) in m {
                out.push(format!("{k}   {x}"))
            }
        } else {
            out.push("No tags available".into())
        }
        out
    }
    pub(crate) fn visible_editor_actions(&self, model: &Studio, browser: &Browser) -> Vec<String> {
        if !browser.editor || !browser.processing_open {
            return vec![];
        }
        self.library_widgets(model, browser)
            .into_iter()
            .filter_map(|(action, label, _)| {
                matches!(
                    action,
                    MenuAction::LaneMode(..)
                        | MenuAction::ProcessAction(..)
                        | MenuAction::ProcessView(..)
                )
                .then_some(label)
            })
            .collect()
    }
    pub(super) fn library_widgets(
        &self,
        m: &Studio,
        b: &Browser,
    ) -> Vec<(MenuAction, String, Rect)> {
        self.browser_actions(m, b, false)
    }
    pub(crate) fn browser_actions(
        &self,
        m: &Studio,
        b: &Browser,
        all: bool,
    ) -> Vec<(MenuAction, String, Rect)> {
        use MenuAction::*;
        let Some(p) = self
            .media_panel()
            .or_else(|| b.editor.then(|| self.editor_dock()).flatten())
        else {
            return vec![];
        };
        let w = p.width();
        let top = Self::media_tab_height(m);
        let mut out = vec![];
        let mut add = |a, t: String, x, y, width, height| {
            let r = Rect::from_xywh(x, y, width, height);
            if all || r.bottom > top && r.top < p.bottom - 6. {
                out.push((a, t, r))
            }
        };
        if b.processing_open && b.match_search.is_null() {
            add(
                ProcessView("back"),
                "‹ Back".into(),
                8.,
                top + 36.,
                60.,
                22.,
            );
            let source = |v: &serde_json::Value| {
                ["library", "asset", "region"]
                    .iter()
                    .find_map(|k| v[*k].as_str())
                    .unwrap_or("Choose a sound")
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .to_string()
            };
            add(
                MatchLabel,
                if b.source_label.is_empty() {
                    "Choose a sound".into()
                } else {
                    b.source_label.clone()
                },
                74.,
                top + 36.,
                w - 82.,
                22.,
            );
            let state = if b.processing_state["input"] == b.processing_input
                || (b.plugin_info["rendered_job"].is_string()
                    && b.plugin_info["rendered_job"] == b.processing_state["id"])
                || b.processing_state["status"] == "running"
                || b.processing_state["status"] == "cancelling"
            {
                &b.processing_state
            } else {
                &serde_json::Value::Null
            };
            let editing = m
                .metadata_input
                .as_ref()
                .filter(|(k, _, _)| k == "audio_job" || k.starts_with("plugin_"));
            add(
                MatchLabel,
                editing.map(|(_, _, s)| format!("{s}│")).unwrap_or_else(|| {
                    state["error"]
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| {
                            format!(
                                "{}  {}",
                                state["status"]
                                    .as_str()
                                    .unwrap_or("Preview before importing"),
                                state["progress_percent"]
                                    .as_u64()
                                    .map_or(String::new(), |p| format!("{p}%"))
                            )
                        })
                }),
                8.,
                top + 64.,
                w - 16.,
                22.,
            );
            let mut y = Self::LIBRARY_ROWS_TOP
                - if all {
                    0.
                } else {
                    b.scroll.min(self.library_scroll_limit(b))
                };
            let mut row = |a, t: String| {
                if y + 25. > Self::LIBRARY_ROWS_TOP {
                    if let LaneMode(index, current, _) = a {
                        let bw = ((w - 16.) / 5.).min(62.);
                        let left = w - 8. - bw * 3.;
                        add(PluginNotice, t, 8., y, left - 12., 25.);
                        for (i, (mode, label)) in
                            [("step", "Step"), ("linear", "Linear"), ("smooth", "Smooth")]
                                .into_iter()
                                .enumerate()
                        {
                            add(
                                LaneMode(index, mode, current == mode),
                                label.into(),
                                left + i as f32 * bw,
                                y,
                                bw - 2.,
                                25.,
                            );
                        }
                    } else {
                        add(a, t, 8., y, w - 16., 25.)
                    }
                }
                y += 27.;
            };
            if !b.missing_take_plugins.is_empty() {
                row(PluginNotice, "Missing plug-ins for re-rendering".into());
                for name in &b.missing_take_plugins {
                    row(PluginNotice, name.clone());
                }
                row(PluginNotice, "This take can still play.".into());
            }
            if state["previous_preview_id"].is_string() {
                row(
                    ProcessAction("previous", 0),
                    "Listen to previous plug-in take".into(),
                );
                if state["status"] != "ready" {
                    row(ProcessAction("stop", 0), "Stop audition".into());
                }
            }
            if state["status"] == "cancelling" {
                return out;
            }
            if state["status"] == "running" {
                row(ProcessAction("cancel", 0), "Cancel job".into());
                return out;
            }
            if let Some(plugins) = &b.plugin_candidates
                && (!all || editing.is_some_and(|(kind, _, _)| kind == "plugin_search"))
            {
                row(
                    ProcessAction("plugin_close", 0),
                    "‹ Back to Sample Editor".into(),
                );
                row(ProcessAction("plugin_search", 0), "Filter plug-ins…".into());
                for (i, k) in plugins.iter().enumerate() {
                    row(ProcessAction("plugin_pick", i), k.clone());
                }
                return out;
            }
            row(
                ProcessAction("plugins", 0),
                "Choose offline plug-in…".into(),
            );
            if let Some(outputs) = state["result"]["outputs"].as_array() {
                row(ProcessAction("stop", 0), "Stop audition".into());
                for (i, name) in outputs.iter().enumerate() {
                    let name = name.as_str().unwrap_or("");
                    row(ProcessAction("play", i), format!("Listen · {name}"));
                    row(
                        ProcessAction("import", i),
                        format!("Add to Project Media · {name}"),
                    );
                    row(
                        ProcessAction("place", i),
                        format!("Place at playhead · {name}"),
                    );
                    if m.selection.len() == 1 {
                        row(
                            ProcessAction("replace", i),
                            format!("Replace selected region · {name}"),
                        );
                        if state["result"]["events"].get(i).is_some() {
                            row(
                                ProcessAction("groove", i),
                                format!("Play groove with selected sample · {name}"),
                            );
                        }
                    }
                }
            }
            if b.processing_input["asset"].is_string() {
                row(
                    ProcessAction("plugin_saved", 0),
                    "Edit saved plug-in recipe…".into(),
                );
            }
            if state["result"]["recipe"].is_object() {
                row(
                    ProcessAction("plugin_revise", 0),
                    "Revise this plug-in take…".into(),
                );
            }
            let chain = if b.plugin_draft.is_object() {
                &b.plugin_draft
            } else {
                &state["result"]["recipe"]
            };
            for (i, stage) in std::iter::once(chain)
                .chain(chain["effects"].as_array().into_iter().flatten())
                .enumerate()
            {
                if let Some(name) = stage["plugin"].as_str() {
                    row(
                        ProcessAction("plugin_remove", i),
                        format!("Remove {}", name),
                    );
                }
            }
            if b.plugin_draft.is_object() {
                let q = &b.plugin_draft;
                row(
                    ProcessAction("plugin_render", 0),
                    format!(
                        "Render preview · {}",
                        b.plugin_info["name"].as_str().unwrap_or("plug-in")
                    ),
                );
                for (index, lane) in automation_lanes(q).iter().enumerate() {
                    let prefix = if lane.stage == 0 {
                        String::new()
                    } else {
                        format!("FX {} · ", lane.stage)
                    };
                    let suffix = if lane.mode == "mixed" {
                        " · Mixed"
                    } else {
                        ""
                    };
                    let current = match lane.mode {
                        "step" => "step",
                        "linear" => "linear",
                        "smooth" => "smooth",
                        _ => "mixed",
                    };
                    row(
                        LaneMode(index, current, false),
                        format!("{prefix}{}{suffix}", lane.parameter),
                    );
                }
                row(
                    ProcessAction("plugin_name", 0),
                    format!(
                        "Take name · {}",
                        q["render_name"].as_str().unwrap_or("Plug-in name")
                    ),
                );
                row(
                    ProcessAction("plugin_tempo", 0),
                    format!("Processing tempo · {} BPM", q["tempo"]),
                );
                row(
                    ProcessAction("plugin_tail", 0),
                    format!("Release tail · {} s", q["tail_seconds"]),
                );
                row(
                    ProcessAction("plugin_add_effect", 0),
                    "Add chain effect…".into(),
                );
                for (i, stage) in q["effects"].as_array().into_iter().flatten().enumerate() {
                    row(
                        ProcessAction("plugin_fx_open", i),
                        format!(
                            "{}. {}",
                            i + 1,
                            stage["plugin"].as_str().unwrap_or("Effect")
                        ),
                    );
                    let sel = &b.plugin_info["selected_fx"];
                    if sel["index"].as_u64() == Some(i as u64) {
                        if i > 0 {
                            row(
                                ProcessAction("plugin_fx_up", i),
                                "Move effect earlier".into(),
                            );
                        }

                        row(
                            ProcessAction("plugin_fx_auto", i),
                            "Edit effect automation…".into(),
                        );
                        for (j, (k, v)) in sel["info"]["parameters"]
                            .as_object()
                            .into_iter()
                            .flat_map(|p| p.iter())
                            .enumerate()
                        {
                            row(
                                ProcessAction("plugin_fx_param", j),
                                format!("{k} · {}", stage["parameters"].get(k).unwrap_or(v)),
                            );
                        }
                    }
                }
                if b.plugin_info["instrument"] == true {
                    for (i, n) in q["notes"].as_array().into_iter().flatten().enumerate() {
                        row(
                            ProcessAction("plugin_note", i),
                            format!(
                                "Note {} · {} · beat {} · {} beats",
                                i + 1,
                                n["pitch"],
                                n["start"],
                                n["duration"]
                            ),
                        );
                    }
                    row(ProcessAction("plugin_add", 0), "Add note…".into());
                }
                row(
                    ProcessAction("plugin_automation", 0),
                    "Edit automation points…".into(),
                );
                for (i, (k, v)) in b.plugin_info["parameters"]
                    .as_object()
                    .into_iter()
                    .flat_map(|x| x.iter())
                    .enumerate()
                {
                    row(
                        ProcessAction("plugin_param", i),
                        format!("{k} · {}", q["parameters"].get(k).unwrap_or(v)),
                    );
                }
            }
            if b.processing_input.is_null() {
                row(
                    ProcessView("input"),
                    "Choose a library or project sample…".into(),
                );
            } else {
                if b.processing_input["library"].is_string() {
                    row(ProcessView("analyze"), "Inspect file and hits".into());
                    row(ProcessView("matches"), "Find matches…".into());
                }
                if b.processing_input["asset"].is_string()
                    || b.processing_input["library"].is_string()
                    || b.processing_input["region"].is_string()
                {
                    row(ProcessView("listen"), "Audition source file".into());
                    if !state["result"]["outputs"].is_array()
                        && !state["previous_preview_id"].is_string()
                    {
                        row(ProcessAction("stop", 0), "Stop audition".into());
                    }
                }
                row(ProcessView("input"), "Choose source…".into());
                row(
                    ProcessView("other"),
                    format!("Second sound · {}", source(&b.processing_other)),
                );
                for (key, label) in [
                    ("hpss", "Separate harmonic / percussive"),
                    ("sines", "Separate sines / residual"),
                    ("transients", "Separate attack / body"),
                    ("nmf", "Find three recurring components"),
                    ("nmf_cross", "Rebuild rhythm with second sound"),
                    ("audio_transport", "Morph with second sound"),
                    ("nmf_filter", "Filter using second sound’s templates"),
                    ("nmf_morph", "Morph spectral templates"),
                    ("custom", "Custom processing request…"),
                ] {
                    row(ProcessAction(key, 0), label.into());
                }
            }
            return out;
        }
        if b.corpus_open {
            add(
                CorpusOpen(false),
                "‹ Libraries".into(),
                8.,
                top + 36.,
                85.,
                22.,
            );
            let state = &b.corpus_state;
            let r = &state["result"];
            let editing = m
                .metadata_input
                .as_ref()
                .filter(|(kind, _, _)| kind == "corpus");
            add(
                MatchLabel,
                editing
                    .map(|(_, q, s)| {
                        let v = serde_json::from_str(q).unwrap_or_default();
                        format!(
                            "{} · {s}│",
                            crate::projects::corpus::input(crate::projects::corpus::input_key(&v))
                                .0
                        )
                    })
                    .unwrap_or_else(|| {
                        state["error"]
                            .as_str()
                            .or(state["status"].as_str())
                            .unwrap_or("Choose a corpus operation")
                            .into()
                    }),
                8.,
                top + 65.,
                w - 16.,
                24.,
            );
            let mut y = Self::LIBRARY_ROWS_TOP
                - if all {
                    0.
                } else {
                    b.scroll.min(self.library_scroll_limit(b))
                };
            let mut item = |a, t: String| {
                if y + 25. > Self::LIBRARY_ROWS_TOP {
                    add(a, t, 8., y, w - 16., 25.)
                }
                y += 27.;
            };
            if state["status"] == "running" {
                item(CorpusAction("cancel"), "Cancel operation".into())
            }
            let mut i = 0;
            for key in ["datasets", "models"] {
                for v in r[key].as_array().into_iter().flatten() {
                    item(
                        CorpusChoose(i),
                        format!("Open · {}", v["name"].as_str().unwrap_or("")),
                    );
                    i += 1;
                }
            }
            for key in ["neighbors", "rows", "frames", "preview", "values"] {
                for v in r[key].as_array().into_iter().flatten() {
                    let t = if let Some(p) = v["identity"]["source"]["path"].as_str() {
                        format!(
                            "#{} · {} {}",
                            v["row"],
                            p.rsplit('/').next().unwrap_or(p),
                            v.get("distance")
                                .or(v.get("value"))
                                .map_or(String::new(), ToString::to_string)
                        )
                    } else {
                        v.to_string()
                    };
                    item(MatchLabel, t);
                }
            }
            for key in ["name", "rows", "total", "prediction"] {
                if let Some(v) = r.get(key).filter(|v| !v.is_array()) {
                    item(MatchLabel, format!("{key} · {v}"));
                }
            }
            for &(key, label) in crate::projects::corpus::ACTIONS {
                if b.corpus_dataset.is_none() && !matches!(key, "list" | "fit" | "hits" | "custom")
                {
                    continue;
                }
                if b.corpus_model.is_none()
                    && matches!(key, "model_rows" | "predict" | "delete_model")
                {
                    continue;
                }
                item(CorpusAction(key), label.into());
            }
            return out;
        }
        if !b.match_search.is_null() {
            let state = &b.match_search;
            let q = &state["query"];
            let text = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
            let edit = |key: &str, label: String| {
                m.metadata_input
                    .as_ref()
                    .filter(|(k, id, _)| k == "match" && id == key)
                    .map_or(label, |(_, _, s)| format!("{s}│"))
            };
            add(MatchBack, "‹ Back".into(), 8., top + 36., 49., 22.);
            add(
                MatchLabel,
                format!(
                    "{} {}",
                    state["reference"]["source"]["path"]
                        .as_str()
                        .or(q["source"].as_str())
                        .unwrap_or(if q["source"].is_null() && q["region"].is_null() {
                            "Sound description"
                        } else {
                            "Region source"
                        })
                        .split('/')
                        .next_back()
                        .unwrap_or(""),
                    state["reference"]["slice"]
                        .as_u64()
                        .map_or(String::new(), |i| format!("hit {}", i + 1))
                ),
                60.,
                top + 36.,
                w - 68.,
                22.,
            );
            for (i, s) in ["Similar", "Contrast", "Layer"].iter().enumerate() {
                add(
                    MatchPreset(i),
                    format!(
                        "{}{}",
                        if text(&q["preset"]) == s.to_lowercase() {
                            "✓ "
                        } else {
                            ""
                        },
                        s
                    ),
                    8. + i as f32 * (w - 16.) / 3.,
                    top + 62.,
                    (w - 16.) / 3. - 2.,
                    22.,
                )
            }
            for (i, s) in ["reference", "candidate", "together", "stop"]
                .iter()
                .enumerate()
            {
                add(
                    MatchPlay(s),
                    s.to_string(),
                    8. + i as f32 * (w - 16.) / 4.,
                    top + 88.,
                    (w - 16.) / 4. - 1.,
                    22.,
                )
            }
            let mut y = Self::LIBRARY_ROWS_TOP
                - if all {
                    0.
                } else {
                    b.scroll.min(self.library_scroll_limit(b))
                };
            let mut line = |a, t: String| {
                if y >= Self::LIBRARY_ROWS_TOP {
                    add(a, t, 8., y, w - 16., 24.)
                }
                y += 27.;
            };
            line(
                MatchLabel,
                format!(
                    "{} · {} matches",
                    state["error"]
                        .as_str()
                        .unwrap_or(state["status"].as_str().unwrap_or("")),
                    state["coverage"]["matched"].as_u64().unwrap_or(0)
                ),
            );
            let rhythm = matches!(
                text(&q["preset"]).as_str(),
                "similar_rhythm" | "interlocking_rhythm"
            );
            for (i, k, label) in [
                (3, "similar_rhythm", "Similar Rhythm"),
                (4, "interlocking_rhythm", "Interlocking Rhythm"),
            ] {
                line(
                    MatchPreset(i),
                    format!("{}{label}", if q["preset"] == k { "✓ " } else { "" }),
                );
            }
            line(
                MatchText("property_filter"),
                edit(
                    "property_filter",
                    format!(
                        "Tags / properties · {}",
                        q["property_filter"].as_str().unwrap_or("")
                    ),
                ),
            );
            if matches!(q["preset"].as_str(), Some("similar" | "layer")) {
                let sem = &q["semantic"];
                line(
                    MatchToggle("semantic"),
                    format!(
                        "{}Semantic matching",
                        if sem["enabled"] == true { "✓ " } else { "" }
                    ),
                );
                if sem["enabled"] == true {
                    line(
                        MatchText("strength"),
                        edit(
                            "strength",
                            format!(
                                "Semantic strength · {}%",
                                sem["strength"].as_u64().unwrap_or(50)
                            ),
                        ),
                    );
                    line(
                        MatchText("description"),
                        edit(
                            "description",
                            format!(
                                "Description · {}",
                                sem["description"].as_str().unwrap_or("")
                            ),
                        ),
                    );
                    let c = &state["coverage"];
                    if let Some(n) = c["indexed_files"].as_u64() {
                        line(
                            MatchLabel,
                            format!("{n} of {} files indexed", c["eligible_files"]),
                        );
                    }
                }
            }
            if q["preset"] == "layer" && q["criteria"].is_null() {
                for (key, label, default) in [
                    ("brightness", "Brightness", "brighter"),
                    ("decay", "Decay", "shorter"),
                ] {
                    line(
                        MatchToggle(key),
                        format!("{label} · {}", q[key].as_str().unwrap_or(default)),
                    );
                }
            }
            if q["all_libraries"] != true {
                line(
                    MatchToggle("all_libraries"),
                    "Search all approved libraries".into(),
                );
            }
            let grid = |v: &serde_json::Value| {
                v["steps"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(16)
                    .enumerate()
                    .map(|(i, x)| {
                        format!(
                            "{}{}",
                            if i % 4 == 0 { " " } else { "" },
                            match x.as_u64().unwrap_or(0) {
                                0..=15 => "·",
                                16..=40 => "▂",
                                41..=70 => "▄",
                                _ => "█",
                            }
                        )
                    })
                    .collect::<String>()
            };
            let timing = |v: &serde_json::Value| {
                format!(
                    "{:.2} BPM · {} · {} {:.3}s",
                    v["bpm"].as_f64().unwrap_or_default(),
                    text(&v["tempo_source"]),
                    if v["alignment"] == "corrected" {
                        "beat"
                    } else {
                        "inferred"
                    },
                    v["origin"].as_f64().unwrap_or_default()
                )
            };
            if rhythm {
                line(
                    MatchText("timing"),
                    edit(
                        "timing",
                        "Reference BPM and first beat (s) · blank resets".into(),
                    ),
                );
                let c = &state["coverage"];
                if !c.is_null() {
                    line(
                        MatchLabel,
                        format!(
                            "{} eligible · {} pending · {} skipped",
                            c["eligible_files"], c["pending_files"], c["skipped_files"]
                        ),
                    );
                    line(MatchLabel, text(&state["explanation"]).into());
                    line(MatchLabel, timing(&state["reference"]["rhythm"]));
                }
            }
            if let Some(results) = state["results"].as_array() {
                for (i, r) in results.iter().enumerate() {
                    let score = r["score"].as_f64().unwrap_or(0.);
                    let it = &r["interval"];
                    line(
                        MatchResult(i),
                        format!(
                            "{}{}{} · {:.0}%{}",
                            if b.match_selected == Some(i) {
                                "✓ "
                            } else {
                                ""
                            },
                            it["source"]["path"]
                                .as_str()
                                .unwrap_or("")
                                .split('/')
                                .next_back()
                                .unwrap_or(""),
                            it["slice"]
                                .as_u64()
                                .map_or(String::new(), |i| format!(" #{}", i + 1)),
                            score * 100.,
                            if r["audition_available"] == false {
                                " · offline"
                            } else {
                                ""
                            }
                        ),
                    );
                    if b.match_selected == Some(i) {
                        if let Some(s) = r["semantic_score"].as_f64() {
                            line(MatchLabel, format!("Semantic cosine · {s:.3}"));
                            if let Some(a) = r["acoustic_score"].as_f64() {
                                line(MatchLabel, format!("Acoustic score · {a:.3}"));
                            }
                        }
                        if rhythm {
                            line(MatchLabel, timing(&it["rhythm"]));
                            line(
                                MatchLabel,
                                format!("Bar 1 · Ref {}", grid(&state["reference"]["rhythm"])),
                            );
                            line(MatchLabel, format!("Bar 1 · Pick {}", grid(&it["rhythm"])));
                            line(MatchLabel, "Together plays at original speeds".into());
                            line(
                                MatchPlay("aligned"),
                                format!(
                                    "Together aligned · pitch {:+.2} st",
                                    r["pitch_change_semitones"].as_f64().unwrap_or(0.)
                                ),
                            );
                            line(
                                MatchText("candidate_timing"),
                                edit(
                                    "candidate_timing",
                                    "Candidate BPM and first beat (s) · blank resets".into(),
                                ),
                            );
                            continue;
                        }
                        if q["preset"] == "layer" && q["criteria"].is_null() {
                            for c in r["contributions"].as_array().into_iter().flatten() {
                                let bright = c["field"] == "mean_centroid_hz";
                                line(
                                    MatchLabel,
                                    format!(
                                        "{} {:.3} → {:.3} {} · {}",
                                        if bright { "Centroid" } else { "Decay" },
                                        c["reference"].as_f64().unwrap_or(0.),
                                        c["candidate"].as_f64().unwrap_or(0.),
                                        if bright { "Hz" } else { "s" },
                                        if c["met"] == true { "met" } else { "missed" }
                                    ),
                                );
                            }
                            continue;
                        }
                        let why = r["contributions"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|c| {
                                format!(
                                    "{} {:.2}",
                                    text(&c["field"]),
                                    c["preference_score"].as_f64().unwrap_or(0.)
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(" · ");
                        line(MatchLabel, why);
                    }
                }
            }
            if !rhythm {
                line(
                    MatchToggle("hits"),
                    format!(
                        "Candidates · {}",
                        if q["hits"]
                            .as_bool()
                            .unwrap_or(!q["slice"].is_null() || q["source_hit"] == true)
                        {
                            "Hits"
                        } else {
                            "Files"
                        }
                    ),
                );
            }
            for (k, label) in [
                ("slice", "Source hit index (0-based)"),
                ("scope", "Scope (folder, track ID, or song)"),
                ("k", "Result count"),
                ("radius", "Distance limit"),
                ("tag", "Embedded tag contains"),
                ("name", "Path contains"),
            ] {
                if rhythm && matches!(k, "slice" | "radius") {
                    continue;
                }
                line(
                    MatchText(k),
                    edit(
                        k,
                        format!(
                            "{label} · {}",
                            if k == "scope" && q["all_libraries"] == true {
                                "All approved libraries".into()
                            } else if k == "scope" && q[k].is_null() {
                                q["track"].as_str().map_or_else(
                                    || "Song pool".to_owned(),
                                    |t| format!("Track {t}"),
                                )
                            } else if q[k].is_null() {
                                "—".into()
                            } else {
                                q[k].as_str()
                                    .map(str::to_string)
                                    .unwrap_or_else(|| q[k].to_string())
                            }
                        ),
                    ),
                )
            }
            for (k, label) in [
                ("use_analysis", "Use audio analysis"),
                ("use_metadata", "Use embedded metadata"),
                ("use_names", "Use path hints"),
            ] {
                if rhythm && k == "use_analysis" {
                    continue;
                }
                line(
                    MatchToggle(k),
                    format!("{label} · {}", if q[k] == true { "On" } else { "Off" }),
                )
            }
            if let Some(rs) = state["criteria"].as_array() {
                for (i, r) in rs.iter().enumerate() {
                    line(
                        MatchCriteria(i, "direction"),
                        format!("{} · {}", text(&r["field"]), text(&r["direction"])),
                    );
                    line(
                        MatchCriteria(i, "edit"),
                        edit(
                            &format!("rule-{i}"),
                            format!(
                                "Edit rule · {} · weight {}",
                                if r["required"] == true {
                                    "required"
                                } else {
                                    "preferred"
                                },
                                r["weight"]
                            ),
                        ),
                    );
                }
            }
            if !rhythm {
                line(MatchAdd, edit("add", "Add criterion…".into()));
            }
            return out;
        }
        if !b.inspection.is_null() {
            for (i, (act, t)) in [
                (InspectBack, "‹ Back"),
                (InspectHit(None), "File"),
                (InspectStep(false), "‹ Hit"),
                (InspectStep(true), "Hit ›"),
            ]
            .into_iter()
            .enumerate()
            {
                add(
                    act,
                    t.into(),
                    8. + (w - 16.) * i as f32 / 4.,
                    top + 36.,
                    (w - 16.) / 4. - 2.,
                    22.,
                )
            }
            for (i, (act, t)) in [
                (InspectPlay(true), "Audition"),
                (InspectPlay(false), "Stop"),
                (InspectMatch, "Match…"),
            ]
            .into_iter()
            .enumerate()
            {
                add(
                    act,
                    t.into(),
                    8. + (w - 16.) * i as f32 / 3.,
                    top + 62.,
                    (w - 16.) / 3. - 2.,
                    22.,
                )
            }
            let v = &b.inspection;
            let d = &v["detail"];
            let req = &d["request"];
            let off = b.scroll;
            add(InspectGraph, String::new(), 8., top + 87., w - 16., 28.);
            let range = m
                .metadata_input
                .as_ref()
                .filter(|(k, _, _)| k == "inspection")
                .map(|(_, _, v)| format!("{v}│"))
                .unwrap_or_else(|| format!("Range (start end) · {}", v["custom_range"]));
            for (i, (key, label)) in [
                ("process", "Process this sound…".to_string()),
                (
                    "detector",
                    format!("Detector · {}", v["slice_set"]["detector"]),
                ),
                (
                    "sensitivity",
                    format!("Sensitivity · {}", v["slice_set"]["sensitivity"]),
                ),
                (
                    "curve",
                    format!("Curve · {}", req["channel"].as_str().unwrap_or("Choose")),
                ),
                (
                    "component",
                    format!("Component · {}", req["component"].as_u64().unwrap_or(0)),
                ),
                ("range", range),
                ("prev", "Previous curve page".into()),
                ("next", "Next curve page".into()),
                (
                    "cancel",
                    format!(
                        "{} · Cancel",
                        d["error"].as_str().or(d["status"].as_str()).unwrap_or("")
                    ),
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let y = Self::LIBRARY_ROWS_TOP + i as f32 * 27. - off;
                if y >= Self::LIBRARY_ROWS_TOP - 1. {
                    add(
                        if key == "process" {
                            ProcessView("inspect")
                        } else {
                            InspectDetail(key)
                        },
                        label,
                        8.,
                        y,
                        w - 16.,
                        24.,
                    )
                }
            }
            for (i, t) in self.inspection_rows(&b.inspection).into_iter().enumerate() {
                let y = Self::LIBRARY_ROWS_TOP + (9 + i) as f32 * 27. - b.scroll;
                if y >= Self::LIBRARY_ROWS_TOP - 1. {
                    add(MatchLabel, t, 8., y, w - 16., 24.)
                }
            }
            return out;
        }
        let speaker = Self::media_speaker_rect(p, false);
        let register_x = (speaker.left - 28.).min(80.);
        add(
            LibraryRegister,
            "+".into(),
            register_x,
            top + speaker.top,
            24.,
            24.,
        );
        add(
            StopListen,
            "Stop preview".into(),
            speaker.left,
            top + speaker.top,
            speaker.width(),
            speaker.height(),
        );
        for (grid, r) in Self::media_layout_buttons(p) {
            add(
                LibraryLayout(grid),
                String::new(),
                r.left,
                top + r.top,
                r.width(),
                r.height(),
            );
        }
        add(
            LibrarySearch,
            format!(
                "Search   {}{}",
                if b.query.is_empty() && !m.library_search_focused {
                    "Name, note:A4, bpm:170..174…"
                } else {
                    &b.query
                },
                if m.library_search_focused { "│" } else { "" }
            ),
            8.,
            top + 37.,
            w - 16.,
            22.,
        );
        if b.search_pending {
            add(
                MatchLabel,
                "Searching…".into(),
                8.,
                Self::LIBRARY_ROWS_TOP,
                w - 16.,
                23.,
            );
        }
        if let Some(e) = &b.search_error {
            add(
                MatchLabel,
                e.clone(),
                8.,
                Self::LIBRARY_ROWS_TOP,
                w - 16.,
                24.,
            );
            return out;
        }
        let track = b
            .track
            .as_ref()
            .and_then(|id| m.arrangement.tracks.iter().find(|t| &t.id == id));
        let target = m.library_track_target_label(b);
        let inherited = track.is_some() && b.pool["mode"] == "song";
        add(SongLibraries, "Song pool".into(), 8., top + 62., 64., 23.);
        add(
            LibraryTrackTarget,
            format!(
                "{target}{}",
                if inherited {
                    " · Inherited from Song"
                } else {
                    ""
                }
            ),
            76.,
            top + 62.,
            w - 114.,
            23.,
        );
        let r = Self::library_pool_button(p, top);
        add(
            LibraryPoolMenu,
            "…".into(),
            r.left,
            r.top,
            r.width(),
            r.height(),
        );
        if b.location.is_some() {
            add(LibraryBack, "‹".into(), 8., top + 88., 22., 23.);
        }
        let mut x = if b.location.is_some() { 34. } else { 8. };
        let n = b.breadcrumbs.len().max(1);
        let share = (w - x - 6.) / n as f32;
        for (i, (_, name)) in b.breadcrumbs.iter().enumerate() {
            let span = (name.chars().count() as f32 * 7. + 12.).min(share);
            add(LibraryBreadcrumb(i), name.clone(), x, top + 88., span, 23.);
            x += span;
        }
        let scroll = b.scroll.min(self.library_scroll_limit(b));
        let mut y = Self::LIBRARY_ROWS_TOP - scroll;
        if b.inline_pool_menu() {
            let actions = m.library_pool_actions(b);
            for (a, t) in actions {
                if y + 25. > Self::LIBRARY_ROWS_TOP {
                    add(a, t, 8., y, w - 16., 25.);
                }
                y += 27.;
            }
        } else {
            let (cols, col, h) = self.library_geometry(b);
            let first = (scroll / h).floor() as usize * cols;
            for (i, v) in b.entries.iter().enumerate().skip(first) {
                let x = 8. + (i % cols) as f32 * col;
                let y = y + (i / cols) as f32 * h;
                if y >= p.bottom - 6. {
                    break;
                }
                let folder = v.membership.is_some();
                let row = if folder {
                    OpenLibraryFolder(i)
                } else {
                    LibraryListen(i)
                };
                add(row, v.name.clone(), x, y, col - 4., h - 3.);
                if let Some(state) = v.membership {
                    add(
                        SetFolderIncluded(i),
                        match state {
                            "full" => "✓",
                            "partial" => "−",
                            _ => "",
                        }
                        .into(),
                        x + col - 29.,
                        y + 5.,
                        20.,
                        20.,
                    );
                } else {
                    #[cfg(any(target_os = "macos", windows))]
                    add(
                        LibrarySampleMenu(i),
                        "…".into(),
                        x + col - 34.,
                        y + 5.,
                        26.,
                        23.,
                    );
                    #[cfg(not(any(target_os = "macos", windows)))]
                    {
                        add(
                            LibraryEditor(i),
                            "Edit".into(),
                            x + col - 85.,
                            y + 3.,
                            40.,
                            18.,
                        );
                        add(
                            MatchFile(i),
                            "Match".into(),
                            x + col - 45.,
                            y + 3.,
                            40.,
                            18.,
                        );
                        add(
                            InspectFile(i),
                            "Inspect".into(),
                            x + col - 85.,
                            y + 22.,
                            40.,
                            17.,
                        );
                        add(
                            LibraryImport(i),
                            "Import".into(),
                            x + col - 45.,
                            y + 22.,
                            40.,
                            17.,
                        );
                    }
                }
            }
        }
        out
    }
    pub(super) fn draw_libraries(
        &self,
        ui: &Ink,
        m: &Studio,
        b: &Browser,
        auditioning: bool,
        hovered: Option<Control>,
    ) {
        use MenuAction::*;
        let Some(p) = self.media_panel() else { return };
        let top = Self::media_tab_height(m);
        ui.canvas.save();
        ui.canvas.clip_rect(
            Rect::from_ltrb(0., top, p.right, p.bottom - 6.),
            None,
            false,
        );
        ui.fill(p, SURFACE);
        Self::draw_media_title(
            ui,
            if b.processing_open && b.match_search.is_null() {
                "Sample Editor"
            } else if b.corpus_open {
                "Corpus tools"
            } else if b.match_search.is_null() && !b.inspection.is_null() {
                "Sample inspection"
            } else if b.match_search.is_null() {
                "Libraries"
            } else {
                "Library matches"
            },
            top,
            if b.inspection.is_null() && !b.corpus_open && !b.processing_open {
                (Self::media_speaker_rect(p, false).left - 28.).min(80.)
            } else {
                p.right - 8.
            },
        );
        let grid = b.layout == crate::projects::library::LibraryLayout::Grid;
        let mut tip = None;
        for (a, label, r) in self.library_widgets(m, b) {
            let header = matches!(
                a,
                ProcessView("back")
                    | CorpusOpen(false)
                    | InspectGraph
                    | InspectBack
                    | InspectHit(_)
                    | InspectStep(_)
                    | InspectPlay(_)
                    | InspectMatch
                    | MatchBack
                    | MatchLabel
                    | MatchPreset(_)
                    | MatchPlay(_)
                    | LibraryRegister
                    | LibraryLayout(_)
                    | LibrarySearch
                    | StopListen
                    | SongLibraries
                    | LibraryTrackTarget
                    | LibraryPoolMenu
                    | LibraryBack
                    | LibraryBreadcrumb(_)
            );
            ui.canvas.save();
            if !header {
                ui.canvas.clip_rect(
                    Rect::from_ltrb(0., Self::LIBRARY_ROWS_TOP, p.right, p.bottom),
                    None,
                    false,
                );
            }
            match a {
                LaneMode(_, _, selected) => {
                    ui.round(r, if selected { TEXT } else { AUDIO }, 4.);
                    ui.clipped_text(
                        &label,
                        Rect::from_ltrb(r.left + 5., r.top, r.right, r.bottom),
                        r.center_y() + 4.,
                        11.,
                        if selected { CANVAS } else { TEXT },
                        selected,
                    );
                }
                PluginNotice => {
                    ui.clipped_text(&label, r, r.center_y() + 4., 12., TEXT, false);
                }
                InspectGraph => {
                    ui.round(r, LINE, 3.);
                    let v = &b.inspection;
                    let curve = v["detail"]["values"].as_array();
                    if let Some(vals) = curve.or_else(|| v["waveform"].as_array()) {
                        let n = v["detail"]["request"]["component"].as_u64().unwrap_or(0) as usize;
                        let points = vals
                            .iter()
                            .map(|x| {
                                x.as_f64()
                                    .or_else(|| x.get(n)?.as_f64())
                                    .or_else(|| x["hz"].get(n)?.as_f64())
                            })
                            .collect::<Vec<_>>();
                        let lo = points.iter().flatten().copied().fold(0., f64::min);
                        let hi = points.iter().flatten().copied().fold(lo + 1e-6, f64::max);
                        for (i, x) in points.iter().enumerate() {
                            if let Some(x) = x {
                                let h = ((x - lo) / (hi - lo)) as f32 * r.height();
                                ui.round(
                                    Rect::from_xywh(
                                        r.left + i as f32 * r.width() / points.len() as f32,
                                        r.bottom - h,
                                        (r.width() / points.len() as f32).max(1.),
                                        h,
                                    ),
                                    AUDIO,
                                    0.,
                                )
                            }
                        }
                        if curve.is_none() {
                            let a = v["start"].as_f64().unwrap_or(0.);
                            let dur = v["end"].as_f64().unwrap_or(0.) - a;
                            if v["slice_set"]["detector"] != "onset" {
                                for onset in v["default_bounds"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter_map(|n| n.as_f64())
                                {
                                    let x = (onset - a) / dur;
                                    if (0.0..1.0).contains(&x) {
                                        ui.round(
                                            Rect::from_xywh(
                                                r.left + x as f32 * r.width(),
                                                r.bottom - 5.,
                                                1.,
                                                5.,
                                            ),
                                            TEXT,
                                            0.,
                                        )
                                    }
                                }
                            }
                            if let Some(t) = v["source_offset"].as_f64() {
                                let x = (t - a) / dur;
                                if (0.0..1.0).contains(&x) {
                                    ui.round(
                                        Rect::from_xywh(
                                            r.left + x as f32 * r.width(),
                                            r.top,
                                            2.,
                                            r.height(),
                                        ),
                                        TEXT,
                                        0.,
                                    )
                                }
                            }
                            for bounds in v["bounds"].as_array().into_iter().flatten() {
                                let x = (bounds[0].as_f64().unwrap_or(0.) - a) / dur;
                                if (0.0..1.0).contains(&x) {
                                    ui.round(
                                        Rect::from_xywh(
                                            r.left + x as f32 * r.width(),
                                            r.top,
                                            1.,
                                            r.height(),
                                        ),
                                        QUIET,
                                        0.,
                                    )
                                }
                            }
                        }
                    }
                }
                StopListen => Self::draw_speaker_button(ui, r, auditioning),
                LibraryLayout(g) => Self::draw_media_layout_button(ui, r, g, grid),
                OpenLibraryFolder(i) | LibraryListen(i) => {
                    let active = b.selected.as_ref() == Some(&b.entries[i].source);
                    if active {
                        ui.round(r, LINE, 4.);
                    }
                    let icon = Rect::from_xywh(
                        r.left + 3.,
                        r.top + 2.,
                        if grid { r.width() - 6. } else { 36. },
                        if grid { 51. } else { 35. },
                    );
                    ui.round(icon, AUDIO, 6.);
                    if matches!(a, OpenLibraryFolder(_)) {
                        let c = icon.center();
                        ui.round(Rect::from_xywh(c.x - 9., c.y - 6., 8., 5.), QUIET, 1.);
                        ui.round(Rect::from_xywh(c.x - 9., c.y - 3., 18., 11.), QUIET, 2.);
                    } else {
                        Self::draw_audio_glyph(ui, icon, grid);
                    }
                    let amber = Color::from_rgb(238, 184, 95);
                    let offline = b.entries[i].library_offline;
                    let progress = b.entries[i].folder_progress.as_ref();
                    if let Some(state) = progress.map(|p| p.state).or(offline.then_some("offline"))
                    {
                        let c = icon.center();
                        let (x, y) = (c.x + 8., c.y + 7.);
                        let color = match state {
                            "complete" => Color::from_rgb(142, 206, 172),
                            "warning" | "offline" => amber,
                            _ => TEXT,
                        };
                        ui.canvas.draw_circle((x, y), 6.5, &Ink::paint(AUDIO));
                        let mut pen = Ink::paint(color);
                        pen.set_style(fframes_skia_renderer::skia_safe::PaintStyle::Stroke)
                            .set_stroke_width(1.4);
                        let line = |a: f32, b: f32, c: f32, d: f32| {
                            ui.canvas.draw_line((x + a, y + b), (x + c, y + d), &pen);
                        };
                        match state {
                            "working" => {
                                static START: std::sync::OnceLock<std::time::Instant> =
                                    std::sync::OnceLock::new();
                                let phase = START
                                    .get_or_init(std::time::Instant::now)
                                    .elapsed()
                                    .as_secs_f32()
                                    * 300.;
                                ui.canvas.draw_arc(
                                    Rect::from_xywh(x - 4.5, y - 4.5, 9., 9.),
                                    phase % 360.,
                                    255.,
                                    false,
                                    &pen,
                                );
                            }
                            "complete" => {
                                line(-4., 0., -1., 3.);
                                line(-1., 3., 4., -3.);
                            }
                            "warning" | "offline" => {
                                line(0., -5., 5., 4.);
                                line(5., 4., -5., 4.);
                                line(-5., 4., 0., -5.);
                                line(0., -1.5, 0., 1.);
                                line(0., 2., 0., 2.8);
                            }
                            _ => {
                                ui.canvas.draw_circle((x, y), 4.5, &pen);
                                line(0., -3., 0., 0.);
                                line(0., 0., 2.5, 1.5);
                            }
                        }
                        if hovered == Some(Control::ProjectAction(a)) {
                            tip = progress.map(|v| (r, v));
                        }
                    }
                    let x = if grid { r.left + 4. } else { icon.right + 6. };
                    ui.clipped_text(
                        &label,
                        Rect::from_ltrb(
                            x,
                            r.top,
                            r.right
                                - if grid {
                                    3.
                                } else if matches!(a, OpenLibraryFolder(_)) {
                                    27.
                                } else {
                                    52.
                                },
                            r.bottom,
                        ),
                        r.top + if grid { 72. } else { 22. },
                        12.,
                        TEXT,
                        false,
                    );
                    ui.clipped_text(
                        &b.entries[i].metadata_summary,
                        Rect::from_ltrb(x, r.top, r.right - 3., r.bottom),
                        r.bottom - 3.,
                        10.,
                        if offline { amber } else { QUIET },
                        false,
                    );
                }
                SetFolderIncluded(_) => {
                    ui.round(r, QUIET, 3.);
                    ui.round(
                        Rect::from_ltrb(r.left + 1., r.top + 1., r.right - 1., r.bottom - 1.),
                        if label.is_empty() { CANVAS } else { LINE },
                        2.,
                    );
                    ui.clipped_text(
                        &label,
                        Rect::from_ltrb(r.left + 4., r.top, r.right, r.bottom),
                        r.center_y() + 4.,
                        13.,
                        TEXT,
                        true,
                    );
                }
                _ => {
                    let active = match a {
                        SongLibraries => b.track.is_none(),
                        LibraryTrackTarget => b.track.is_some(),
                        LibraryPoolMenu => b.pool_menu,
                        _ => false,
                    };
                    ui.round(
                        r,
                        if active {
                            LINE
                        } else if matches!(a, LibrarySearch) {
                            CANVAS
                        } else {
                            AUDIO
                        },
                        4.,
                    );
                    ui.clipped_text(
                        &label,
                        Rect::from_ltrb(r.left + 4., r.top, r.right - 2., r.bottom),
                        r.center_y() + 4.,
                        12.,
                        TEXT,
                        false,
                    );
                }
            }
            ui.canvas.restore();
        }
        if !b.processing_open
            && !b.corpus_open
            && b.match_search.is_null()
            && b.inspection.is_null()
            && !b.inline_pool_menu()
            && b.entries.is_empty()
        {
            ui.text(
                if !b.query.is_empty() {
                    "No matches"
                } else if b.location.is_none() {
                    "Register a library with +"
                } else {
                    "Folder is empty"
                },
                10.,
                Self::LIBRARY_ROWS_TOP + 19.,
                12.,
                QUIET,
                false,
            );
        }
        if let Some((r, v)) = tip {
            let label = match v.state {
                "working" => "Working",
                "complete" => "Complete",
                "warning" => "Warning",
                _ => "Queued",
            };
            let line1 = v.semantic.as_ref().map_or_else(
                || format!("{label} · {} audio files · {} pending", v.total, v.pending),
                |s| format!("{label} · {}", s.label()),
            );
            let line1 = if let Some(d) = &v.harmonic {
                format!(
                    "Harmony {}/{} · {} failed · {line1}",
                    d.ready, d.total, d.failed
                )
            } else {
                line1
            };
            let line1 = if let Some(d) = &v.derived {
                format!("Tags {}/{} · {line1}", d.ready, d.total)
            } else {
                line1
            };
            let line2 = format!(
                "Analysis {}/{} · Metadata {}/{} · {} failed",
                v.analyzed, v.total, v.metadata, v.total, v.failed
            );
            let (line1, line2) = if v.state == "offline" {
                (
                    "Folder unavailable at its saved location".into(),
                    "Open library → … → Manage library → Locate folder…".into(),
                )
            } else {
                (line1, line2)
            };
            let font = ui.font.with_size(11.).unwrap();
            let width = (font
                .measure_str(&line1, None)
                .0
                .max(font.measure_str(&line2, None).0)
                + 16.)
                .min(p.width() - 8.);
            let x = r.left.min(p.right - width - 4.).max(4.);
            let y = if r.bottom + 43. < p.bottom {
                r.bottom
            } else {
                r.top - 38.
            };
            let rect = Rect::from_xywh(x, y, width, 38.);
            ui.round(rect, TEXT, 6.);
            ui.clipped_text(
                &line1,
                rect.with_inset((7., 0.)),
                y + 15.,
                11.,
                SURFACE,
                false,
            );
            ui.clipped_text(
                &line2,
                rect.with_inset((7., 0.)),
                y + 30.,
                11.,
                SURFACE,
                false,
            );
        }
        ui.canvas.restore();
    }
}
