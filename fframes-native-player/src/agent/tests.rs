use super::*;
use serde_json::json;
fn song() -> SampleArrangement {
    serde_json::from_value(json!({"tracks":[{"id":"d","name":"Drums","regions":[{"id":"s","sample":"snare","start":1.0,"duration":0.4,"mix":{"gain_db":-5.0}}]},{"id":"k","name":"Kick","regions":[{"id":"k1","sample":"kick","start":0.0,"duration":0.2}]}]})).unwrap()
}
#[test]
fn capture_and_edit_preserve_stable_targets() {
    let s = song();
    let selected = ["s".into()].into();
    let first = References::capture(
        "@A1 @selected @cycle",
        &s,
        &selected,
        Some(json!({"start_seconds":2})),
        None,
    )
    .unwrap();
    let mut swapped = s.clone();
    swapped.tracks.reverse();
    let second = References::capture(
        "@A1 @selected @cycle",
        &swapped,
        &["k1".into()].into(),
        None,
        Some(("@A1 @selected @cycle", &first)),
    )
    .unwrap();
    assert_eq!(second.tracks["@a1"], "d");
    assert_eq!(second.selected, selected);
    assert_eq!(second.cycle, first.cycle);
    assert!(References::capture("@A0", &s, &selected, None, None).is_err());
    assert!(References::capture("@cycle", &s, &selected, None, None).is_err());
}
#[test]
fn draft_reads_its_writes_and_refuses_stale_or_locked_targets() {
    let s = song();
    let mut d = Draft::new(s.clone(), 5., false);
    let a = json!({"regions":["s"],"db":-2});
    d.call("adjust_region_gain", &a).unwrap();
    d.call(
        "set_region_property",
        &json!({"regions":["s"],"property":"pan","value":0.2}),
    )
    .unwrap();
    assert_eq!(
        d.call("list_regions", &json!({"regions":["s"]})).unwrap()[0]["region"]["mix"]["gain_db"],
        -7.
    );
    assert_eq!(d.changes(&s).unwrap().len(), 1);
    let mut stale = s.clone();
    stale.tracks[0].state.locked = true;
    assert!(d.changes(&stale).is_err());
    let mut d = Draft::new(stale, 5., false);
    assert!(d.call("adjust_region_gain", &a).is_err());
    assert!(d.changes(&s).is_err());
    let mut d = Draft::new(s.clone(), 5., true);
    assert_eq!(
        d.catalog()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>(),
        [
            "analyze_mix",
            "analyze_energy_map",
            "listen_to_mix",
            "analyze_rhythm_grid",
            "get_song",
            "list_regions",
            "search_regions_by_sample_name",
            "list_library_folders",
            "get_library_pool",
            "search_library_samples",
            "list_project_assets",
            "get_project_asset_analysis",
            "get_project_asset_metadata",
            "get_library_analysis_capabilities",
            "analyze_harmony",
            "get_library_sample_analysis",
            "get_library_sample_metadata",
            "list_libraries",
            "get_library_browser",
            "get_track_roll_source",
            "get_region_properties",
            "get_session_state",
            "get_visible_arrangement",
            "get_track_string_info",
            "list_lanes",
            "get_agent_activity",
            "list_agent_turn_regions",
            "get_roll_analysis",
            "get_semantic_library",
            "detect_metadata_sources",
            "find_library_matches",
            "get_library_matches",
            "cancel_library_matches",
            "inspect_library_sample_detail",
            "get_audio_processing",
            "get_corpus_job",
            "list_audio_plugins",
            "inspect_audio_plugin",
            "get_plugin_clip",
            "find_compatible_sounds",
        ]
    );
    assert!(d.call("adjust_region_gain", &a).is_err());
    assert!(d.changes(&s).unwrap().is_empty());
}
#[test]
fn interrupted_project_never_resumes_queued_edits_automatically() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("chat.json");
    let mut chat = Chat::open(path.clone()).unwrap();
    for _ in 0..2 {
        chat.enqueue(
            "hello".into(),
            "codex".into(),
            "".into(),
            false,
            References::default(),
        )
        .unwrap();
    }
    chat.history.turns[0].status = "running".into();
    chat.save().unwrap();
    let h = Chat::open(path).unwrap().history;
    assert!(h.paused);
    assert_eq!(h.turns[0].status, "interrupted");
    assert_eq!(h.turns[1].status, "queued");
}

#[test]
fn only_matching_unpaused_queue_continues_across_successful_reload() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("AgentChat.json");
    let mut chat = Chat::open(path.clone()).unwrap();
    for _ in 0..2 {
        chat.enqueue(
            "hello".into(),
            "codex".into(),
            "".into(),
            false,
            References::default(),
        )
        .unwrap();
    }
    let id = chat.history.turns[1].id.clone();
    chat.history.turns[0].status = "complete".into();
    chat.save().unwrap();
    let paused = |handoff| {
        Chat::open_after_reload(path.clone(), handoff)
            .unwrap()
            .history
            .paused
    };
    assert!(!paused(Some(&id)));
    assert!(paused(Some("another-turn")));
    assert!(paused(None));
    chat.history.paused = true;
    chat.save().unwrap();
    assert!(paused(Some(&id)));
    chat.history.paused = false;
    chat.history.turns[0].status = "running".into();
    chat.save().unwrap();
    assert!(paused(Some(&id)));
}

#[test]
fn plans_see_the_actual_edit_schemas_without_exposing_write_tools() {
    let song = song();
    let edit = Draft::new(song.clone(), 5., false);
    let mut plan = Draft::new(song.clone(), 5., true);
    let schemas = Draft::edit_catalog();
    assert_eq!(schemas, edit.catalog());
    let readable = plan.catalog();
    for schema in schemas.iter().filter(|schema| !readable.contains(schema)) {
        let name = schema["name"].as_str().unwrap();
        assert_eq!(
            plan.call(
                name,
                &json!({"regions":["s"],"db":-3,"property":"pan","value":0.5})
            )
            .unwrap_err(),
            "Plan is read-only"
        );
    }
    assert_eq!(
        serde_json::to_value(&song).unwrap(),
        serde_json::to_value(&plan.song).unwrap()
    );
    assert!(plan.changes(&song).unwrap().is_empty());
}

