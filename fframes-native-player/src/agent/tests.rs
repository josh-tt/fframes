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
    assert_eq!(d.catalog().len(), 2);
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