#[test]
fn copied_bars_clip_source_offsets_and_preserve_originals() {
    let mut s = song();
    s.music = Some(Default::default());
    // Bar 2 is [2, 4). Clip one second from the front and two from the back.
    for (i, t) in s.tracks.iter_mut().enumerate() {
        let r = &mut t.regions[0];
        r.start = 1.;
        r.duration = 5.;
        r.mix.offset = 0.5;
        r.mix.rate = 2.;
        r.mix.reverse = i == 1;
    }
    let args = json!({"first_bar":2,"last_bar_inclusive":2});
    let mut d = Draft::new(s.clone(), 6., false);
    d.call("copy_time_range", &args).unwrap();
    assert!(d.affected.is_empty());
    d.call("paste_time_range", &json!({"destination_seconds":6.}))
        .unwrap();
    assert_eq!(d.duration, 8.);
    assert_eq!(d.changes(&s).unwrap().len(), 2);
    for (i, t) in d.song.tracks.iter().enumerate() {
        assert_eq!(
            serde_json::to_value(&t.regions[0]).unwrap(),
            serde_json::to_value(&s.tracks[i].regions[0]).unwrap()
        );
        let copy = &t.regions[1];
        assert_ne!(copy.id, t.regions[0].id);
        assert_eq!((copy.start, copy.duration), (6., 2.));
        assert_eq!(copy.mix.offset, if i == 0 { 2.5 } else { 4.5 });
    }
    s.tracks[1].state.locked = true;
    let mut d = Draft::new(s.clone(), 6., false);
    d.call(
        "copy_time_range",
        &json!({"start_seconds":2.,"end_seconds":4.}),
    )
    .unwrap();
    assert!(
        d.call("paste_time_range", &json!({"destination_bar":4}))
            .is_err()
    );
    assert_eq!(
        serde_json::to_value(d.song).unwrap(),
        serde_json::to_value(s).unwrap()
    );
}

#[test]
fn exact_seconds_copy_needs_no_grid_and_can_be_pasted_twice() {
    let song = song();
    assert!(song.music.is_none());
    let mut d = Draft::new(song.clone(), 2., false);
    d.call(
        "copy_time_range",
        &json!({"start_seconds":1.0125,"end_seconds":1.6}),
    )
    .unwrap();
    assert!(d.changes(&song).unwrap().is_empty());
    for at in [1.5, 2.75] {
        d.call("paste_time_range", &json!({"destination_seconds":at}))
            .unwrap();
    }
    let regions = &d.song.tracks[0].regions;
    assert_eq!((regions[1].start, regions[2].start), (1.5, 2.75));
    assert_ne!(regions[1].id, regions[2].id);
    assert!((regions[1].mix.offset - 0.0125).abs() < 1e-6);
    assert!((d.duration - (2.75 + 1.6 - 1.0125)).abs() < 1e-10);
}

#[test]
fn selected_regions_keep_whole_edges_and_tracks_are_an_atomic_structural_edit() {
    let original = song();
    let mut d = Draft::new(original.clone(), 5., false);
    d.cycle = Some(0.2..1.1);
    d.call("select_regions_in_cycle", &json!({})).unwrap();
    assert_eq!(d.selected, std::collections::BTreeSet::from(["s".into()]));
    d.call("copy_selected_regions", &json!({})).unwrap();
    d.call("paste_time_range", &json!({"destination_seconds":3.}))
        .unwrap();
    let copy = &d.song.tracks[0].regions[1];
    assert_eq!((copy.start, copy.duration, copy.mix.offset), (3., 0.4, 0.));
    let mut d = Draft::new(original.clone(), 5., false);
    for bad in [
        json!({"count":2,"names":["only"]}),
        json!({"count":2,"names":["ok"," "]}),
        json!({"count":1,"name":"duplicate","names":["x"]}),
    ] {
        let mut d = Draft::new(original.clone(), 5., false);
        assert!(d.call("add_audio_tracks", &bad).is_err());
        assert_eq!(d.song.tracks.len(), original.tracks.len());
    }
    let mut named = Draft::new(original.clone(), 5., false);
    let created = named
        .call(
            "add_audio_tracks",
            &json!({"count":2,"names":["鼓","Bass"]}),
        )
        .unwrap();
    assert_eq!(named.song.tracks[2].name, "鼓");
    assert_eq!(named.song.tracks[3].name, "Bass");
    assert_eq!(created["created_track_ids"][1], named.song.tracks[3].id);
    d.call("add_audio_tracks", &json!({"count":2})).unwrap();
    assert!(d.structural_edit && d.changes(&original).unwrap().is_empty());
    assert_eq!(d.song.tracks[3].name, "Audio 4");
    assert!(d.changes(&d.song).is_err());
}

#[test]
fn arrangement_sections_and_existing_track_names_round_trip_in_draft() {
    let mut s = song();
    s.music = Some(fframes::MusicalGrid::default());
    let mut d = Draft::new(s.clone(), 32., false);
    let created = d
        .call(
            "create_arrangement_section",
            &json!({"name":"Drop","start_bar":3}),
        )
        .unwrap();
    d.call("rename_track", &json!({"track_id":"k","name":"Main Kick"}))
        .unwrap();
    let read = d.call("get_song", &json!({})).unwrap();
    assert_eq!(read["sections"][0]["start"], 0.);
    assert_eq!(read["sections"][1]["id"], created["section_id"]);
    assert_eq!(read["sections"][1]["start"], 2. * s.music.unwrap().bar());
    assert_eq!(read["tracks"][1]["name"], "Main Kick");
    assert!(d.changes(&s).is_ok());
    assert!(
        d.call(
            "create_arrangement_section",
            &json!({"name":"Duplicate","start_bar":3})
        )
        .is_err()
    );
    assert!(d.changes(&s).is_err());
}

#[test]
fn batched_section_writes_are_atomic_and_region_reads_preserve_pages() {
    let mut s = song();
    s.music = Some(fframes::MusicalGrid::default());
    for plan in [true, false] {
        let mut d = Draft::new(s.clone(), 32., plan);
        let pages = d
            .call(
                "list_regions",
                &json!({"requests":[{"track":"k"},{"track":"k","offset":100}]}),
            )
            .unwrap();
        assert_eq!(
            pages["results"][0],
            d.call("list_regions", &json!({"track":"k"})).unwrap()
        );
        assert_eq!(pages["results"][1], json!([]));
        let good = json!({"requests":[{"name":"Intro","start_seconds":0.},{"name":"Verse","start_seconds":4.}]});
        let mut bad = good.clone();
        bad["requests"][1]["start_seconds"] = json!(99.);
        assert!(d.call("create_arrangement_section", &bad).is_err());
        assert!(d.song.sections.is_empty() && !d.structural_edit);
        let wrote = d.call("create_arrangement_section", &good);
        if plan {
            assert!(wrote.is_err() && d.song.sections.is_empty());
        } else {
            assert_eq!(
                wrote.unwrap()["results"][1]["section_id"],
                d.song.sections[1].id
            );
            assert_eq!(d.song.sections.len(), 2);
            d.changes(&s).unwrap();
        }
    }
}

#[test]
fn rejected_section_can_be_retried_after_extending_song() {
    let mut s = song();
    s.music = Some(fframes::MusicalGrid {
        bpm: 172.,
        ..Default::default()
    });
    let mut d = Draft::new(s.clone(), 32., false);
    let create = |d: &mut Draft, name: &str, bar: u32| {
        d.call(
            "create_arrangement_section",
            &json!({"name":name,"start_bar":bar}),
        )
    };
    create(&mut d, "Intro", 1).unwrap();
    create(&mut d, "Drop", 17).unwrap();
    assert!(create(&mut d, "Break", 33).is_err());
    assert!(d.changes(&s).is_err());
    d.call(
        "copy_time_range",
        &json!({"first_bar":1,"last_bar_inclusive":1}),
    )
    .unwrap();
    d.call("paste_time_range", &json!({"destination_bar":112}))
        .unwrap();
    assert!((d.duration - 112. * s.music.unwrap().bar()).abs() < 1e-8);
    for (name, bar) in [
        ("Break", 33),
        ("Drop II", 65),
        ("Final drop", 89),
        ("Outro", 105),
    ] {
        create(&mut d, name, bar).unwrap();
    }
    assert_eq!(d.song.sections.len(), 6);
    assert!(d.changes(&s).is_ok());
    assert!(d.changes(&d.song).is_err());
}

#[test]
fn tool_citations_keep_duplicate_names_and_asset_origins_distinct() {
    let mut d = Draft::new(song(), 5., false);
    let mut r = json!({"results":[{"library":"a","path":"Kits/Kick.wav"},{"library":"b","path":"Kits/Kick.wav"}]});
    d.cite_result("search_library_samples", &mut r);
    let token = |v: &Value| {
        v["citation"]
            .as_str()
            .unwrap()
            .trim_start_matches("{{ref:")
            .trim_end_matches("}}")
            .to_owned()
    };
    let k = token(&r["results"][0]);
    let j = token(&r["results"][1]);
    assert_ne!(k, j);
    assert_eq!((&*k, &*j), ("t1s1", "t1s2"));
    assert_eq!(d.citations[&k].label, d.citations[&j].label);
    assert_eq!(d.citations[&j].source.as_ref().unwrap().library, "b");
    let mut asset = json!({"asset_id":"asset-b","name":"Kit Kick","origin":{"library":"b","path":"Kits/Kick.wav"}});
    d.cite_result("import_library_sample", &mut asset);
    assert_eq!(
        d.citations[&token(&asset)].asset_id.as_deref(),
        Some("asset-b")
    );
    let mut folders = json!([{"label":"Pack / Kits","library":"a","path":"Kits"}]);
    d.cite_result("list_library_folders", &mut folders);
    assert!(d.citations[&token(&folders[0])].folder);
}

#[test]
fn region_change_group_is_the_committed_difference() {
    let mut d = Draft::new(song(), 5., false);
    let mut hit = d.song.tracks[1].regions[0].clone();
    hit.id = "new".into();
    hit.mix.gain_db = -2.;
    d.song.tracks[1].regions.push(hit);
    d.song.tracks[0].regions[0].mix.muted = true;
    d.affected = ["s", "k1", "new"].map(str::to_owned).into();
    let groups = d.region_change_groups();
    assert_eq!(groups["s"], "Muted");
    assert_eq!(groups["new"], "Added");
    assert!(!groups.contains_key("k1"));
}

#[test]
fn region_list_followup_reuses_last_edit_only_for_a_standalone_request() {
    let dir = tempfile::tempdir().unwrap();
    let mut chat = Chat::open(dir.path().join("chat.json")).unwrap();
    chat.enqueue(
        "edit".into(),
        "codex".into(),
        String::new(),
        false,
        References::default(),
    )
    .unwrap();
    let edit = &mut chat.history.turns[0];
    edit.status = "complete".into();
    edit.affected = (0..6).map(|i| i.to_string()).collect();
    for text in [
        "show me the six changed regions",
        "show me the sixchangedregions",
        "List the 6 changed regions.",
        "Could you show me the regions you changed?",
    ] {
        assert_eq!(
            region_list_source(text, &chat.history.turns).unwrap().id,
            chat.history.turns[0].id
        );
    }
    for text in [
        "show me the seven changed regions",
        "show me the changed regions as a table",
        "show me the six changed regions and mute them",
    ] {
        assert!(region_list_source(text, &chat.history.turns).is_none());
    }
}

#[test]
fn search_placed_regions_pages_the_same_asset_without_editing() {
    let mut s = song();
    let original = s.tracks[1].regions[0].clone();
    for n in 1..13 {
        let mut r = original.clone();
        r.id = format!("hit{n}");
        r.start = n as f64;
        r.mix.muted = n == 12;
        s.tracks[1].regions.push(r);
    }
    let mut draft = Draft::new(s.clone(), 20., true);
    let summary = draft
        .call("search_regions_by_sample_name", &json!({"query":"KiCk"}))
        .unwrap();
    assert_eq!(summary["total"], 13);
    assert_eq!(summary["muted"], 1);
    assert_eq!(summary["groups"][0]["count"], 13);
    let page = draft
        .call(
            "search_regions_by_sample_name",
            &json!({"query":"kick","asset_id":"kick","offset":10,"show_in_chat":false}),
        )
        .unwrap();
    assert_eq!(page["rows"].as_array().unwrap().len(), 3);
    assert_eq!(page["rows"][0]["id"], "hit10");
    assert_eq!(draft.region_search.as_deref(), Some("KiCk"));
    assert!(draft.changes(&s).unwrap().is_empty());
}

#[path = "../../tests/support/session_cli.rs"]
mod session_cli;

#[test]
fn command_catalog_covers_the_compiled_native_commands() {
    let cli = session_cli::build::<crate::session::SessionCommand>();
    let native: BTreeSet<_> = cli.get_subcommands().map(|c| c.get_name()).collect();
    let catalog: toml::Table = toml::from_str(include_str!("../../AGENT_TOOL_AUDIT.toml")).unwrap();
    let rows = catalog["command"].as_array().unwrap();
    let listed: BTreeSet<_> = rows
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(listed.len(), rows.len(), "Duplicate native command");
    assert_eq!(
        listed, native,
        "Update AGENT_TOOL_AUDIT.toml when native commands change"
    );
}

#[test]
fn batch_two_edits_use_native_values_and_captured_transport() {
    let mut d = Draft::new(song(), 8., false);
    let call = |d: &mut Draft, n, a| d.call(n, &a).unwrap();
    call(&mut d, "set_musical_grid", json!({"bpm":172.5}));
    call(
        &mut d,
        "set_musical_grid",
        json!({"numerator":7,"denominator":8}),
    );
    assert_eq!(
        d.song.music.unwrap(),
        fframes::MusicalGrid {
            bpm: 172.5,
            numerator: 7,
            denominator: 8
        }
    );
    let section = call(
        &mut d,
        "create_arrangement_section",
        json!({"name":"A","start_seconds":2.0}),
    )["section_id"]
        .clone();
    call(
        &mut d,
        "rename_arrangement_section",
        json!({"section_id":section,"name":"B"}),
    );
    call(
        &mut d,
        "move_section_boundary",
        json!({"section_id":section,"seconds":3.0}),
    );
    assert_eq!(
        (&*d.song.sections[1].name, d.song.sections[1].start),
        ("B", 3.)
    );
    for (prop, v) in [
        ("voice", json!(true)),
        ("ducking", json!(true)),
        ("fade_curve", json!("linear")),
    ] {
        call(
            &mut d,
            "set_region_property",
            json!({"regions":["s"],"property":prop,"value":v}),
        );
    }
    for (label, v) in [
        ("Transpose (st)", "2"),
        ("Fine Tune (¢)", "-15"),
        ("Depth dB", "-6"),
        ("High-pass", ""),
        ("Frequency Hz", "120"),
    ] {
        let rows = call(&mut d, "get_region_properties", json!({"regions":["s"]}));
        let i = rows["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["label"] == label)
            .unwrap()["index"]
            .clone();
        call(
            &mut d,
            "apply_region_inspector_row",
            json!({"regions":["s"],"label":label,"index":i,"value":v}),
        );
    }
    let mix = &d.song.tracks[0].regions[0].mix;
    assert!((mix.rate - (185_f32 / 1200.).exp2()).abs() < 1e-6);
    assert!(
        mix.voice
            && mix.fade_curve == fframes::FadeCurve::Linear
            && mix.duck.unwrap().depth_db == -6.
    );
    assert!(matches!(
        mix.effects[0],
        fframes::Effect::Highpass { hz: 120., .. }
    ));
    d.cycle = Some(1.1..2.);
    d.cycle_enabled = true;
    call(&mut d, "select_track_regions", json!({"track_id":"d"}));
    assert!(d.selected.contains("s"));
    call(&mut d, "select_track_regions", json!({"track_id":"k"}));
    assert!(d.selected.is_empty());
    d.cycle_enabled = false;
    call(&mut d, "select_track_regions", json!({"track_id":"k"}));
    assert!(d.selected.contains("k1"));
    call(&mut d, "copy_selected_regions", json!({}));
    d.playhead_seconds = Some(2.75);
    call(&mut d, "paste_at_playhead", json!({}));
    assert_eq!(d.song.tracks[1].regions.last().unwrap().start, 2.75);
    call(&mut d, "select_regions", json!({"regions":[]}));
    assert!(d.selected.is_empty());
    let old = d.song.sections[1].start;
    assert!(
        d.call(
            "move_section_boundary",
            &json!({"section_id":section,"seconds":8})
        )
        .is_err()
    );
    assert_eq!(d.song.sections[1].start, old);
}

#[test]
fn batch_two_group_move_checks_both_tracks_and_stale_ids() {
    for locked in [0, 1] {
        let mut s = song();
        s.tracks[locked].state.locked = true;
        let mut draft = Draft::new(s.clone(), 8., false);
        assert!(
            draft
                .call(
                    "move_regions",
                    &json!({"regions":["s"],"anchor":"s","seconds":3,"track_shift":1})
                )
                .is_err()
        );
        assert_eq!(fingerprint(&s), fingerprint(&draft.song));
    }
    let mut draft = Draft::new(song(), 8., false);
    assert!(
        draft
            .call(
                "move_regions",
                &json!({"regions":["s","missing"],"anchor":"s","seconds":2})
            )
            .is_err()
    );
}

#[test]
fn duplicate_regions_preserves_sources_and_selects_new_ids() {
    let mut d = Draft::new(song(), 8., false);
    let args = json!({"regions":["s"],"anchor":"s","seconds":3,"track_shift":1,"copy":true});
    let result = d.call("move_regions", &args).unwrap();
    let id = result["selected_region_ids"][0].as_str().unwrap();
    assert!(d.structural_edit && d.selected.contains(id) && id != "s");
    assert_eq!(d.song.tracks[0].regions[0].start, 1.);
    let copy = d.song.tracks[1]
        .regions
        .iter()
        .find(|r| r.id == id)
        .unwrap();
    assert_eq!((copy.start, copy.mix.gain_db), (3., -5.));
    let mut s = song();
    s.tracks[1].state.locked = true;
    assert!(
        Draft::new(s, 8., false)
            .call("move_regions", &args)
            .is_err()
    );
}

#[test]
fn duplicate_action_repeats_group_and_extends_song_without_clipboard() {
    let mut draft = Draft::new(song(), 2., false);
    draft.selected = ["k1".to_string(), "s".to_string()].into();
    draft
        .call("copy_selected_regions", &json!({"regions":["k1"]}))
        .unwrap();
    let ids = draft
        .call("duplicate_selected_regions", &json!({}))
        .unwrap();
    assert_eq!(ids["selected_region_ids"].as_array().unwrap().len(), 2);
    assert!(draft.structural_edit && draft.selection_changed);
    assert_eq!(draft.song.tracks[0].regions[1].start, 2.4);
    assert_eq!(draft.song.tracks[1].regions[1].start, 1.4);
    assert!((draft.duration - 2.8).abs() < 1e-9);
    draft
        .call("paste_time_range", &json!({"destination_seconds":4.0}))
        .unwrap();
    assert_eq!(draft.song.tracks[0].regions.len(), 2);
    assert_eq!(draft.song.tracks[1].regions.len(), 3);
    assert!(
        Draft::new(song(), 2., true)
            .call("duplicate_selected_regions", &json!({"regions":["s"]}))
            .is_err()
    );
}

#[test]
fn delete_regions_is_atomic_and_only_available_in_edit() {
    let ids = json!({"regions":["s","k1"]});
    let mut plan = Draft::new(song(), 8., true);
    assert!(plan.call("delete_selected_regions", &ids).is_err());
    for locked in [0, 1] {
        let mut base = song();
        base.tracks[locked].state.locked = true;
        let mut d = Draft::new(base.clone(), 8., false);
        assert!(d.call("delete_selected_regions", &ids).is_err());
        assert_eq!(fingerprint(&d.song), fingerprint(&base));
    }
    for args in [json!({}), json!({"regions":["s","missing"]})] {
        let mut d = Draft::new(song(), 8., false);
        assert!(d.call("delete_selected_regions", &args).is_err());
        assert_eq!(fingerprint(&d.song), fingerprint(&song()));
    }
    let mut d = Draft::new(song(), 8., false);
    d.selected = ["s".to_string(), "k1".to_string()].into();
    let result = d.call("delete_selected_regions", &json!({})).unwrap();
    assert_eq!(result["removed_region_ids"], json!(["k1", "s"]));
    assert!(d.structural_edit && d.selected.is_empty());
    assert!(d.song.tracks.iter().all(|t| t.regions.is_empty()));
    assert_eq!(d.region_change_groups()["s"], "Removed");
}

#[test]
fn select_all_regions_ignores_cycle_and_includes_locked_tracks() {
    let mut s = song();
    s.tracks[1].state.locked = true;
    let mut plan = Draft::new(s.clone(), 5., true);
    assert!(plan.call("select_all_regions", &json!({})).is_err());
    let mut d = Draft::new(s, 5., false);
    d.cycle = Some(1.0..2.0);
    d.call("select_all_regions", &json!({})).unwrap();
    assert_eq!(d.selected, ["k1".to_owned(), "s".to_owned()].into());
    assert!(d.selection_changed);
    assert!(d.song.tracks[1].state.locked);
}

#[test]
fn track_sweep_is_atomic_and_edit_only() {
    let args = json!({"track_ids":["d","k"],"solo":true,"locked":true});
    assert!(
        Draft::new(song(), 5., true)
            .call("set_track_state", &args)
            .is_err()
    );
    let mut d = Draft::new(song(), 5., false);
    assert!(
        d.call(
            "set_track_state",
            &json!({"track_ids":["d","absent"],"muted":true})
        )
        .is_err()
    );
    assert!(!d.song.tracks[0].state.muted);
    assert_eq!(d.call("set_track_state", &args).unwrap()["changed"], true);
    assert!(
        d.song
            .tracks
            .iter()
            .all(|t| t.state.solo && t.state.locked && !t.state.muted)
    );
    assert_eq!(d.call("set_track_state", &args).unwrap()["changed"], false);
}

#[test]
fn group_track_commands_move_whole_tracks_and_reject_invalid_groups() {
    let mut s = song();
    for id in ["a", "b", "c", "e"] {
        s.tracks.push(fframes::SampleLane {
            id: id.into(),
            name: id.into(),
            regions: vec![],
            state: Default::default(),
        });
    }
    let ids = json!({"track_ids":["k","a","c"]});
    let up = json!({"track_ids":["k","a","c"],"direction":"up"});
    let mut plan = Draft::new(s.clone(), 5., true);
    assert!(plan.call("select_tracks", &ids).is_err());
    assert!(plan.call("move_tracks", &up).is_err());
    let mut d = Draft::new(s.clone(), 5., false);
    d.selected.insert("s".into());
    d.call("select_tracks", &ids).unwrap();
    assert_eq!(d.selected_tracks.as_ref().unwrap()[0], "k");
    assert!(d.selected.contains("s") && !d.selection_changed);
    d.call("move_tracks", &up).unwrap();
    assert_eq!(
        d.song
            .tracks
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        ["k", "a", "d", "c", "b", "e"]
    );
    let moved = json!(d.song);
    assert!(d.call("move_tracks", &up).is_err());
    assert_eq!(json!(d.song), moved);
    let down = json!({"track_ids":["k","a","c"],"direction":"down"});
    d.call("move_tracks", &down).unwrap();
    assert_eq!(json!(d.song), json!(s));
    d.song.tracks[2].state.locked = true;
    let before = json!(d.song);
    assert!(d.call("move_tracks", &up).is_err());
    assert_eq!(before, json!(d.song));
}

#[test]
fn move_track_uses_final_position_and_preserves_whole_tracks() {
    let base = song();
    let a = json!({"track_id":"d","position":2});
    let mut plan = Draft::new(base.clone(), 5., true);
    assert!(plan.call("move_track", &a).is_err());
    let mut edit = Draft::new(base.clone(), 5., false);
    assert_eq!(edit.call("move_track", &a).unwrap()["changed"], true);
    assert_eq!(
        edit.call("get_song", &json!({})).unwrap()["tracks"][1]["id"],
        "d"
    );
    assert_eq!(json!(edit.song.tracks[1]), json!(base.tracks[0]));
    assert_eq!(edit.call("move_track", &a).unwrap()["changed"], false);
    for pos in [0, 3] {
        assert!(
            edit.call("move_track", &json!({"track_id":"d","position":pos}))
                .is_err()
        );
    }
    edit.song.tracks[1].state.locked = true;
    assert!(
        edit.call("move_track", &json!({"track_id":"d","position":1}))
            .is_err()
    );
}

#[test]
fn delete_tracks_checks_scope_locks_and_confirmation() {
    let both = json!({"track_ids":["d","k"],"confirm_regions":2});
    assert!(
        Draft::new(song(), 8., true)
            .call("delete_tracks", &both)
            .is_err()
    );
    let mut d = Draft::new(song(), 8., false);
    d.selected = ["s".to_string(), "k1".to_string()].into();
    d.song.tracks[1].state.locked = true;
    assert!(d.call("delete_tracks", &both).is_err());
    d.song.tracks[1].state.locked = false;
    for args in [
        json!({"track_ids":["d"]}),
        json!({"track_ids":["d","k"],"confirm_regions":1}),
        json!({"track_ids":["d","missing"],"confirm_regions":1}),
    ] {
        assert!(d.call("delete_tracks", &args).is_err());
        assert_eq!(d.song.tracks.len(), 2);
        assert_eq!(d.selected.len(), 2);
    }
    let result = d
        .call(
            "delete_tracks",
            &json!({"track_ids":["d"],"confirm_regions":1}),
        )
        .unwrap();
    assert_eq!(result["removed_region_ids"], json!(["s"]));
    assert!(
        d.structural_edit
            && d.selection_changed
            && d.selected.contains("k1")
            && !d.selected.contains("s")
    );
    d.song.tracks[0].regions.clear();
    d.call("delete_tracks", &json!({"track_ids":["k"]}))
        .unwrap();
    assert!(d.song.tracks.is_empty());
}

#[test]
fn track_mix_batches_preserve_prior_edits_and_reject_partial_writes() {
    let original = song();
    let mut d = Draft::new(original.clone(), 5., false);
    let batch = json!({"requests":[{"track_id":"d","gain_db":-3.0},{"track_id":"k","pan":0.5}]});
    let mut plan = Draft::new(original.clone(), 5., true);
    assert!(plan.call("set_track_mix", &batch).is_err());
    for invalid in [
        json!({"track_id":"k","pan":2}),
        json!({"track_id":"gone","gain_db":0}),
        json!({"track_id":"k"}),
    ] {
        let mut bad = batch.clone();
        bad["requests"][1] = invalid;
        assert!(d.call("set_track_mix", &bad).is_err());
        assert_eq!(d.song.tracks[0].state.gain_db, 0.);
        assert!(!d.mixer_changed);
    }
    d.call("set_track_mix", &json!({"track_id":"d","pan":-0.25}))
        .unwrap();
    let mut bad = batch.clone();
    bad["requests"][1]["pan"] = json!(2.);
    assert!(d.call("set_track_mix", &bad).is_err());
    assert!(d.mixer_changed);
    assert_eq!(d.song.tracks[0].state.pan, -0.25);
    let result = d.call("set_track_mix", &batch).unwrap();
    assert_eq!(result["results"][0]["track_id"], "d");
    assert_eq!(result["results"][1]["track_id"], "k");
    assert_eq!(d.song.tracks[0].state.gain_db, -3.);
    assert_eq!(d.song.tracks[0].state.pan, -0.25);
    assert_eq!(d.song.tracks[1].state.pan, 0.5);
    assert_eq!(
        d.call("set_track_mix", &batch).unwrap()["results"][0]["changed"],
        false
    );
    d.changes(&original).unwrap();
}

#[test]
fn iterative_catalog_and_execution_match_in_both_modes() {
    for plan in [false, true] {
        let mut d = Draft::with_settings(song(), 32., plan, settings::AgentSettings::preset(false));
        let catalog = d.catalog();
        let has = |name: &str| catalog.iter().any(|t| t["name"] == name);
        for name in [
            "analyze_mix",
            "analyze_energy_map",
            "analyze_rhythm_grid",
            "get_project_asset_analysis",
            "search_library_samples",
        ] {
            assert!(has(name));
        }
        for name in [
            "find_compatible_sounds",
            "create_arrangement",
            "update_arrangement",
        ] {
            assert!(!has(name));
            assert!(d.call(name, &json!({})).unwrap_err().contains("disabled"));
        }
        for t in &catalog {
            assert!(t["inputSchema"]["properties"].get("requests").is_none());
        }
        assert!(d.call("list_regions", &json!({"requests":[{}]})).is_err());
        assert!(
            d.call("add_audio_tracks", &json!({"count":1,"names":["Kick"]}))
                .is_err()
        );
        assert_eq!(has("batch_edit_regions"), !plan);
        assert_eq!(has("add_audio_tracks"), !plan);
        if !plan {
            let tool = catalog
                .iter()
                .find(|t| t["name"] == "add_audio_tracks")
                .unwrap();
            assert!(tool["inputSchema"]["properties"].get("names").is_none());
            assert!(d.call("add_audio_tracks", &json!({"count":2})).is_ok());
        }
    }
}
#[test]
fn high_level_child_controls_gate_schema_and_runtime() {
    let full = Draft::edit_catalog();
    let tool = full
        .iter()
        .find(|t| t["name"] == "create_arrangement")
        .unwrap();
    assert!(
        tool["description"]
            .as_str()
            .unwrap()
            .contains("Pattern variations")
    );
    for patterns in [false, true] {
        let settings = settings::AgentSettings {
            composition: true,
            patterns,
            ..settings::AgentSettings::preset(false)
        };
        let mut d = Draft::with_settings(song(), 32., false, settings);
        let catalog = d.catalog();
        let entry = catalog
            .iter()
            .find(|t| t["name"] == "create_arrangement")
            .unwrap();
        let props = &entry["inputSchema"]["properties"];
        assert!(props.get("targets_db").is_none());
        assert_eq!(
            props["blocks"]["items"]["oneOf"].as_array().unwrap().len(),
            if patterns { 3 } else { 2 }
        );
        let description = entry["description"].as_str().unwrap();
        assert!(description.contains("repeat the whole sample"));
        assert_eq!(description.contains("Rhythmic patterns"), patterns);
        assert!(!entry.to_string().contains("variations"));
        for arg in [
            json!({"targets_db":[]}),
            json!({"blocks":[{"variations":[]}]}),
        ] {
            assert!(
                d.call("create_arrangement", &arg)
                    .unwrap_err()
                    .contains("disabled")
            );
        }
        if !patterns {
            for field in ["pattern", "pattern_beats"] {
                assert!(
                    d.call("create_arrangement", &json!({"blocks":[{(field):[]}]}))
                        .unwrap_err()
                        .contains("disabled")
                );
            }
        }
    }
}
#[test]
fn plan_configuration_survives_implementation_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.json");
    let mut c = Chat::open(path.clone()).unwrap();
    c.enqueue(
        "plan".into(),
        "codex".into(),
        "model".into(),
        true,
        Default::default(),
    )
    .unwrap();
    let mut plan = c.history.turns[0].clone();
    let request = plan.requested.as_mut().unwrap();
    request.effort = Some("low".into());
    request.speed = Some("fast".into());
    plan.model = "reported-model".into();
    plan.settings = Some(settings::AgentSettings::preset(true));
    plan.plan_base = Some("song".into());
    c.enqueue_turn(
        "edit".into(),
        Composer {
            plan: false,
            ..plan.requested_composer()
        },
        Default::default(),
        Some(&plan),
    )
    .unwrap();
    let queued = &Chat::open(path).unwrap().history.turns[1];
    let request = queued.requested_composer();
    assert_eq!(request.model, "model");
    assert_eq!(request.effort.as_deref(), Some("low"));
    assert_eq!(request.speed.as_deref(), Some("fast"));
    assert!(!request.plan);
    assert_eq!(queued.settings, plan.settings);
    assert_eq!(queued.plan_base, plan.plan_base);
    let mut old = json!(queued);
    old.as_object_mut().unwrap().remove("settings");
    assert_eq!(serde_json::from_value::<Turn>(old).unwrap().settings, None);
}

#[test]
fn musical_anchors_and_stretch_are_shared_by_chat_and_inspector() {
    let mut d = Draft::new(song(), 32., false);
    d.call("set_musical_grid", &json!({"bpm":120})).unwrap();
    d.call(
        "set_timeline",
        &json!({"setting":"default_anchor","value":"beats"}),
    )
    .unwrap();
    let edit = |d: &mut Draft, p: &str, v: serde_json::Value| {
        d.call(
            "set_region_property",
            &json!({"regions":["s"],"property":p,"value":v}),
        )
        .unwrap()
    };
    edit(&mut d, "anchor", json!("beats"));
    edit(&mut d, "source_bpm", json!(125));
    edit(&mut d, "playback", json!("stretch"));
    edit(&mut d, "follow_tempo", json!(true));
    edit(&mut d, "transpose", json!(3));
    d.call("set_musical_grid", &json!({"bpm":100})).unwrap();
    let r = &d.song.tracks[0].regions[0];
    assert_eq!(r.start, 1.2);
    assert_eq!(r.duration, 0.5);
    assert_eq!(r.mix.timing.pitch_cents, Some(300.));
    let mut plan = Draft::new(d.song.clone(), 32., true);
    let rows = plan
        .call("get_region_properties", &json!({"regions":["s"]}))
        .unwrap();
    assert!(
        rows["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["label"] == "Playback" && r["value"] == "Stretch")
    );
    assert!(
        plan.call(
            "set_timeline",
            &json!({"setting":"auto_match","value":"on"})
        )
        .is_err()
    );
}

#[test]
fn sample_plugin_removal_is_bound_to_the_edit_session() {
    use crate::projects::{Workspace, agent_media::MediaDraft, document};
    use std::{
        fs,
        io::{BufRead, BufReader},
        net::TcpListener,
        sync::{Arc, Mutex},
    };
    let temp = tempfile::tempdir().unwrap();
    let prefs = temp.path().join("prefs");
    let mut w = Workspace::new(prefs.clone()).unwrap();
    w.open(document::new_project(&temp.path().join("Copy")).unwrap())
        .unwrap();
    w.reload = false;
    w.select_editor().unwrap();
    w.browser.as_mut().unwrap().plugin_draft = json!({"plugin":"builtin/Reverb","effects":[]});
    let session = w.session.clone();
    let shared = Arc::new(Mutex::new(w));
    let mut edit = Draft::new(song(), 8., false);
    edit.media = Some(MediaDraft::new(shared.clone(), vec![]).unwrap());
    let mut plan = Draft::new(song(), 8., true);
    assert!(
        !plan
            .catalog()
            .iter()
            .any(|t| t["name"] == "remove_sample_plugin")
    );
    assert!(
        plan.call("remove_sample_plugin", &json!({"slot":1}))
            .is_err()
    );
    let endpoint = prefs.join(format!(".fframes-session-{}-test", std::process::id()));
    fs::create_dir(&endpoint).unwrap();
    let lock = fs::File::create(endpoint.join("live")).unwrap();
    lock.lock().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    fs::write(
        endpoint.join("endpoint.json"),
        json!({"port":listener.local_addr().unwrap().port(),"token":"test"}).to_string(),
    )
    .unwrap();
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        let q: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(q["session_id"], session);
        assert_eq!(q["token"], "test");
        let crate::session::SessionCommand::RemoveSamplePlugin { slot } =
            serde_json::from_value(q["request"].clone()).unwrap()
        else {
            panic!("unexpected command")
        };
        serde_json::to_writer(
            &mut stream,
            &shared.lock().unwrap().remove_sample_plugin(slot),
        )
        .unwrap();
    });
    let result = edit
        .call("remove_sample_plugin", &json!({"slot":1}))
        .unwrap();
    assert_eq!(result, json!({"removed_slot":1,"plugin_draft":null}));
    worker.join().unwrap();
}

#[test]
fn corrected_rate_batch_can_restore_stretch_after_a_rejected_property() {
    let mut base = song();
    base.tracks[0].regions[0].duration = 15.;
    let mut d = Draft::new(base.clone(), 32., false);
    d.call("set_musical_grid", &json!({"bpm":120})).unwrap();
    let batch = |d: &mut Draft, id: &str, edit: serde_json::Value| {
        d.call("batch_edit_regions", &json!({"batch_id":id,"edits":[edit]}))
    };
    batch(
        &mut d,
        "fit",
        json!({"region_id":"s","source_bpm":120,"fit_bars":7.5}),
    )
    .unwrap();
    batch(
        &mut d,
        "cut",
        json!({"region_id":"s","duration_seconds":3,"fade_in":0.105}),
    )
    .unwrap();
    assert_eq!(d.song.tracks[0].regions[0].mix.rate, 5.);
    let err = d
        .call(
            "set_region_property",
            &json!({"regions":["s"],"property":"rate","value":1}),
        )
        .unwrap_err();
    assert!(err.contains("derived"));
    assert!(d.changes(&base).is_err());
    assert!(
        batch(
            &mut d,
            "reset",
            json!({"region_id":"s","asset_id":"bass","rate":1})
        )
        .is_err()
    );
    batch(&mut d, "reset", json!({"region_id":"s","duration_seconds":3,"playback":"repitch","follow_tempo":false,"rate":1})).unwrap();
    batch(
        &mut d,
        "restore",
        json!({"region_id":"s","source_bpm":120,"playback":"stretch","follow_tempo":true}),
    )
    .unwrap();
    let r = &d.song.tracks[0].regions[0];
    assert_eq!(r.mix.rate, 1.);
    assert_eq!(r.mix.timing.source_seconds, Some(3.));
    assert!(r.mix.timing.follow_tempo && r.mix.timing.pitch_cents.is_some());
    assert_eq!(r.mix.fade_in, 0.105);
    assert_eq!(d.changes(&base).unwrap().len(), 1);
}

#[test]
fn property_retries_require_every_target_and_a_successful_explicit_write() {
    let base = song();
    let mut d = Draft::new(base.clone(), 5., false);
    let pan = |d: &mut Draft, ids: serde_json::Value, value: i32| {
        d.call(
            "set_region_property",
            &json!({"regions":ids,"property":"pan","value":value}),
        )
    };
    assert!(pan(&mut d, json!(["s", "k1"]), 9).is_err());
    pan(&mut d, json!(["s"]), 1).unwrap();
    d.call(
        "set_region_property",
        &json!({"regions":["k1"],"property":"muted","value":true}),
    )
    .unwrap();
    let err = d.changes(&base).unwrap_err();
    assert!(err.contains("pan") && err.contains("k1"));
    assert!(d.call("batch_edit_regions", &json!({"batch_id":"bad","edits":[{"region_id":"k1","pan":0},{"region_id":"bad","pan":0}]})).is_err());
    d.call(
        "batch_edit_regions",
        &json!({"batch_id":"bad","edits":[{"region_id":"k1","fade_in":0.01}]}),
    )
    .unwrap();
    assert!(d.changes(&base).unwrap_err().contains("pan"));
    pan(&mut d, json!(["k1"]), -1).unwrap();
    assert!(d.changes(&base).is_ok());
    assert!(
        d.call("adjust_region_gain", &json!({"regions":["missing"],"db":1}))
            .is_err()
    );
    pan(&mut d, json!(["k1"]), 0).unwrap();
    assert!(d.changes(&base).is_err());
}

#[test]
fn batch_timing_aliases_resolve_only_the_corresponding_rejections() {
    let base = song();
    let mut d = Draft::new(base.clone(), 5., false);
    for property in ["duration", "start"] {
        assert!(
            d.call(
                "set_region_property",
                &json!({"regions":["s"],"property":property,"value":-1})
            )
            .is_err()
        );
    }
    d.call(
        "batch_edit_regions",
        &json!({"batch_id":"move","edits":[{"region_id":"s","start_seconds":2}]}),
    )
    .unwrap();
    assert!(d.changes(&base).unwrap_err().contains("duration"));
    d.call(
        "batch_edit_regions",
        &json!({"batch_id":"resize","edits":[{"region_id":"s","duration_seconds":1}]}),
    )
    .unwrap();
    assert!(d.changes(&base).is_ok());
}
